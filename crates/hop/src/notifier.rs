use hop_store::InboxEntry;
use hop_wakeup::UnixMillis;
use tokio::process::Command;

use crate::context::Shared;
use crate::inbox;
use crate::paths::Paths;
use crate::view::{self, ViewReason, ViewRequest};

#[derive(Debug, Clone)]
pub enum Notifier {
    Silent,
    Desktop {
        on_click: Option<String>,
        paths: Paths,
    },
    App,
}

impl Notifier {
    pub fn delegates_to_app(&self) -> bool {
        matches!(self, Notifier::App)
    }

    pub fn show(&self, context: Shared, entry: &InboxEntry, shown_at: UnixMillis) {
        match self {
            Notifier::Silent | Notifier::App => {}
            Notifier::Desktop { on_click, paths } => {
                tokio::spawn(desktop(Shown {
                    context,
                    entry: entry.clone(),
                    shown_at,
                    on_click: on_click.clone(),
                    paths: paths.clone(),
                }));
            }
        }
    }
}

struct Shown {
    context: Shared,
    entry: InboxEntry,
    shown_at: UnixMillis,
    on_click: Option<String>,
    paths: Paths,
}

async fn desktop(shown: Shown) {
    let chose_view = desktop::ask(&shown.entry).await;
    if !chose_view {
        return;
    }
    inbox::clicked(&shown.context, &shown.entry, shown.shown_at);
    let request = ViewRequest::now(shown.entry.sender.as_str(), ViewReason::Click);
    let _ = view::show(&shown.paths, &request).await;
    if let Some(command) = shown.on_click {
        let _ = Command::new("sh")
            .arg("-c")
            .arg(command)
            .env("HOP_PEER", shown.entry.sender.as_str())
            .env("HOP_WAKE_ID", shown.entry.wakeup.id.to_string())
            .status()
            .await;
    }
}

#[cfg(target_os = "linux")]
mod desktop {
    use std::collections::HashMap;
    use std::time::Duration;

    use futures::StreamExt;
    use hop_store::InboxEntry;
    use zbus::zvariant::Value;

    const VIEW_ACTION: &str = "view";
    const APP_NAME: &str = "screen-hop";
    const NEVER_EXPIRE: i32 = 0;
    const NORMAL_URGENCY: u8 = 1;
    const GIVE_UP_AFTER: Duration = Duration::from_secs(12 * 60 * 60);

    #[zbus::proxy(
        interface = "org.freedesktop.Notifications",
        default_service = "org.freedesktop.Notifications",
        default_path = "/org/freedesktop/Notifications"
    )]
    trait Notifications {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            app_name: &str,
            replaces_id: u32,
            app_icon: &str,
            summary: &str,
            body: &str,
            actions: &[&str],
            hints: HashMap<&str, Value<'_>>,
            expire_timeout: i32,
        ) -> zbus::Result<u32>;

        #[zbus(signal)]
        fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;

        #[zbus(signal)]
        fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
    }

    enum Outcome {
        Clicked(u32, String),
        Closed(u32),
    }

    pub async fn ask(entry: &InboxEntry) -> bool {
        tokio::time::timeout(GIVE_UP_AFTER, notify_and_wait(entry))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false)
    }

    async fn notify_and_wait(entry: &InboxEntry) -> zbus::Result<bool> {
        let connection = zbus::Connection::session().await?;
        let notifications = NotificationsProxy::new(&connection).await?;
        let clicks =
            notifications
                .receive_action_invoked()
                .await?
                .filter_map(|signal| async move {
                    signal
                        .args()
                        .ok()
                        .map(|args| Outcome::Clicked(args.id, args.action_key))
                });
        let closes = notifications
            .receive_notification_closed()
            .await?
            .filter_map(
                |signal| async move { signal.args().ok().map(|args| Outcome::Closed(args.id)) },
            );
        let label = format!("Show {}", entry.sender);
        let id = notifications
            .notify(
                APP_NAME,
                0,
                "",
                &format!("{} needs you", entry.sender),
                &escape_markup(entry.wakeup.text.as_str()),
                &[VIEW_ACTION, &label],
                HashMap::from([("urgency", Value::U8(NORMAL_URGENCY))]),
                NEVER_EXPIRE,
            )
            .await?;
        let answer = futures::stream::select(clicks.boxed(), closes.boxed())
            .filter_map(|outcome| async move {
                match outcome {
                    Outcome::Clicked(clicked, key) if clicked == id => Some(key == VIEW_ACTION),
                    Outcome::Closed(closed) if closed == id => Some(false),
                    _ => None,
                }
            })
            .boxed()
            .next()
            .await;
        Ok(answer.unwrap_or(false))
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
}

#[cfg(not(target_os = "linux"))]
mod desktop {
    use hop_store::InboxEntry;

    pub async fn ask(_: &InboxEntry) -> bool {
        false
    }
}
