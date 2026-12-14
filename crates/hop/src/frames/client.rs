use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use crate::frames::wire::{
    ClientMessage, DaemonMessage, RoleRequest, VERSION, WireError, body_length, length_prefix,
};

const WELCOME_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum FrameClientError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Wire(#[from] WireError),
    #[error("hopd refused: {0}")]
    Refused(String),
    #[error("hopd answered Hello with something other than Welcome")]
    NoWelcome,
}

pub struct Attached {
    pub reader: UnixStream,
    pub writer: UnixStream,
}

pub fn attach(path: &Path, role: RoleRequest) -> Result<Attached, FrameClientError> {
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(WELCOME_TIMEOUT))?;
    write_message(
        &stream,
        &ClientMessage::Hello {
            version: VERSION,
            role,
        },
    )?;
    match read_message(&stream)? {
        DaemonMessage::Welcome { .. } => {}
        DaemonMessage::Refused { reason } => return Err(FrameClientError::Refused(reason)),
        _ => return Err(FrameClientError::NoWelcome),
    }
    stream.set_read_timeout(None)?;
    Ok(Attached {
        writer: stream.try_clone()?,
        reader: stream,
    })
}

pub fn write_message(mut stream: &UnixStream, message: &ClientMessage) -> std::io::Result<()> {
    let body = message.encode();
    stream.write_all(&length_prefix(&body))?;
    stream.write_all(&body)
}

pub fn read_message(mut stream: &UnixStream) -> Result<DaemonMessage, FrameClientError> {
    let mut prefix = [0u8; 4];
    stream.read_exact(&mut prefix)?;
    let mut body = vec![0u8; body_length(prefix)?];
    stream.read_exact(&mut body)?;
    Ok(DaemonMessage::decode(&body)?)
}
