use std::path::PathBuf;

use clap::{Parser, Subcommand};
use hop_policy::{Channel, MachineName, Policy};
use hop_store::Store;
use hop_wakeup::{UnixMillis, WakeText};
use serde::Serialize;

use std::time::Duration;

use crate::bench::BenchOptions;
use crate::bench::report::{Measured, Report};
use crate::bench::usage::Process;
use crate::control::{self, Answer, DaemonStatus, Request};
use crate::daemon::load_policy;
use crate::error::HopError;
use crate::identity;
use crate::paths::Paths;
use crate::seat::SeatReport;
use crate::steer::{HopOutcome, HopReport};
use crate::view::{self, ViewReason, ViewRequest};

#[derive(Parser)]
#[command(
    name = "hop",
    version,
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
    Bench(BenchArgs),
    To {
        machine: String,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        dry_run: bool,
    },
    Back {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        dry_run: bool,
    },
    Seat {
        #[arg(long)]
        json: bool,
    },
    Mcp,
}

#[derive(clap::Args)]
struct BenchArgs {
    #[arg(long)]
    peer: String,
    #[arg(long, default_value_t = 10.0)]
    seconds: f64,
    #[arg(long, default_value_t = 3)]
    runs: usize,
    #[arg(long, default_value_t = 250)]
    marker_every_ms: u64,
    #[arg(long)]
    no_input: bool,
    #[arg(long)]
    open_view: bool,
    #[arg(long, default_value_t = 0)]
    wakes: usize,
    #[arg(long = "process", value_name = "LABEL=PID")]
    processes: Vec<Process>,
    #[arg(long, default_value = "unknown")]
    commit: String,
    #[arg(long = "note", value_name = "KEY=VALUE", value_parser = parse_note)]
    notes: Vec<(String, String)>,
    #[arg(long)]
    json: bool,
}

fn parse_note(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .ok_or_else(|| format!("{text}: expected key=value"))
}

