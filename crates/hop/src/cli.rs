use std::path::PathBuf;

use clap::{Parser, Subcommand};
use hop_policy::{Channel, MachineName, Policy};
use hop_store::Store;
use hop_wakeup::{UnixMillis, WakeText};
use serde::Serialize;

use crate::control::{self, Answer, DaemonStatus, Request};
use crate::daemon::load_policy;
use crate::error::HopError;
use crate::identity;
use crate::paths::Paths;
use crate::view::{self, ViewReason, ViewRequest};

#[derive(Parser)]
#[command(
    name = "hop",
    about = "Show one machine's screen on another, and wake each other up"
)]
pub struct Cli {
    #[arg(long, env = "HOP_CONFIG_DIR", global = true)]
    config_dir: Option<PathBuf>,
    #[arg(long, env = "HOP_STATE_DIR", global = true)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Init {
        #[arg(long)]
        name: String,
    },
    Pair {
        #[arg(long)]
        json: bool,
    },
    Wake {
        #[arg(long = "to")]
        to: Vec<String>,
        text: String,
    },
    Status {
        #[arg(long)]
        json: bool,
    },
    Inbox {
        #[arg(long)]
        json: bool,
    },
    View {
        peer: String,
    },
}

#[derive(Serialize)]
struct PairInfo {
    name: String,
    key: String,
    fingerprint: String,
}

#[derive(Serialize)]
struct PendingInfo {
    to: String,
    id: String,
    attempts: u32,
    text: String,
}

#[derive(Serialize)]
struct InboxInfo {
    from: String,
    id: String,
    text: String,
    received_at_millis: u64,
    shown: bool,
    clicked: bool,
}

#[derive(Serialize)]
struct StatusInfo {
    name: String,
    key: String,
    daemon: Option<DaemonStatus>,
    pending: Vec<PendingInfo>,
    inbox: usize,
}

pub async fn run(cli: Cli) -> Result<(), HopError> {
    let paths = Paths::resolve(cli.config_dir, cli.state_dir);
    match cli.command {
        Command::Init { name } => init(&paths, &name),
        Command::Pair { json } => pair(&paths, json),
        Command::Wake { to, text } => wake(&paths, &to, &text).await,
        Command::Status { json } => status(&paths, json).await,
        Command::Inbox { json } => inbox(&paths, json),
        Command::View { peer } => view(&paths, &peer).await,
    }
}

fn init(paths: &Paths, name: &str) -> Result<(), HopError> {
    let me = identity::create(&paths.identity(), MachineName::parse(name)?)?;
    if !paths.policy().exists() {
        std::fs::write(paths.policy(), "machines: {}\nallow: []\n")?;
    }
    println!(
        "created identity for {} at {}",
        me.name,
        paths.identity().display()
    );
    println!(
        "policy: {} (default deny until you add rules)",
        paths.policy().display()
    );
    pair(paths, false)
}

fn pair(paths: &Paths, json: bool) -> Result<(), HopError> {
    let me = identity::load(&paths.identity())?;
    let key = me.identity.public();
    let info = PairInfo {
        name: me.name.to_string(),
        key: key.encode(),
        fingerprint: key.fingerprint(),
    };
    match json {
        true => println!("{}", to_json(&info)?),
        false => {
            println!("On the other machine, add this under `machines:` in its policy.yaml:");
            println!("  {}: {}", info.name, info.key);
            println!(
                "Check the fingerprint matches on both screens: {}",
                info.fingerprint
            );
        }
    }
    Ok(())
}

fn recipients(policy: &Policy, requested: &[String]) -> Result<Vec<MachineName>, HopError> {
    let may_wake = |machine: &MachineName| policy.grant_for(machine).send.contains(Channel::Wakeup);
    match requested.is_empty() {
        true => {
            let everyone: Vec<MachineName> = policy
                .machines()
                .map(|(name, _)| name.clone())
                .filter(may_wake)
                .collect();
            match everyone.is_empty() {
                true => Err(HopError::NoWakeupRecipients),
                false => Ok(everyone),
            }
        }
        false => requested
            .iter()
            .map(|text| MachineName::parse(text).map_err(HopError::from))
            .map(|name| {
                name.and_then(|name| match may_wake(&name) {
                    true => Ok(name),
                    false => Err(HopError::WakeupNotAllowed(name)),
                })
            })
            .collect(),
    }
}

