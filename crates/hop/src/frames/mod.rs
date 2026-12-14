pub mod canvas;
pub mod client;
pub mod wire;

mod capture;
mod viewer;

use std::path::Path;
use std::time::Duration;

use futures::StreamExt;
use hop_codec::{TILE_HEIGHT, TILE_WIDTH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};

use crate::context::Shared;
use crate::error::HopError;
use crate::metrics::Event;
use wire::{ClientMessage, DaemonMessage, OLDEST_VERSION, RoleRequest, VERSION, WireError};

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum FrameSocketError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Wire(#[from] WireError),
    #[error(transparent)]
    Frame(#[from] hop_codec::CodecError),
    #[error("no Hello within {HELLO_TIMEOUT:?}")]
    Timeout,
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
            tokio::spawn(attach(context.clone(), stream));
            futures::future::ready(())
        })
        .await;
}

async fn attach(context: Shared, stream: UnixStream) {
    let (mut reader, writer) = stream.into_split();
    let hello = tokio::time::timeout(HELLO_TIMEOUT, read_client(&mut reader))
        .await
        .map_err(|_| FrameSocketError::Timeout)
        .and_then(|read| read);
    match hello {
        Ok(ClientMessage::Hello { version, role }) if spoken(version) => {
            let client = Client {
                version,
                reader,
                writer,
            };
            match role {
                RoleRequest::Capture => capture::serve(context, client).await,
                RoleRequest::Viewer { peer } => viewer::serve(context, peer, client).await,
            }
        }
        Ok(ClientMessage::Hello { version, .. }) => {
            refuse(
                &context,
                writer,
                "unknown",
                format!("frame socket version {version} is not {OLDEST_VERSION} to {VERSION}"),
            )
            .await
        }
        Ok(_) => {
            refuse(
                &context,
                writer,
                "unknown",
                "the first message must be Hello",
            )
            .await
        }
        Err(error) => refuse(&context, writer, "unknown", error.to_string()).await,
    }
}

pub async fn read_client(reader: &mut OwnedReadHalf) -> Result<ClientMessage, FrameSocketError> {
    let prefix = reader.read_u32_le().await?.to_le_bytes();
    let mut body = vec![0u8; wire::body_length(prefix)?];
    reader.read_exact(&mut body).await?;
    Ok(ClientMessage::decode(&body)?)
}

pub async fn write_daemon(
    writer: &mut OwnedWriteHalf,
    message: &DaemonMessage,
) -> std::io::Result<()> {
    let body = message.encode();
    writer.write_all(&wire::length_prefix(&body)).await?;
    writer.write_all(&body).await
}

pub struct Client {
    pub version: u16,
    pub reader: OwnedReadHalf,
    pub writer: OwnedWriteHalf,
}

fn spoken(version: u16) -> bool {
    (OLDEST_VERSION..=VERSION).contains(&version)
}

fn welcome(version: u16) -> DaemonMessage {
    DaemonMessage::Welcome {
        version,
        tile_width: u16::try_from(TILE_WIDTH).unwrap_or(u16::MAX),
        tile_height: u16::try_from(TILE_HEIGHT).unwrap_or(u16::MAX),
    }
}

async fn refuse(
    context: &Shared,
    mut writer: OwnedWriteHalf,
    role: &str,
    reason: impl Into<String>,
) {
    let reason = reason.into();
    context.metrics.emit(Event::FrameClientRefused {
        role: role.to_owned(),
        reason: reason.clone(),
    });
    let _ = write_daemon(&mut writer, &DaemonMessage::Refused { reason }).await;
    let _ = writer.shutdown().await;
}
