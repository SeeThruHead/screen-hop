use hop_store::InboxEntry;
use hop_wakeup::UnixMillis;
use tokio::process::Command;

use crate::context::Shared;
use crate::inbox;

const VIEW_ACTION: &str = "view";

#[derive(Debug, Clone)]
pub enum Notifier {
    Silent,
    Desktop { on_click: Option<String> },
    App,
}

impl Notifier {
    pub fn delegates_to_app(&self) -> bool {
        matches!(self, Notifier::App)
    }

    pub fn show(&self, context: Shared, entry: &InboxEntry, shown_at: UnixMillis) {
        match self {
            Notifier::Silent | Notifier::App => {}
            Notifier::Desktop { on_click } => {
                tokio::spawn(desktop(context, entry.clone(), shown_at, on_click.clone()));
            }
        }
    }
}

async fn desktop(
    context: Shared,
    entry: InboxEntry,
    shown_at: UnixMillis,
    on_click: Option<String>,
) {
    let output = Command::new("notify-send")
        .arg("--app-name=screen-hop")
        .arg(format!("--action={VIEW_ACTION}=Show {}", entry.sender))
        .arg("--wait")
        .arg(format!("{} needs you", entry.sender))
        .arg(escape_markup(entry.wakeup.text.as_str()))
        .kill_on_drop(true)
        .output()
        .await;
    let chose_view =
        output.is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == VIEW_ACTION);
    if !chose_view {
        return;
    }
    inbox::clicked(&context, &entry, shown_at);
    if let Some(command) = on_click {
        let _ = Command::new("sh")
            .arg("-c")
            .arg(command)
            .env("HOP_PEER", entry.sender.as_str())
            .env("HOP_WAKE_ID", entry.wakeup.id.to_string())
            .status()
            .await;
    }
}

fn escape_markup(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            other => other.to_string(),
        })
        .collect()
}
