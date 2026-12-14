use std::time::Duration;

use futures::StreamExt;
use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{Message, WakeOutcome, WakeupAck};
use hop_store::{InboxEntry, Received};
use hop_wakeup::{UnixMillis, WakeId, Wakeup};
use tokio::sync::mpsc;

use crate::context::Shared;
use crate::metrics::Event;

const SWEEP_EVERY: Duration = Duration::from_secs(1);

pub struct WakeupInbox {
    context: Shared,
    peer: MachineName,
    replies: mpsc::Sender<Message>,
}

impl WakeupInbox {
    pub fn open(
        context: &Shared,
        peer: &MachineName,
        agreed: Agreed,
        replies: &mpsc::Sender<Message>,
    ) -> Option<WakeupInbox> {
        agreed.may_receive(Channel::Wakeup).then(|| WakeupInbox {
            context: context.clone(),
            peer: peer.clone(),
            replies: replies.clone(),
        })
    }

    pub fn receive(&self, wakeup: Wakeup) {
        let received = self
            .context
            .with_store(|store| store.receive(&self.peer, &wakeup, UnixMillis::now()));
        let outcome = match received {
            Ok(Received::New) => Some(self.accepted(&wakeup, false)),
            Ok(Received::Duplicate) => Some(self.accepted(&wakeup, true)),
            Ok(Received::Busy(limited)) => Some(WakeOutcome::Busy {
                retry_after_millis: limited.retry_after_millis,
            }),
            Err(_) => None,
        };
        if let Some(outcome) = outcome {
            let _ = self.replies.try_send(Message::WakeupAck(WakeupAck {
                id: wakeup.id,
                outcome,
            }));
        }
    }

    fn accepted(&self, wakeup: &Wakeup, duplicate: bool) -> WakeOutcome {
        self.context.metrics.emit(Event::WakeReceived {
            peer: self.peer.to_string(),
            id: wakeup.id.to_string(),
            duplicate,
        });
        self.context.inbox_changed.notify_one();
        WakeOutcome::Delivered
    }
}

pub async fn show_forever(context: Shared) {
    futures::stream::repeat(())
        .then(|()| {
            let context = context.clone();
            async move {
                let _ = tokio::time::timeout(SWEEP_EVERY, context.inbox_changed.notified()).await;
                context
            }
        })
        .for_each(|context| async move { show_unshown(&context) })
        .await;
}

fn show_unshown(context: &Shared) {
    if context.notifier.delegates_to_app() {
        return;
    }
    unshown(context)
        .into_iter()
        .for_each(|entry| show(context, &entry));
}

fn unshown(context: &Shared) -> Vec<InboxEntry> {
    context
        .with_store(|store| store.unshown())
        .unwrap_or_default()
}

pub fn hand_to_app(context: &Shared) -> Vec<InboxEntry> {
    let entries = unshown(context);
    entries.iter().for_each(|entry| show(context, entry));
    entries
}

fn show(context: &Shared, entry: &InboxEntry) {
    let now = UnixMillis::now();
    context.notifier.show(context.clone(), entry, now);
    let _ = context.with_store(|store| store.mark_shown(entry.wakeup.id, &entry.sender, now));
    context.metrics.emit(Event::WakeShown {
        peer: entry.sender.to_string(),
        id: entry.wakeup.id.to_string(),
        receive_to_show_millis: now.0.saturating_sub(entry.received_at.0),
    });
}

pub fn clicked_in_app(context: &Shared, sender: &MachineName, id: WakeId) -> bool {
    let entry = context
        .with_store(|store| store.inbox())
        .unwrap_or_default()
        .into_iter()
        .find(|entry| entry.wakeup.id == id && &entry.sender == sender);
    let Some(entry) = entry else {
        return false;
    };
    let shown_at = entry.shown_at.unwrap_or(entry.received_at);
    clicked(context, &entry, shown_at);
    true
}

pub fn clicked(context: &Shared, entry: &InboxEntry, shown_at: UnixMillis) {
    let now = UnixMillis::now();
    let _ = context.with_store(|store| store.mark_clicked(entry.wakeup.id, &entry.sender, now));
    context.metrics.emit(Event::WakeClicked {
        peer: entry.sender.to_string(),
        id: entry.wakeup.id.to_string(),
        show_to_click_millis: now.0.saturating_sub(shown_at.0),
    });
}
