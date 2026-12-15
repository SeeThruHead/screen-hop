use std::path::Path;
use std::time::{Duration, Instant};

use futures::StreamExt;
use hop_policy::{ChannelSet, MachineName};
use hop_wakeup::WakeId;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::unix::OwnedReadHalf;
use tokio::net::{UnixListener, UnixStream};

use crate::app_steer::{AppOutcome, SteerForApp};
use crate::context::Shared;
use crate::error::HopError;
use crate::inbox;
use crate::metrics::Event;
use crate::seat::{self, SeatReport};
use crate::steer::{self, Hop, HopOutcome, HopReport};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
pub const HOP_ANSWER_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    Status,
    Poke,
    TakeWakeups,
    Clicked {
        from: String,
        id: String,
    },
    ViewShown {
        peer: String,
        open_to_picture_micros: u64,
    },
    BackDone {
        back_micros: u64,
        returned: bool,
    },
    ViewRate {
        peer: String,
        presented: u64,
        batches: u64,
        over_micros: u64,
    },
    InputPainted {
        peer: String,
        marker: u64,
        input_to_paint_micros: u64,
    },
    HopTo {
        machine: String,
        #[serde(default)]
        dry_run: bool,
    },
    HopBack {
        #[serde(default)]
        dry_run: bool,
    },
    Seat,
    LocalInput {
        idle_micros: u64,
    },
    TakeSteer,
    Steered {
        id: u64,
        outcome: AppOutcome,
        #[serde(default)]
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WakeupForApp {
    pub from: String,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkStatus {
    pub peer: String,
    pub kind: String,
    pub address: String,
    pub sends: ChannelSet,
    pub receives: ChannelSet,
    pub since_millis: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub name: String,
    pub key: String,
    pub listen: String,
    pub links: Vec<LinkStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Status(DaemonStatus),
    Poked,
    Wakeups { wakeups: Vec<WakeupForApp> },
    Recorded { known: bool },
    Hopped(HopReport),
    Seat(SeatReport),
    Steer { steer: Option<SteerForApp> },
}

pub fn status(context: &Shared) -> DaemonStatus {
    let links = context
        .links_snapshot()
        .into_iter()
        .map(|(peer, link)| LinkStatus {
            peer: peer.to_string(),
            kind: link.kind,
            address: link.address,
            sends: link.agreed.outbound(),
            receives: link.agreed.inbound(),
            since_millis: link.since.0,
        })
        .collect();
    DaemonStatus {
        name: context.me.name.to_string(),
        key: context.me.identity.public().encode(),
        listen: context.listen.clone(),
        links,
    }
}

pub fn bind(path: &Path) -> Result<UnixListener, HopError> {
    let _ = std::fs::remove_file(path);
    Ok(UnixListener::bind(path)?)
}

pub async fn serve_forever(context: Shared, listener: UnixListener) {
    futures::stream::repeat(())
        .then(|()| listener.accept())
        .filter_map(|accepted| futures::future::ready(accepted.ok()))
        .for_each(|(stream, _)| {
            tokio::spawn(answer(context.clone(), stream));
            futures::future::ready(())
        })
        .await;
}

async fn answer(context: Shared, stream: UnixStream) {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let line = lines.next_line().await.ok().flatten();
    let request = line.and_then(|line| serde_json::from_str::<Request>(&line).ok());
    let reply = match request {
        Some(Request::TakeSteer) => take_steer_while_app_listens(&context, &mut lines).await,
        Some(request) => Some(reply_to(&context, request).await),
        None => None,
    };
    if let Some(text) = reply.and_then(|reply| serde_json::to_string(&reply).ok()) {
        let _ = writer.write_all(format!("{text}\n").as_bytes()).await;
    }
}

async fn take_steer_while_app_listens(
    context: &Shared,
    app_connection: &mut Lines<BufReader<OwnedReadHalf>>,
) -> Option<Answer> {
    tokio::select! {
        steer = context.app.take() => Some(Answer::Steer { steer }),
        _ = app_connection.next_line() => None,
    }
}

async fn reply_to(context: &Shared, request: Request) -> Answer {
    match request {
        Request::HopTo { machine, dry_run } => Answer::Hopped(match MachineName::parse(&machine) {
            Ok(machine) => steer::hop(context, Hop::To(machine), dry_run).await,
            Err(error) => HopReport {
                outcome: HopOutcome::Refused,
                seat: None,
                machine: Some(machine),
                message: error.to_string(),
                micros: 0,
            },
        }),
        Request::HopBack { dry_run } => {
            Answer::Hopped(steer::hop(context, Hop::Back, dry_run).await)
        }
        Request::TakeSteer => Answer::Steer {
            steer: context.app.take().await,
        },
        Request::Seat => Answer::Seat(seat::report(context)),
        Request::LocalInput { idle_micros } => {
            let input_at = Instant::now().checked_sub(Duration::from_micros(idle_micros));
            input_at
                .into_iter()
                .for_each(|input_at| seat::observed_local_input(context, input_at));
            Answer::Recorded { known: true }
        }
        Request::Steered {
            id,
            outcome,
            detail,
        } => Answer::Recorded {
            known: context.app.answered(id, outcome, detail),
        },
        Request::Status => Answer::Status(status(context)),
        Request::Poke => {
            context.outbox_due.notify_one();
            Answer::Poked
        }
        Request::TakeWakeups => Answer::Wakeups {
            wakeups: inbox::hand_to_app(context)
                .into_iter()
                .map(|entry| WakeupForApp {
                    from: entry.sender.to_string(),
                    id: entry.wakeup.id.to_string(),
                    text: entry.wakeup.text.as_str().to_owned(),
                })
                .collect(),
        },
        Request::Clicked { from, id } => Answer::Recorded {
            known: click_known(context, &from, &id),
        },
        Request::ViewShown {
            peer,
            open_to_picture_micros,
        } => {
            context.metrics.emit(Event::ViewShown {
                peer,
                open_to_picture_micros,
            });
            Answer::Recorded { known: true }
        }
        Request::BackDone {
            back_micros,
            returned,
        } => {
            context.metrics.emit(Event::BackDone {
                back_micros,
                returned,
            });
            Answer::Recorded { known: true }
        }
        Request::ViewRate {
            peer,
            presented,
            batches,
            over_micros,
        } => {
            context.metrics.emit(Event::ViewRate {
                peer,
                presented,
                batches,
                over_micros,
            });
            Answer::Recorded { known: true }
        }
        Request::InputPainted {
            peer,
            marker,
            input_to_paint_micros,
        } => {
            context.metrics.emit(Event::InputPainted {
                peer,
                marker,
                input_to_paint_micros,
            });
            Answer::Recorded { known: true }
        }
    }
}

fn click_known(context: &Shared, from: &str, id: &str) -> bool {
    let sender = MachineName::parse(from).ok();
    let id = WakeId::parse(id);
    sender
        .zip(id)
        .is_some_and(|(sender, id)| inbox::clicked_in_app(context, &sender, id))
}

pub async fn ask(path: &Path, request: &Request) -> Result<Answer, HopError> {
    ask_waiting(path, request, ANSWER_TIMEOUT).await
}

pub async fn ask_waiting(
    path: &Path,
    request: &Request,
    answer_within: Duration,
) -> Result<Answer, HopError> {
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, UnixStream::connect(path))
        .await
        .map_err(|_| HopError::DaemonDown(path.to_path_buf()))?
        .map_err(|_| HopError::DaemonDown(path.to_path_buf()))?;
    let (reader, mut writer) = stream.into_split();
    let text = serde_json::to_string(request).map_err(|e| HopError::BadAnswer(e.to_string()))?;
    writer.write_all(format!("{text}\n").as_bytes()).await?;
    let line = tokio::time::timeout(answer_within, BufReader::new(reader).lines().next_line())
        .await
        .map_err(|_| HopError::BadAnswer(format!("no answer in {} s", answer_within.as_secs())))??
        .ok_or_else(|| HopError::BadAnswer("empty answer".to_owned()))?;
    serde_json::from_str(&line).map_err(|e| HopError::BadAnswer(e.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn steer_lines_match_what_the_mac_app_sends_and_reads() {
        let steered: Request = serde_json::from_str(
            r#"{"id":7,"outcome":"nothing_to_go_back_to","request":"steered"}"#,
        )
        .unwrap();
        assert!(matches!(
            steered,
            Request::Steered {
                id: 7,
                outcome: AppOutcome::NothingToGoBackTo,
                detail: None
            }
        ));
        let answer = Answer::Steer {
            steer: Some(SteerForApp {
                id: 3,
                action: "to".to_owned(),
                machine: Some("sthdev".to_owned()),
            }),
        };
        assert_eq!(
            serde_json::to_string(&answer).unwrap(),
            r#"{"answer":"steer","steer":{"id":3,"action":"to","machine":"sthdev"}}"#
        );
        assert_eq!(
            serde_json::to_string(&Answer::Steer { steer: None }).unwrap(),
            r#"{"answer":"steer","steer":null}"#
        );
    }
}
