use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::frames::wire::{
    ClientMessage, DaemonMessage, RoleRequest, VERSION, WireError, body_length, length_prefix,
};

const WELCOME_TIMEOUT: Duration = Duration::from_secs(5);
const FIRST_RETRY: Duration = Duration::from_millis(50);
const LONGEST_RETRY: Duration = Duration::from_secs(1);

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

pub fn attach_when_up(
    path: &Path,
    role: &RoleRequest,
    wait: Duration,
) -> Result<Attached, FrameClientError> {
    let give_up_at = Instant::now() + wait;
    let retries = std::iter::successors(Some(FIRST_RETRY), |delay| {
        Some((*delay * 2).min(LONGEST_RETRY))
    });
    retries
        .map(|delay| {
            let attempt = attach(path, role.clone());
            let retry = socket_not_up_yet(&attempt) && Instant::now() + delay < give_up_at;
            if retry {
                std::thread::sleep(delay);
            }
            (attempt, retry)
        })
        .find_map(|(attempt, retry)| (!retry).then_some(attempt))
        .unwrap_or_else(|| Err(FrameClientError::Io(ErrorKind::NotFound.into())))
}

fn socket_not_up_yet(attempt: &Result<Attached, FrameClientError>) -> bool {
    let Err(FrameClientError::Io(error)) = attempt else {
        return false;
    };
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::ConnectionRefused
    )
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
