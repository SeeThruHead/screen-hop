use std::time::Duration;

use futures::StreamExt;
use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{WakeOutcome, WakeupAck};
use hop_store::Pending;
use hop_wakeup::UnixMillis;

use crate::context::Shared;
use crate::metrics::Event;

const SWEEP_EVERY: Duration = Duration::from_secs(1);
const FIRST_RETRY_MILLIS: u64 = 1_000;
const LONGEST_RETRY_MILLIS: u64 = 30_000;

pub fn retry_after(attempts: u32) -> u64 {
    FIRST_RETRY_MILLIS
        .saturating_mul(1u64 << attempts.min(16))
        .min(LONGEST_RETRY_MILLIS)
}

pub struct WakeupAcks {
    context: Shared,
    peer: MachineName,
}

impl WakeupAcks {
    pub fn open(context: &Shared, peer: &MachineName, agreed: Agreed) -> Option<WakeupAcks> {
        agreed.may_send(Channel::Wakeup).then(|| WakeupAcks {
            context: context.clone(),
            peer: peer.clone(),
        })
    }

    pub fn acked(&self, ack: WakeupAck) {
        let now = UnixMillis::now();
        match ack.outcome {
            WakeOutcome::Delivered => self.delivered(ack, now),
            WakeOutcome::Busy { retry_after_millis } => self.busy(ack, now, retry_after_millis),
        }
    }

    fn delivered(&self, ack: WakeupAck, now: UnixMillis) {
        let created_at = self
            .context
            .with_store(|store| store.undelivered())
            .unwrap_or_default()
            .into_iter()
            .find(|pending| pending.wakeup.id == ack.id && pending.recipient == self.peer)
            .map(|pending| pending.wakeup.created_at);
        let marked = self
            .context
            .with_store(|store| store.mark_delivered(ack.id, &self.peer, now));
        if let (Ok(()), Some(created_at)) = (marked, created_at) {
            self.context.metrics.emit(Event::WakeAcked {
                peer: self.peer.to_string(),
                id: ack.id.to_string(),
                enqueue_to_ack_millis: now.0.saturating_sub(created_at.0),
            });
        }
    }

    fn busy(&self, ack: WakeupAck, now: UnixMillis, retry_after_millis: u64) {
        let until = UnixMillis(now.0.saturating_add(retry_after_millis));
        let _ = self
            .context
            .with_store(|store| store.defer(ack.id, &self.peer, until));
        self.context.metrics.emit(Event::WakeBusy {
            peer: self.peer.to_string(),
            id: ack.id.to_string(),
            retry_after_millis,
        });
    }
}

pub fn link_up(context: &Shared, peer: &MachineName) {
    let _ = context.with_store(|store| store.make_due(peer, UnixMillis::now()));
    context.outbox_due.notify_one();
}

pub async fn deliver_forever(context: Shared) {
    futures::stream::repeat(())
        .then(|()| {
            let context = context.clone();
            async move {
                let _ = tokio::time::timeout(SWEEP_EVERY, context.outbox_due.notified()).await;
                context
            }
        })
        .for_each(|context| async move { deliver_due(&context) })
        .await;
}

fn deliver_due(context: &Shared) {
    let now = UnixMillis::now();
    context
        .with_store(|store| store.due(now))
        .unwrap_or_default()
        .into_iter()
        .for_each(|pending| attempt(context, pending, now));
}

fn attempt(context: &Shared, pending: Pending, now: UnixMillis) {
    let sender = context
        .link_to(&pending.recipient)
        .and_then(|link| link.wakeup);
    let sent = sender.is_some_and(|sender| sender.send(pending.wakeup.clone()));
    if sent {
        context.metrics.emit(Event::WakeSent {
            peer: pending.recipient.to_string(),
            id: pending.wakeup.id.to_string(),
            attempt: pending.attempts + 1,
        });
    }
    let until = UnixMillis(now.0.saturating_add(retry_after(pending.attempts)));
    let _ = context.with_store(|store| store.defer(pending.wakeup.id, &pending.recipient, until));
}