impl BenchArgs {
    fn options(&self) -> BenchOptions {
        BenchOptions {
            peer: self.peer.clone(),
            duration: Duration::from_secs_f64(self.seconds.max(0.5)),
            runs: self.runs.max(1),
            marker_every: Duration::from_millis(self.marker_every_ms.max(10)),
            send_input: !self.no_input,
            open_view: self.open_view,
            wakes: self.wakes,
            processes: self.processes.clone(),
            commit: self.commit.clone(),
            notes: self.notes.iter().cloned().collect(),
        }
    }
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

pub async fn run(cli: Cli) -> Result<u8, HopError> {
    let paths = Paths::resolve(cli.config_dir, cli.state_dir);
    let succeeded = |done: Result<(), HopError>| done.map(|()| 0);
    match cli.command {
        Command::Init { name } => succeeded(init(&paths, &name)),
        Command::Pair { json } => succeeded(pair(&paths, json)),
        Command::Wake { to, text } => succeeded(wake(&paths, &to, &text).await),
        Command::Status { json } => succeeded(status(&paths, json).await),
        Command::Inbox { json } => succeeded(inbox(&paths, json)),
        Command::View { peer } => succeeded(view(&paths, &peer).await),
        Command::Bench(args) => succeeded(bench(&paths, &args).await),
        Command::To {
            machine,
            json,
            dry_run,
        } => hop_to_or_back(&paths, &Request::HopTo { machine, dry_run }, json).await,
        Command::Back { json, dry_run } => {
            hop_to_or_back(&paths, &Request::HopBack { dry_run }, json).await
        }
        Command::Seat { json } => seat(&paths, json).await,
        Command::Mcp => succeeded(crate::mcp::serve(&paths).await),
    }
}

pub async fn ask_hop(paths: &Paths, request: &Request) -> HopReport {
    match control::ask_waiting(&paths.socket(), request, control::HOP_ANSWER_TIMEOUT).await {
        Ok(Answer::Hopped(report)) => report,
        Ok(_) => HopReport {
            outcome: HopOutcome::Failed,
            seat: None,
            machine: None,
            message: "hopd answered something other than a hop result".to_owned(),
            micros: 0,
        },
        Err(error) => HopReport {
            outcome: HopOutcome::Failed,
            seat: None,
            machine: None,
            message: error.to_string(),
            micros: 0,
        },
    }
}

async fn hop_to_or_back(paths: &Paths, request: &Request, json: bool) -> Result<u8, HopError> {
    let report = ask_hop(paths, request).await;
    match json {
        true => println!("{}", serde_json::to_string(&report).unwrap_or_default()),
        false => println!("{}", report.message),
    }
    Ok(report.outcome.exit_code())
}

pub async fn ask_seat(paths: &Paths) -> Result<SeatReport, HopError> {
    match control::ask(&paths.socket(), &Request::Seat).await? {
        Answer::Seat(report) => Ok(report),
        _ => Err(HopError::BadAnswer(
            "hopd answered something other than the seat".to_owned(),
        )),
    }
}

pub fn describe_seat(report: &SeatReport) -> String {
    let seen = report
        .machines
        .iter()
        .map(|machine| match machine.last_input_age_millis {
            Some(age) => format!("{} {:.1} s ago", machine.machine, age as f64 / 1000.0),
            None => format!("{} never", machine.machine),
        })
        .collect::<Vec<_>>()
        .join(", ");
    match &report.seat {
        Some(seat) => format!("you are at {seat} (last real input: {seen})"),
        None => format!("seat unknown: no machine has reported real input yet ({seen})"),
    }
}

async fn seat(paths: &Paths, json: bool) -> Result<u8, HopError> {
    let report = ask_seat(paths).await?;
    match json {
        true => println!("{}", to_json(&report)?),
        false => println!("{}", describe_seat(&report)),
    }
    Ok(match report.seat {
        Some(_) => 0,
        None => 3,
    })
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

pub struct QueuedWake {
    pub id: String,
    pub recipients: Vec<String>,
    pub daemon_poked: bool,
}

pub async fn queue_wake(
    paths: &Paths,
    to: &[String],
    text: String,
) -> Result<QueuedWake, HopError> {
    let policy = load_policy(paths)?;
    let recipients = recipients(&policy, to)?;
    let text = WakeText::parse(&text)?;
    std::fs::create_dir_all(&paths.state)?;
    let wakeup = Store::open(&paths.database())?.enqueue(text, &recipients, UnixMillis::now())?;
    Ok(QueuedWake {
        id: wakeup.id.to_string(),
        recipients: recipients.iter().map(ToString::to_string).collect(),
        daemon_poked: control::ask(&paths.socket(), &Request::Poke).await.is_ok(),
    })
}

async fn wake(paths: &Paths, to: &[String], text: &str) -> Result<(), HopError> {
    let queued = queue_wake(paths, to, text.to_owned()).await?;
    let names = queued.recipients.join(", ");
    match queued.daemon_poked {
        true => println!("queued wake-up {} for {names}", queued.id),
        false => println!(
            "queued wake-up {} for {names}; hopd is not running, it goes out when hopd starts",
            queued.id
        ),
    }
    Ok(())
}

async fn bench(paths: &Paths, args: &BenchArgs) -> Result<(), HopError> {
    let report = crate::bench::run(paths, &args.options()).await?;
    match args.json {
        true => println!("{}", to_json(&report)?),
        false => print_bench(&report),
    }
    Ok(())
}

fn print_bench(report: &Report) {
    println!(
        "{} viewing {} over {}, {} runs of {} s",
        report.machine,
        report.peer,
        report.transport.as_deref().unwrap_or("no link"),
        report.runs,
        report.seconds_per_run
    );
    let measurements = &report.measurements;
    [
        ("input to photon (ms)", &measurements.input_to_photon_ms),
        ("full-screen frame rate (fps)", &measurements.frame_rate_fps),
        ("text SSIM", &measurements.text_sharpness.ssim),
        ("text PSNR (dB)", &measurements.text_sharpness.psnr_db),
        (
            "click to remote screen (ms)",
            &measurements.click_to_screen_ms,
        ),
        ("back action (ms)", &measurements.back_ms),
        ("GPU busy (%)", &measurements.gpu_percent),
    ]
    .into_iter()
    .chain(
        measurements
            .cpu_percent
            .iter()
            .map(|(label, measured)| (label.as_str(), measured)),
    )
    .for_each(|(name, measured)| println!("  {name}: {}", describe(measured)));
}

fn describe(measured: &Measured) -> String {
    match measured {
        Measured::Measured {
            median,
            min,
            max,
            samples,
            ..
        } => format!("{median} (runs {min} to {max}, {samples} samples)"),
        Measured::Lossless => "lossless (identical to the source)".to_owned(),
        Measured::Waiting { reason } => format!("waiting: {reason}"),
    }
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
