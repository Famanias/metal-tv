use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use std::path::Path;
use std::process::{Command, Stdio};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ThumbnailError {
    #[error("Job/spawn error: {0}")]
    Job(#[from] JobError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("FFmpeg thumbnail failed with exit code {0:?}")]
    Failed(Option<i32>),
}

/// Extracts a 640x360 JPEG thumbnail from `video_path` at `seek_secs`.
pub fn generate_thumbnail(
    paths: &FfmpegPaths,
    job: &JobObject,
    video_path: &Path,
    out_jpg: &Path,
    seek_secs: f64,
) -> Result<(), ThumbnailError> {
    if let Some(parent) = out_jpg.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-ss",
        &format!("{:.3}", seek_secs.max(0.0)),
        "-i",
        &video_path.to_string_lossy(),
        "-frames:v",
        "1",
        "-vf",
        "scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2:color=#0E0F12",
        "-q:v",
        "3",
        &out_jpg.to_string_lossy(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

    let mut child = job.spawn_hidden(&mut cmd)?;
    let status = child.wait()?;
    if !status.success() {
        return Err(ThumbnailError::Failed(status.code()));
    }
    Ok(())
}
