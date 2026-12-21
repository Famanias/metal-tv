use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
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
