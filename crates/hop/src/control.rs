use std::path::Path;

use futures::StreamExt;
use hop_policy::{ChannelSet, MachineName};
use hop_wakeup::WakeId;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use crate::context::Shared;
use crate::error::HopError;
use crate::inbox;
use crate::metrics::Event;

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
    let line = BufReader::new(reader)
        .lines()
        .next_line()
        .await
        .ok()
        .flatten();
    let request = line.and_then(|line| serde_json::from_str::<Request>(&line).ok());
    let reply = request.map(|request| reply_to(&context, request));
    if let Some(text) = reply.and_then(|reply| serde_json::to_string(&reply).ok()) {
        let _ = writer.write_all(format!("{text}\n").as_bytes()).await;
    }
}

fn reply_to(context: &Shared, request: Request) -> Answer {
    match request {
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
    let stream = tokio::time::timeout(std::time::Duration::from_secs(5), UnixStream::connect(path))
        .await
        .map_err(|_| HopError::DaemonDown(path.to_path_buf()))?
        .map_err(|_| HopError::DaemonDown(path.to_path_buf()))?;
    let (reader, mut writer) = stream.into_split();
    let text = serde_json::to_string(request).map_err(|e| HopError::BadAnswer(e.to_string()))?;
    writer.write_all(format!("{text}\n").as_bytes()).await?;
    let line = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        BufReader::new(reader).lines().next_line(),
    )
    .await
    .map_err(|_| HopError::BadAnswer("no answer in 5 s".to_owned()))??
    .ok_or_else(|| HopError::BadAnswer("empty answer".to_owned()))?;
    serde_json::from_str(&line).map_err(|e| HopError::BadAnswer(e.to_string()))
}
