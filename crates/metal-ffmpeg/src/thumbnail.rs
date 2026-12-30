use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use crate::probe::probe_media;
use crate::render::{seek_args, Picture};
use metal_core::edit::{EditList, FrameShape};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ThumbnailError {
    #[error("Job/spawn error: {0}")]
    Job(#[from] JobError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the clip's saved edit can't be read")]
    Edit(#[source] std::io::Error),
    #[error("the video can't be read")]
    Probe,
    #[error("FFmpeg thumbnail failed with exit code {0:?}")]
    Failed(Option<i32>),
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Deletes a thumbnail that doesn't follow the clip's edit file: it may show something hidden
/// since, or another moment than the chosen one. True if it's gone.
///
/// A thumbnail carries the date of the edit file it was made with, so this also finds the ones
/// earlier versions made, which never covered anything.
pub fn drop_stale_thumbnail(video_path: &Path, jpg: &Path) -> bool {
    let matters = EditList::load(video_path)
        .map_or(true, |edit| !edit.blur.is_empty() || edit.thumbnail_at.is_some());
    matters
        && jpg.exists()
        && modified(jpg) != modified(&EditList::path_for(video_path))
        && std::fs::remove_file(jpg).is_ok()
}

/// Makes a 640x360 JPEG of the moment chosen in the clip's edit file, or of `seek_secs`, with the
/// hidden parts covered. If that fails, no thumbnail that may show them is left either.
pub fn generate_thumbnail(
    paths: &FfmpegPaths,
    job: &JobObject,
    video_path: &Path,
    out_jpg: &Path,
    seek_secs: f64,
) -> Result<(), ThumbnailError> {
    let made = make(paths, job, video_path, out_jpg, seek_secs);
    if made.is_err() {
        drop_stale_thumbnail(video_path, out_jpg);
    }
    made
}

fn make(
    paths: &FfmpegPaths,
    job: &JobObject,
    video_path: &Path,
    out_jpg: &Path,
    seek_secs: f64,
) -> Result<(), ThumbnailError> {
    static WRITING: Mutex<()> = Mutex::new(());
    let edit_path = EditList::path_for(video_path);
    loop {
        let edited = modified(&edit_path);
        let edit = EditList::load(video_path).map_err(ThumbnailError::Edit)?;
        let jpeg = render(paths, job, video_path, &edit, seek_secs, (640, 360))?;

        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        if modified(&edit_path) != edited {
            // Something may have been hidden in the meantime.
            continue;
        }
        let tmp = out_jpg.with_extension("jpg.tmp");
        let written = write_dated(&tmp, &jpeg, edited).and_then(|()| std::fs::rename(&tmp, out_jpg));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return Ok(written?);
    }
}

/// The same moment as the thumbnail in another size, as a JPEG that isn't kept on disk. The hidden
/// parts are covered, also if some were hidden while it was made.
pub fn large_picture(
    paths: &FfmpegPaths,
    job: &JobObject,
    video_path: &Path,
    seek_secs: f64,
    size: (u32, u32),
) -> Result<Vec<u8>, ThumbnailError> {
    let edit_path = EditList::path_for(video_path);
    loop {
        let edited = modified(&edit_path);
        let edit = EditList::load(video_path).map_err(ThumbnailError::Edit)?;
        let jpeg = render(paths, job, video_path, &edit, seek_secs, size)?;
        if modified(&edit_path) == edited {
            return Ok(jpeg);
        }
    }
}

fn write_dated(path: &Path, bytes: &[u8], date: Option<SystemTime>) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    date.map_or(Ok(()), |date| file.set_modified(date))
}

fn render(
    paths: &FfmpegPaths,
    job: &JobObject,
    video_path: &Path,
    edit: &EditList,
    seek_secs: f64,
    (w, h): (u32, u32),
) -> Result<Vec<u8>, ThumbnailError> {
    let (mut covered, mut input) = (String::new(), "0:v:0");
    if !edit.blur.is_empty() {
        let probe = probe_media(paths, video_path).map_err(|_| ThumbnailError::Probe)?;
        let picture = Picture {
            src: (probe.width, probe.height),
            boxes: &edit.blur,
            frame: FrameShape::Original,
            out: (probe.width.max(16) & !1, probe.height.max(16) & !1),
            fps: probe.fps,
        };
        covered = picture.filters(input, "covered", None) + ";";
        input = "covered";
    }
    let filter = format!(
        "{covered}[{input}]scale={w}:{h}:force_original_aspect_ratio=decrease,\
         pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=#0A0A0B,format=yuvj420p[v]"
    );
    let at = edit.thumbnail_at.unwrap_or(seek_secs);
    // The sound can run on after the last picture, so there may be nothing at the very end.
    for at in [at, at - 0.5, seek_secs] {
        let mut cmd = Command::new(&paths.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error"])
            .args(seek_args(video_path, at, None))
            .args(["-filter_complex", &filter, "-map", "[v]", "-frames:v", "1"])
            .args(["-c:v", "mjpeg", "-q:v", "3", "-f", "image2pipe", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let out = job.spawn_hidden(&mut cmd)?.wait_with_output()?;
        if !out.status.success() {
            return Err(ThumbnailError::Failed(out.status.code()));
        }
        if !out.stdout.is_empty() {
            return Ok(out.stdout);
        }
    }
    Err(ThumbnailError::Failed(None))
}
