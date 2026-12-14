use std::time::{Duration, Instant};

use futures::{StreamExt, TryStreamExt};
use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{Message, Presence};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_stream::wrappers::WatchStream;

use crate::context::Shared;
use crate::presence::{Sighting, seat_of};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineSeen {
    pub machine: String,
    pub here: bool,
    pub last_input_age_millis: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatReport {
    pub seat: Option<String>,
    pub here: String,
    pub machines: Vec<MachineSeen>,
}

pub fn sightings(context: &Shared) -> Vec<Sighting> {
    let mine = Sighting {
        machine: context.me.name.clone(),
        here: true,
        last_input: context.presence.borrow().last_real_input(),
    };
    let peers = context
        .peer_presence_snapshot()
        .into_iter()
        .map(|(machine, last_input)| Sighting {
            machine,
            here: false,
            last_input,
        });
    std::iter::once(mine).chain(peers).collect()
}

pub fn current(context: &Shared) -> Option<Sighting> {
    seat_of(&sightings(context)).cloned()
}

pub fn report(context: &Shared) -> SeatReport {
    let now = Instant::now();
    let sightings = sightings(context);
    SeatReport {
        seat: seat_of(&sightings).map(|seat| seat.machine.to_string()),
        here: context.me.name.to_string(),
        machines: sightings
            .iter()
            .map(|sighting| MachineSeen {
                machine: sighting.machine.to_string(),
                here: sighting.here,
                last_input_age_millis: sighting.age(now).map(millis),
            })
            .collect(),
    }
}

pub fn observed_local_input(context: &Shared, input_at: Instant) {
    context
        .presence
        .send_if_modified(|presence| replaced(presence, presence.observed(input_at)));
}

pub fn injected_local_input(context: &Shared) {
    let now = Instant::now();
    context
        .presence
        .send_if_modified(|presence| replaced(presence, presence.injected(now)));
}

fn replaced<T: PartialEq + Copy>(current: &mut T, next: T) -> bool {
    let changed = *current != next;
    *current = next;
    changed
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

pub struct PresenceReporter {
    context: Shared,
    outgoing: mpsc::Sender<Message>,
}

impl PresenceReporter {
    pub fn open(
        context: &Shared,
        agreed: Agreed,
        outgoing: &mpsc::Sender<Message>,
    ) -> Option<PresenceReporter> {
        agreed
            .may_receive(Channel::Steer)
            .then(|| PresenceReporter {
                context: context.clone(),
                outgoing: outgoing.clone(),
            })
    }

    pub async fn report_forever(self) {
        let PresenceReporter { context, outgoing } = self;
        let _ = WatchStream::new(context.presence.subscribe())
            .map(|presence| presence.last_real_input())
            .map(|last_input| {
                Ok::<_, mpsc::error::SendError<Message>>(Message::Presence(Presence {
                    last_input_age_micros: last_input
                        .map(|input| micros(Instant::now().saturating_duration_since(input))),
                }))
            })
            .try_for_each(|message| outgoing.send(message))
            .await;
    }
}

pub fn heard_presence(context: &Shared, peer: &MachineName, link_id: u64, presence: Presence) {
    let last_input = presence
        .last_input_age_micros
        .and_then(|age| Instant::now().checked_sub(Duration::from_micros(age)));
    context.peer_presence_heard(peer, link_id, last_input);
}
