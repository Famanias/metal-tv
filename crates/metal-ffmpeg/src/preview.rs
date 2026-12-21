use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Spawns an FFmpeg process that decodes raw RGBA video frames at `width x height`
/// starting from `start_secs`, written continuously to `stdout`.
pub fn spawn_video_preview(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<Child, JobError> {
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-ss",
        &format!("{:.3}", start_secs.max(0.0)),
        "-i",
        &media_path.to_string_lossy(),
        "-vf",
        &format!("scale={width}:{height}:flags=fast_bilinear,fps={fps}"),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    job.spawn_hidden(&mut cmd)
}

/// Decodes a single raw RGBA frame at `timestamp_secs` for instant paused scrubbing / frame-stepping.
pub fn decode_single_frame_rgba(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    timestamp_secs: f64,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-ss",
        &format!("{:.3}", timestamp_secs.max(0.0)),
        "-i",
        &media_path.to_string_lossy(),
        "-frames:v",
        "1",
        "-vf",
        &format!("scale={width}:{height}:flags=fast_bilinear"),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = job.spawn_hidden(&mut cmd).ok()?;
    let mut stdout = child.stdout.take()?;
    let frame_bytes = (width * height * 4) as usize;
    let mut buf = vec![0u8; frame_bytes];
    let ok = stdout.read_exact(&mut buf).is_ok();
    let _ = child.kill();
    let _ = child.wait();
    if ok {
        Some(buf)
    } else {
        None
    }
}

/// Extracts `count` evenly-spaced RGBA thumbnail frames across `duration_secs` in one FFmpeg pass.
pub fn extract_filmstrip_rgba(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    duration_secs: f64,
    count: usize,
    thumb_w: u32,
    thumb_h: u32,
) -> Vec<Vec<u8>> {
    let count = count.clamp(1, 20);
    let dur = duration_secs.max(0.2);
    let sample_fps = (count as f64 / dur).max(0.05);

    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        &media_path.to_string_lossy(),
        "-vf",
        &format!("fps={sample_fps:.4},scale={thumb_w}:{thumb_h}:flags=fast_bilinear"),
        "-frames:v",
        &count.to_string(),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let Ok(mut child) = job.spawn_hidden(&mut cmd) else {
        return Vec::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Vec::new();
    };

    let frame_bytes = (thumb_w * thumb_h * 4) as usize;
    let mut frames = Vec::with_capacity(count);
    for _ in 0..count {
        let mut buf = vec![0u8; frame_bytes];
        if stdout.read_exact(&mut buf).is_err() {
            break;
        }
        frames.push(buf);
    }
    let _ = child.kill();
    let _ = child.wait();
    frames
}

/// Spawns a single FFmpeg process that outputs interleaved 4-channel `f32le` PCM at 48 kHz
/// (`[game_L, game_R, mic_L, mic_R]`). If `has_mic_track` is false, channels 2-3 are silence.
pub fn spawn_audio_preview(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    has_mic_track: bool,
) -> Result<Child, JobError> {
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-ss",
        &format!("{:.3}", start_secs.max(0.0)),
        "-i",
        &media_path.to_string_lossy(),
    ]);

    if has_mic_track {
        cmd.args([
            "-filter_complex",
            "[0:a:0]aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[g];[0:a:1]aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[m];[g][m]amerge=inputs=2[aout]",
            "-map",
            "[aout]",
        ]);
    } else {
        cmd.args([
            "-filter_complex",
            "[0:a:0]aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,pan=4c|c0=c0|c1=c1|c2=0*c0|c3=0*c1[aout]",
            "-map",
            "[aout]",
        ]);
    }

    cmd.args(["-f", "f32le", "-ar", "48000", "-ac", "4", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    job.spawn_hidden(&mut cmd)
}
