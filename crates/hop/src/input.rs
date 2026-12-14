use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{InputEvent, Message};
use tokio::sync::mpsc;

use crate::context::Shared;
use crate::frames::wire::LocalInput;
use crate::metrics::Event;

#[derive(Clone)]
pub struct CaptureInput {
    pub id: u64,
    pub sender: mpsc::Sender<LocalInput>,
}

#[derive(Clone)]
pub struct InputSender(mpsc::Sender<Message>);

impl InputSender {
    pub fn open(agreed: Agreed, outgoing: &mpsc::Sender<Message>) -> Option<InputSender> {
        agreed
            .may_send(Channel::Input)
            .then(|| InputSender(outgoing.clone()))
    }

    pub async fn send(&self, event: InputEvent) -> bool {
        self.0.send(Message::InputEvent(event)).await.is_ok()
    }
}

pub struct InputInbox {
    context: Shared,
    peer: MachineName,
}

impl InputInbox {
    pub fn open(context: &Shared, peer: &MachineName, agreed: Agreed) -> Option<InputInbox> {
        agreed.may_receive(Channel::Input).then(|| InputInbox {
            context: context.clone(),
            peer: peer.clone(),
        })
    }

    pub async fn receive(&self, event: InputEvent) {
        let local = LocalInput {
            marker: event.marker,
            kind: event.kind,
        };
        let delivered = match self.context.capture_input() {
            Some(capture) => capture.sender.send(local).await.is_ok(),
            None => false,
        };
        if delivered {
            crate::seat::injected_local_input(&self.context);
        }
        let peer = self.peer.to_string();
        let outcome = match delivered {
            true => Event::InputDelivered {
                peer,
                seq: event.seq,
                marker: event.marker,
            },
            false => Event::InputDiscarded {
                peer,
                reason: "no capture source is attached".to_owned(),
            },
        };
        let worth_a_line = !delivered || event.marker.is_some();
        if worth_a_line {
            self.context.metrics.emit(outcome);
        }
    }
}
