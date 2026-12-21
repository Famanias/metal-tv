use crate::config::AppConfig;
use crate::models::{CaptureStatus, CaptureTargets, ClipMetadata};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    GetStatus,
    ListTargets,
    SaveClip {
        game_override: Option<String>,
    },
    StartRecording {
        game_override: Option<String>,
    },
    StopRecording,
    UpdateConfig {
        config: Box<AppConfig>,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong { version: String },
    Status { status: CaptureStatus },
    Targets { targets: CaptureTargets },
    ClipSaved { clip: Box<ClipMetadata> },
    RecordingStarted { path: String },
    RecordingStopped { clip: Box<ClipMetadata> },
    Ok,
    Error { message: String },
}

pub fn encode_ndjson<T: Serialize>(msg: &T) -> Result<String, IpcError> {
    let mut line = serde_json::to_string(msg)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_ndjson<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, IpcError> {
    Ok(serde_json::from_str(line.trim())?)
}
