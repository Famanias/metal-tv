use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionPreset {
    P720,
    P1080,
    P1440,
    Native,
}

impl ResolutionPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
            Self::Native => "Native",
        }
    }

    pub fn target_height(self) -> Option<u32> {
        match self {
            Self::P720 => Some(720),
            Self::P1080 => Some(1080),
            Self::P1440 => Some(1440),
            Self::Native => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderKind {
    Nvenc,
    Amf,
    Qsv,
    CpuX264,
}

impl EncoderKind {
    pub fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Amf => "h264_amf",
            Self::Qsv => "h264_qsv",
            Self::CpuX264 => "libx264",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Nvenc => "NVENC (H.264)",
            Self::Amf => "AMF (H.264)",
            Self::Qsv => "QuickSync (H.264)",
            Self::CpuX264 => "CPU x264",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioMix {
    pub game_gain: f32,
    pub mic_gain: f32,
    pub game_muted: bool,
    pub mic_muted: bool,
}

impl Default for AudioMix {
    fn default() -> Self {
        Self {
            game_gain: 1.0,
            mic_gain: 1.0,
            game_muted: false,
            mic_muted: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipMetadata {
    pub id: String,
    pub title: String,
    pub game: String,
    pub created_at: DateTime<Utc>,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub size_bytes: u64,
    pub file_path: PathBuf,
    pub thumbnail_path: Option<PathBuf>,
    pub has_mic_track: bool,
    pub is_full_recording: bool,
    pub audio_mix: AudioMix,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameEntry {
    pub exe: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    Idle,
    Buffering,
    Recording,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureStatus {
    pub state: CaptureState,
    pub active_game: Option<String>,
    pub active_exe: Option<String>,
    pub encoder: EncoderKind,
    pub buffer_seconds: u32,
    pub fps: u32,
    pub resolution: ResolutionPreset,
    pub recording_elapsed_secs: u64,
    pub last_error: Option<String>,
}

impl Default for CaptureStatus {
    fn default() -> Self {
        Self {
            state: CaptureState::Idle,
            active_game: None,
            active_exe: None,
            encoder: EncoderKind::CpuX264,
            buffer_seconds: 60,
            fps: 60,
            resolution: ResolutionPreset::P1080,
            recording_elapsed_secs: 0,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportTarget {
    Original,
    Discord10Mb,
    Discord25Mb,
    Discord50Mb,
    CustomMb(u32),
}

impl ExportTarget {
    pub fn target_mb(self) -> Option<f64> {
        match self {
            Self::Original => None,
            Self::Discord10Mb => Some(10.0),
            Self::Discord25Mb => Some(25.0),
            Self::Discord50Mb => Some(50.0),
            Self::CustomMb(mb) => Some(f64::from(mb.max(1))),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Original => "Original Quality".to_string(),
            Self::Discord10Mb => "Discord (10 MB)".to_string(),
            Self::Discord25Mb => "Discord (25 MB)".to_string(),
            Self::Discord50Mb => "Discord (50 MB)".to_string(),
            Self::CustomMb(mb) => format!("Custom ({mb} MB)"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportRequest {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub trim_start_secs: f64,
    pub trim_end_secs: f64,
    pub target: ExportTarget,
    pub audio_mix: AudioMix,
    pub has_mic_track: bool,
    pub encoder: EncoderKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportProgress {
    pub fraction: f32,
    pub out_time_secs: f64,
    pub done: bool,
}
