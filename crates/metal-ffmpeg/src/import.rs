//! Copies videos from elsewhere into the library, as MP4.

use crate::discovery::FfmpegPaths;
use crate::export::{run_ffmpeg, ExportError};
use crate::job_object::{JobObject, CREATE_NO_WINDOW};
use crate::probe::{probe_media, ProbeError};
use metal_core::models::{EncoderKind, ExportProgress};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// Kinds of video that can be brought in. More would work, but these are the ones people have.
pub const VIDEO_TYPES: [&str; 11] =
    ["mp4", "mkv", "mov", "webm", "avi", "m4v", "wmv", "flv", "ts", "mpg", "mpeg"];

pub fn is_video(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    path.is_file() && VIDEO_TYPES.iter().any(|t| t.eq_ignore_ascii_case(ending))
}

/// How the picture and each sound track of a video are stored.
fn codecs(paths: &FfmpegPaths, video: &Path) -> Result<(String, Vec<String>), ProbeError> {
    let ffprobe = paths.ffprobe.as_deref().ok_or_else(|| ProbeError::Failed("ffprobe.exe not found".into()))?;
    let list = |streams: &str| -> Result<Vec<String>, ProbeError> {
        let out = Command::new(ffprobe)
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-v", "error", "-select_streams", streams])
            .args(["-show_entries", "stream=codec_name", "-of", "default=nw=1:nk=1"])
            .arg(video)
            .stdin(Stdio::null())
            .output()?;
        Ok(String::from_utf8_lossy(&out.stdout).split_whitespace().map(str::to_owned).collect())
    };
    // `V` leaves out cover pictures.
    let picture = list("V:0")?.into_iter().next();
    let picture = picture.ok_or_else(|| ProbeError::Failed("there's no video in it".into()))?;
    Ok((picture, list("a")?))
}

/// Makes an MP4 of `source` at `dest`. The picture and sound stay as they are if they can be in
/// one. `encoder` is only asked for when the picture has to be converted.
pub fn import_video(
    paths: &FfmpegPaths,
    job: &JobObject,
    source: &Path,
    dest: &Path,
    encoder: impl FnOnce() -> EncoderKind,
    on_progress: &mut dyn FnMut(ExportProgress) -> bool,
) -> Result<(), ExportError> {
    let probe = probe_media(paths, source)?;
    let (picture, sounds) = codecs(paths, source)?;
    if let Some(folder) = dest.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut args: Vec<String> = vec!["-i".into(), source.to_string_lossy().into_owned()];
    args.extend(["-map", "0:V:0", "-map", "0:a?", "-movflags", "+faststart"].map(String::from));
    if ["h264", "hevc", "av1", "vp9", "mpeg4"].contains(&&*picture) {
        args.extend(["-c:v", "copy"].map(String::from));
    } else {
        let kbps = (probe.size_bytes as f64 * 0.008 / probe.duration_secs.max(0.1)) as u32;
        // Older ways of storing video need more room for the same picture, so this keeps it.
        let kbps = kbps.clamp(8_000, 50_000);
        args.extend(["-c:v", encoder().ffmpeg_encoder(), "-pix_fmt", "yuv420p"].map(String::from));
        // Encoders need even sizes.
        args.extend(["-vf".into(), "scale=trunc(iw/2)*2:trunc(ih/2)*2".into()]);
        args.extend(["-b:v".into(), format!("{kbps}k"), "-maxrate".into(), format!("{}k", kbps * 2)]);
        args.extend(["-bufsize".into(), format!("{}k", kbps * 2)]);
    }
    let fits = sounds.iter().all(|s| ["aac", "mp3"].contains(&&**s));
    args.extend(if fits { ["-c:a", "copy"] } else { ["-c:a", "aac"] }.map(String::from));
    if !fits {
        args.extend(["-b:a", "192k"].map(String::from));
    }
    run_ffmpeg(paths, job, &args, dest, probe.duration_secs.max(0.1), on_progress)
}
