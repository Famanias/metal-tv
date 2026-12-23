use crate::config::AppConfig;
use crate::models::{CaptureStatus, CaptureTargets, ClipMetadata};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::Duration;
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
    /// The Google sign-in was added, changed or removed.
    DriveChanged,
    /// Upload this clip, whatever its age or kind.
    UploadClip {
        path: PathBuf,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong { version: String },
    Status { status: Box<CaptureStatus> },
    Targets { targets: CaptureTargets },
    ClipSaved { clip: Box<ClipMetadata> },
    RecordingStarted { path: String },
    RecordingStopped { clip: Box<ClipMetadata> },
    Ok,
    Error { message: String },
}

/// Sends one request to the recorder on `pipe` and waits for its answer. It serves one client at
/// a time, so this tries for a moment before giving up on reaching it.
pub fn send_request(pipe: &str, req: &IpcRequest) -> std::io::Result<IpcResponse> {
    let mut tries = 0;
    let mut file = loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(pipe) {
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            opened => break opened?,
        }
    };
    file.write_all(encode_ndjson(req).map_err(std::io::Error::other)?.as_bytes())?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line)?;
    decode_ndjson(&line).map_err(std::io::Error::other)
}

pub fn encode_ndjson<T: Serialize>(msg: &T) -> Result<String, IpcError> {
    let mut line = serde_json::to_string(msg)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_ndjson<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, IpcError> {
    Ok(serde_json::from_str(line.trim())?)
}
