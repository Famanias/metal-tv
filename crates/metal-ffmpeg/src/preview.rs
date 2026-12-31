use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use crate::render::{seek_args, Clock, Picture, Size};
use std::fs::File;
use std::io::Read;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Pipes::CreatePipe;

/// A pipe with room for `bytes`: its end to read from, and the one for a program to write to.
fn wide_pipe(bytes: u32) -> Result<(File, OwnedHandle), JobError> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    unsafe {
        CreatePipe(&mut read, &mut write, None, bytes)?;
        Ok((File::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0)))
    }
}

/// Spawns an FFmpeg process that writes raw RGBA frames of `picture` to `stdout`, starting from
/// the frame at `start_secs`. At another speed than 1 the frames are spread or squeezed in time.
/// The frames come from the file that's returned: full HD at 60 a second is 500 MB, about four times
/// what fits through the usual small pipe in that time.
pub fn spawn_video_preview(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    speed: f64,
    picture: &Picture,
) -> Result<(Child, File), JobError> {
    spawn_video(paths, job, media_path, start_secs, speed, picture, &[])
}

/// The same at normal speed, with one thread instead of one per processor: slower, but it takes
/// far less memory. Enough for a small picture.
pub fn spawn_small_preview(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    picture: &Picture,
) -> Result<(Child, File), JobError> {
    let one = ["-filter_complex_threads", "1", "-threads", "1"];
    spawn_video(paths, job, media_path, start_secs, 1.0, picture, &one)
}

fn spawn_video(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    start_secs: f64,
    speed: f64,
    picture: &Picture,
    options: &[&str],
) -> Result<(Child, File), JobError> {
    let (frames, pipe) = wide_pipe(4 << 20)?;
    let mut filter = "sws_flags=fast_bilinear;".to_owned();
    let clock = Some(Clock { start: start_secs, speed });
    if speed == 1.0 {
        filter += &picture.filters("0:v:0", "v", clock);
    } else {
        // `fps` picks the nearest frame, up to half a step ahead. Going faster makes that step
        // longer, which would show a frame from after a cut. The delay takes the extra off again.
        let late = (0.5 - 0.5 / speed).max(0.0) / f64::from(picture.fps);
        filter += &format!("[0:v:0]settb=AVTB,setpts=(T/{speed}+{late:.6})/TB[timed];");
        filter += &picture.filters("timed", "v", clock);
    }
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error"])
        .args(options)
        .args(seek_args(media_path, start_secs, None))
        .args(["-filter_complex", &filter, "-map", "[v]"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(pipe))
        .stderr(Stdio::null());
    Ok((job.spawn_hidden(&mut cmd)?, frames))
}

/// Decodes the one frame at `timestamp_secs`, for scrubbing and frame-stepping while paused.
pub fn decode_single_frame_rgba(
    paths: &FfmpegPaths,
    job: &JobObject,
    media_path: &Path,
    timestamp_secs: f64,
    picture: &Picture,
) -> Option<Vec<u8>> {
    let (child, frames) =
        spawn_video_preview(paths, job, media_path, timestamp_secs, 1.0, picture).ok()?;
    read_one_frame(child, frames, picture.out)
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
    let mut child = job.spawn_hidden(&mut cmd).ok()?;
    let frame = child.stdout.take()?;
    read_one_frame(child, frame, size)
}

fn read_one_frame(mut child: Child, mut frames: impl Read, (w, h): Size) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let ok = frames.read_exact(&mut buf).is_ok();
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