async fn wake(paths: &Paths, to: &[String], text: &str) -> Result<(), HopError> {
    let policy = load_policy(paths)?;
    let recipients = recipients(&policy, to)?;
    let text = WakeText::parse(text)?;
    std::fs::create_dir_all(&paths.state)?;
    let wakeup = Store::open(&paths.database())?.enqueue(text, &recipients, UnixMillis::now())?;
    let names: Vec<String> = recipients.iter().map(ToString::to_string).collect();
    match control::ask(&paths.socket(), &Request::Poke).await {
        Ok(_) => println!("queued wake-up {} for {}", wakeup.id, names.join(", ")),
        Err(_) => println!(
            "queued wake-up {} for {}; hopd is not running, it goes out when hopd starts",
            wakeup.id,
            names.join(", ")
        ),
    }
    Ok(())
}

async fn status(paths: &Paths, json: bool) -> Result<(), HopError> {
    let me = identity::load(&paths.identity())?;
    let store = Store::open(&paths.database())?;
    let daemon = match control::ask(&paths.socket(), &Request::Status).await {
        Ok(Answer::Status(status)) => Some(status),
        _ => None,
    };
    let info = StatusInfo {
        name: me.name.to_string(),
        key: me.identity.public().encode(),
        daemon,
        pending: store
            .undelivered()?
            .into_iter()
            .map(|pending| PendingInfo {
                to: pending.recipient.to_string(),
                id: pending.wakeup.id.to_string(),
                attempts: pending.attempts,
                text: pending.wakeup.text.to_string(),
            })
            .collect(),
        inbox: store.inbox()?.len(),
    };
    match json {
        true => println!("{}", to_json(&info)?),
        false => print_status(&info),
    }
    Ok(())
}

fn print_status(info: &StatusInfo) {
    println!("{} ({})", info.name, info.key);
    match &info.daemon {
        None => println!("hopd: not running"),
        Some(daemon) => {
            println!("hopd: listening on {}", daemon.listen);
            daemon.links.iter().for_each(|link| {
                println!(
                    "  {} over {} at {}: sends {}, receives {}",
                    link.peer, link.kind, link.address, link.sends, link.receives
                );
            });
        }
    }
    println!("wake-ups waiting to go out: {}", info.pending.len());
    info.pending.iter().for_each(|pending| {
        println!(
            "  to {} after {} attempts: {}",
            pending.to, pending.attempts, pending.text
        )
    });
    println!("wake-ups received: {}", info.inbox);
}

fn inbox(paths: &Paths, json: bool) -> Result<(), HopError> {
    let entries: Vec<InboxInfo> = Store::open(&paths.database())?
        .inbox()?
        .into_iter()
        .map(|entry| InboxInfo {
            from: entry.sender.to_string(),
            id: entry.wakeup.id.to_string(),
            text: entry.wakeup.text.to_string(),
            received_at_millis: entry.received_at.0,
            shown: entry.shown_at.is_some(),
            clicked: entry.clicked_at.is_some(),
        })
        .collect();
    match json {
        true => println!("{}", to_json(&entries)?),
        false => entries
            .iter()
            .for_each(|entry| println!("{} from {}: {}", entry.id, entry.from, entry.text)),
    }
    Ok(())
}

async fn view(paths: &Paths, peer: &str) -> Result<(), HopError> {
    let peer = MachineName::parse(peer)?;
    view::show(paths, &ViewRequest::now(peer.as_str(), ViewReason::Command)).await
}

fn to_json<T: Serialize>(value: &T) -> Result<String, HopError> {
    serde_json::to_string_pretty(value).map_err(|e| HopError::BadAnswer(e.to_string()))
}
