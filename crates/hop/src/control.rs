use std::path::Path;

use futures::StreamExt;
use hop_policy::ChannelSet;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use crate::context::Shared;
use crate::error::HopError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    Status,
    Poke,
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
    let reply = match request {
        Some(Request::Status) => Some(Answer::Status(status(&context))),
        Some(Request::Poke) => {
            context.outbox_due.notify_one();
            Some(Answer::Poked)
        }
        None => None,
    };
    if let Some(text) = reply.and_then(|reply| serde_json::to_string(&reply).ok()) {
        let _ = writer.write_all(format!("{text}\n").as_bytes()).await;
    }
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
