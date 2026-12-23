use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use crate::render::{seek_args, Picture, Size};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Spawns an FFmpeg process that writes raw RGBA frames of `picture` to `stdout`, starting from
/// the frame at `start_secs`. At another speed than 1 the frames are spread or squeezed in time.
pub fn spawn_video_preview(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    speed: f64,
    picture: &Picture,
) -> Result<Child, JobError> {
    let mut filter = "sws_flags=fast_bilinear;".to_owned();
    if speed == 1.0 {
        filter += &picture.filters("0:v:0", "v");
    } else {
        // `fps` picks the nearest frame, up to half a step ahead. Going faster makes that step
        // longer, which would show a frame from after a cut. The delay takes the extra off again.
        let late = (0.5 - 0.5 / speed).max(0.0) / f64::from(picture.fps);
        filter += &format!("[0:v:0]settb=AVTB,setpts=(T/{speed}+{late:.6})/TB[timed];");
        filter += &picture.filters("timed", "v");
    }
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error"])
        .args(seek_args(media_path, start_secs, None))
        .args(["-filter_complex", &filter, "-map", "[v]"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    job.spawn_hidden(&mut cmd)
}

/// Decodes the one frame at `timestamp_secs`, for scrubbing and frame-stepping while paused.
pub fn decode_single_frame_rgba(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    timestamp_secs: f64,
    picture: &Picture,
) -> Option<Vec<u8>> {
    let child = spawn_video_preview(paths, job, media_path, timestamp_secs, 1.0, picture).ok()?;
    read_one_frame(child, picture.out)
}

/// Decodes the key frame just before `secs`, cropped to `size`. Much quicker than an exact frame,
/// and close enough for the timeline.
pub fn decode_thumb_rgba(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    secs: f64,
    size: Size,
) -> Option<Vec<u8>> {
    let (w, h) = size;
    let filter = format!(
        "scale={w}:{h}:force_original_aspect_ratio=increase:flags=fast_bilinear,crop={w}:{h}"
    );
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-skip_frame", "nokey", "-noaccurate_seek"])
        .args(["-ss", &format!("{:.3}", secs.max(0.0)), "-i"])
        .arg(media_path)
        .args(["-frames:v", "1", "-fps_mode", "passthrough", "-vf", &filter])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    read_one_frame(job.spawn_hidden(&mut cmd).ok()?, size)
}

fn read_one_frame(mut child: Child, (w, h): Size) -> Option<Vec<u8>> {
    let mut stdout = child.stdout.take()?;
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let ok = stdout.read_exact(&mut buf).is_ok();
    let _ = child.kill();
    let _ = child.wait();
    ok.then_some(buf)
}

/// Spawns a single FFmpeg process that outputs the given audio streams as interleaved `f32le` PCM
/// at 48 kHz: left and right of the first stream, then of the second, and so on. Another speed
/// than 1 keeps the pitch.
pub fn spawn_audio_preview(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    speed: f64,
    streams: &[u32],
) -> Result<Child, JobError> {
    let count = streams.len();
    let mut filter = String::new();
    let mut merged = String::new();
    for (i, stream) in streams.iter().enumerate() {
        filter += &format!(
            "[0:a:{stream}]aresample=48000:async=1:first_pts=0,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[t{i}];"
        );
        merged += &format!("[t{i}]");
    }
    filter += &match count {
        1 => format!("{merged}anull"),
        _ => format!("{merged}amerge=inputs={count}"),
    };
    // One `atempo` goes no lower than half speed.
    let (steps, tempo) = if speed < 0.5 { (2, speed.sqrt()) } else { (1, speed) };
    if speed != 1.0 {
        filter += &format!(",atempo={tempo}").repeat(steps);
    }
    filter += "[aout]";

    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error"])
        .args(seek_args(media_path, start_secs, None))
        .args(["-filter_complex", &filter, "-map", "[aout]"])
        .args(["-f", "f32le", "-ar", "48000", "-ac", &(count * 2).to_string(), "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    job.spawn_hidden(&mut cmd)
}
