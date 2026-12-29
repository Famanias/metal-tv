use crate::discovery::FfmpegPaths;
use crate::job_object::CREATE_NO_WINDOW;
use metal_core::models::{AudioTrack, EncoderKind};
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ffprobe failed: {0}")]
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaProbe {
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub audio_streams: usize,
    pub tracks: Vec<AudioTrack>,
    pub size_bytes: u64,
}

fn test_encoder(ffmpeg: &Path, encoder: EncoderKind) -> bool {
    let status = Command::new(ffmpeg)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=256x256:d=0.05:r=30",
            "-frames:v",
            "1",
            "-c:v",
            encoder.ffmpeg_encoder(),
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(status, Ok(s) if s.success())
}

/// The H.264 encoders that work here, best first: graphics card, then x264, then Windows' own.
/// Each is only tried once it's asked for, as starting one can take a second.
pub fn probe_encoders(paths: &FfmpegPaths) -> impl Iterator<Item = EncoderKind> + '_ {
    [
        EncoderKind::Nvenc,
        EncoderKind::Amf,
        EncoderKind::Qsv,
        EncoderKind::CpuX264,
        EncoderKind::MediaFoundation,
    ]
    .into_iter()
    .filter(|kind| test_encoder(&paths.ffmpeg, *kind))
}

pub fn pick_best_encoder(paths: &FfmpegPaths, override_kind: Option<EncoderKind>) -> EncoderKind {
    if let Some(kind) = override_kind {
        if test_encoder(&paths.ffmpeg, kind) {
            return kind;
        }
    }
    probe_encoders(paths).next().unwrap_or(EncoderKind::MediaFoundation)
}

#[derive(Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    r_frame_rate: Option<String>,
    #[serde(default)]
    side_data_list: Vec<FfprobeSideData>,
    #[serde(default)]
    disposition: FfprobeDisposition,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}

#[derive(Default, Deserialize)]
struct FfprobeDisposition {
    #[serde(default)]
    attached_pic: u8,
}

#[derive(Deserialize)]
struct FfprobeSideData {
    rotation: Option<f64>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    size: Option<String>,
}

fn parse_fps(raw: Option<&str>) -> u32 {
    let Some(s) = raw else { return 60 };
    if let Some((num, den)) = s.split_once('/') {
        let n: f64 = num.parse().unwrap_or(60.0);
        let d: f64 = den.parse().unwrap_or(1.0);
        if d > 0.0 {
            return (n / d).round().clamp(1.0, 240.0) as u32;
        }
    }
    s.parse::<f64>().unwrap_or(60.0).round().clamp(1.0, 240.0) as u32
}

pub fn probe_media(paths: &FfmpegPaths, media_path: &Path) -> Result<MediaProbe, ProbeError> {
    let ffprobe = paths
        .ffprobe
        .as_deref()
        .ok_or_else(|| ProbeError::Failed("ffprobe.exe not found".into()))?;
    let output = Command::new(ffprobe)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(media_path)
        .stdin(Stdio::null())
        .output()?;

    if !output.status.success() {
        return Err(ProbeError::Failed(
            String::from_utf8_lossy(&output.stderr).to_string(),
        ));
    }

    let parsed: FfprobeOutput = serde_json::from_slice(&output.stdout)?;
    let mut width = 1920;
    let mut height = 1080;
    let mut fps = 60;
    let mut track_names = Vec::new();

    for stream in &parsed.streams {
        match stream.codec_type.as_deref() {
            // A cover picture is listed as a video too.
            Some("video") if stream.disposition.attached_pic == 0 => {
                if let Some(w) = stream.width {
                    width = w;
                }
                if let Some(h) = stream.height {
                    height = h;
                }
                // Phone videos are stored sideways with a note to turn them.
                let turned = stream.side_data_list.iter().find_map(|d| d.rotation);
                if turned.is_some_and(|r| (r / 90.0).round() as i64 % 2 != 0) {
                    std::mem::swap(&mut width, &mut height);
                }
                fps = parse_fps(stream.r_frame_rate.as_deref());
            }
            Some("audio") => {
                track_names.push(stream.tags.get("handler_name").cloned().unwrap_or_default());
            }
            _ => {}
        }
    }

    let duration_secs = parsed
        .format
        .as_ref()
        .and_then(|f| f.duration.as_deref())
        .and_then(|d| d.parse::<f64>().ok())
        .unwrap_or(0.0);
    let size_bytes = parsed
        .format
        .as_ref()
        .and_then(|f| f.size.as_deref())
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| std::fs::metadata(media_path).ok().map(|m| m.len()))
        .unwrap_or(0);

    Ok(MediaProbe {
        duration_secs,
        width,
        height,
        fps,
        audio_streams: track_names.len(),
        tracks: AudioTrack::from_names(&track_names),
        size_bytes,
    })
}
