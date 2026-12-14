use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::Command;

use crate::error::HopError;
use crate::paths::Paths;

const VIEWER_TIMEOUT: Duration = Duration::from_secs(2);
const VIEWER_BINARY: &str = "hop-viewer";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewReason {
    Click,
    Command,
}

impl ViewReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewReason::Click => "click",
            ViewReason::Command => "command",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewRequest {
    pub peer: String,
    pub requested_at_micros: u64,
    pub reason: ViewReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewAnswer {
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackRequest {
    pub back: BackAsked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackAsked {
    pub requested_at_micros: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackOutcome {
    WentBack,
    NothingToGoBackTo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackAnswer {
    pub back: BackOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LauncherRequest {
    Back(BackRequest),
    Show(ViewRequest),
}

pub fn unix_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| u64::try_from(since.as_micros()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl ViewRequest {
    pub fn now(peer: &str, reason: ViewReason) -> ViewRequest {
        ViewRequest {
            peer: peer.to_owned(),
            requested_at_micros: unix_micros(),
            reason,
        }
    }
}

pub async fn show(paths: &Paths, request: &ViewRequest) -> Result<(), HopError> {
    match ask_viewer::<_, ViewAnswer>(&paths.viewer(), request).await {
        Ok(_) => Ok(()),
        Err(_) => start_viewer(paths, request),
    }
}

pub async fn back(paths: &Paths) -> Result<BackOutcome, HopError> {
    let request = BackRequest {
        back: BackAsked {
            requested_at_micros: unix_micros(),
        },
    };
    ask_viewer::<_, BackAnswer>(&paths.viewer(), &request)
        .await
        .map(|answer| answer.back)
}

pub async fn ask_viewer<Q: Serialize, A: serde::de::DeserializeOwned>(
    path: &Path,
    request: &Q,
) -> Result<A, HopError> {
    let down = || HopError::ViewerDown(path.to_path_buf());
    let stream = tokio::time::timeout(VIEWER_TIMEOUT, UnixStream::connect(path))
        .await
        .map_err(|_| down())?
        .map_err(|_| down())?;
    let (reader, mut writer) = stream.into_split();
    let text = serde_json::to_string(request).map_err(|e| HopError::BadAnswer(e.to_string()))?;
    writer.write_all(format!("{text}\n").as_bytes()).await?;
    let line = tokio::time::timeout(VIEWER_TIMEOUT, BufReader::new(reader).lines().next_line())
        .await
        .map_err(|_| down())??
        .ok_or_else(down)?;
    serde_json::from_str(&line).map_err(|e| HopError::BadAnswer(e.to_string()))
}

fn start_viewer(paths: &Paths, request: &ViewRequest) -> Result<(), HopError> {
    Command::new(viewer_binary())
        .arg("--config-dir")
        .arg(&paths.config)
        .arg("--state-dir")
        .arg(&paths.state)
        .arg("show")
        .arg(&request.peer)
        .arg("--requested-at-micros")
        .arg(request.requested_at_micros.to_string())
        .arg("--reason")
        .arg(request.reason.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| HopError::ViewerMissing(error.to_string()))
}

fn viewer_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(VIEWER_BINARY)))
        .filter(|sibling| sibling.exists())
        .unwrap_or_else(|| PathBuf::from(VIEWER_BINARY))
}
