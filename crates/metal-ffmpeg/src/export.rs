use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use crate::probe::ProbeError;
use crate::render::{Sources, MAX_SEGMENTS};
use metal_core::edit::{total_duration, FrameShape};
use metal_core::models::{EncoderKind, ExportProgress, ExportRequest, TrackKind};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("Job/spawn error: {0}")]
    Job(#[from] JobError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Couldn't read a source video: {0}")]
    Probe(#[from] ProbeError),
    #[error("can't write over a video that's being read")]
    OutputIsSource,
    #[error("Invalid trim range: start={0}, end={1}")]
    InvalidTrim(f64, f64),
    #[error("an edit can have at most {MAX_SEGMENTS} parts")]
    TooManyParts,
    #[error("{0} MB is too small for this length. Trim it or pick a bigger size.")]
    TooLong(f64),
    #[error("FFmpeg export failed with exit code {0:?}")]
    Failed(Option<i32>),
    #[error("Export cancelled")]
    Cancelled,
}

/// Audio and video bitrates for a size limit. Low ones also get a smaller, 30 fps picture:
/// encoders can't go below a certain rate at full size, and the limit would be missed.
struct Budget {
    video_kbps: u32,
    audio_kbps: u32,
    max_short: u32,
    max_fps: u32,
}

impl Budget {
    fn for_size(limit_bytes: f64, secs: f64) -> Option<Self> {
        // 2% is left for the container.
        let total = limit_bytes * 0.98 * 8.0 / 1000.0 / secs;
        let audio_kbps = match total {
            t if t < 100.0 => return None,
            t if t < 300.0 => 32,
            t if t < 800.0 => 64,
            _ => 128,
        };
        let video_kbps = (total as u32 - audio_kbps).min(50_000);
        let (max_short, max_fps) = match video_kbps {
            0..=249 => (480, 30),
            250..=699 => (720, 30),
            _ => (u32::MAX, u32::MAX),
        };
        Some(Self {
            video_kbps,
            audio_kbps,
            max_short,
            max_fps,
        })
    }
}

/// Exports the parts of `req` as one video, with every track mixed into one. A single part at
/// original quality keeps its picture untouched; anything else is encoded again.
/// `encoder` is only asked for in that case, as finding one that works takes a while.
/// `on_progress` returns `false` to cancel, which removes the unfinished file.
pub fn run_export<F>(
    paths: &FfmpegPaths,
    job: &JobObject,
    req: &ExportRequest,
    encoder: impl FnOnce() -> EncoderKind,
    mut on_progress: F,
) -> Result<(), ExportError>
where
    F: FnMut(ExportProgress) -> bool,
{
    let duration = total_duration(&req.segments);
    if req.segments.is_empty() || duration <= 0.05 {
        return Err(ExportError::InvalidTrim(0.0, duration));
    }
    let sources = Sources::load(paths, &req.segments, &req.blur, &req.output_path)?;
    if let Some(parent) = req.output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let finished = ExportProgress {
        fraction: 1.0,
        out_time_secs: duration,
        done: true,
    };

    let Some(target_mb) = req.target.target_mb() else {
        let untouched = req.frame == FrameShape::Original && !sources.is_blurred();
        let args = match &req.segments[..] {
            [_] if untouched => copy_args(req, &sources, duration),
            _ => {
                let budget = Budget {
                    video_kbps: sources.max_kbps().clamp(4_000, 50_000),
                    audio_kbps: 192,
                    max_short: u32::MAX,
                    max_fps: u32::MAX,
                };
                encode_args(req, &sources, &budget, encoder())
            }
        };
        run_ffmpeg(paths, job, &args, &req.output_path, duration, &mut on_progress)?;
        on_progress(finished);
        return Ok(());
    };

    let result = export_to_size(paths, job, req, &sources, encoder(), target_mb, &mut on_progress);
    match result {
        Ok(()) => {
            on_progress(finished);
        }
        // A try that came out too large is still there.
        Err(_) => drop(std::fs::remove_file(&req.output_path)),
    }
    result
}

/// Encodes until the file is small enough.
fn export_to_size(
    paths: &FfmpegPaths,
    job: &JobObject,
    req: &ExportRequest,
    sources: &Sources,
    encoder: EncoderKind,
    target_mb: f64,
    on_progress: &mut impl FnMut(ExportProgress) -> bool,
) -> Result<(), ExportError> {
    let duration = total_duration(&req.segments);
    let limit = target_mb * 1024.0 * 1024.0;
    let mut aim = limit;
    // Encoders can overshoot. Measure, and go again with less if that happened.
    for _ in 0..3 {
        let mut budget = Budget::for_size(aim, duration).ok_or(ExportError::TooLong(target_mb))?;
        // Windows' encoder overshoots a low bitrate, by up to five times at 1080p60. At 720p it
        // stays within a few percent.
        if encoder == EncoderKind::MediaFoundation {
            budget.video_kbps = budget.video_kbps * 9 / 10;
            budget.max_short = budget.max_short.min(720);
        }
        let args = encode_args(req, sources, &budget, encoder);
        run_ffmpeg(paths, job, &args, &req.output_path, duration, on_progress)?;
        let size = std::fs::metadata(&req.output_path)?.len() as f64;
        if size <= limit {
            return Ok(());
        }
        aim *= limit / size * 0.95;
    }
    Err(ExportError::TooLong(target_mb))
}

/// One part with its picture copied as it is.
fn copy_args(req: &ExportRequest, sources: &Sources, duration: f64) -> Vec<String> {
    let segment = &req.segments[0];
    let mut args: Vec<String> = vec![
        "-ss".into(),
        format!("{:.3}", segment.start.max(0.0)),
        "-i".into(),
        segment.source.to_string_lossy().into_owned(),
        "-t".into(),
        format!("{duration:.3}"),
    ];
    let tracks = sources.matched(&segment.source, &req.tracks);
    if tracks.len() <= 1 && tracks.iter().all(|(_, volume)| (volume - 1.0).abs() < 0.01) {
        // The track is named, and none is copied without one: by itself FFmpeg picks the full mix,
        // with everything in it.
        args.extend(["-map".into(), "0:v:0".into()]);
        if let Some((stream, _)) = tracks.first() {
            args.extend(["-map".into(), format!("0:a:{stream}")]);
            args.extend(["-metadata:s:a:0".into(), mix_name()]);
        }
        args.extend(["-c".into(), "copy".into(), "-movflags".into(), "+faststart".into()]);
        return args;
    }
    args.extend(["-c:v".into(), "copy".into(), "-map".into(), "0:v:0".into()]);
    let mut filter = String::new();
    let mut mixed = String::new();
    for (i, (stream, volume)) in tracks.iter().enumerate() {
        filter += &format!("[0:a:{stream}]volume={volume:.3}[t{i}];");
        mixed += &format!("[t{i}]");
    }
    let count = tracks.len();
    filter += &format!(
        "{mixed}amix=inputs={count}:duration=longest:dropout_transition=0:normalize=0[a]"
    );
    args.extend(["-filter_complex".into(), filter]);
    args.extend(audio_args(128));
    args.extend(["-movflags".into(), "+faststart".into()]);
    args
}

fn encode_args(
    req: &ExportRequest,
    sources: &Sources,
    budget: &Budget,
    encoder: EncoderKind,
) -> Vec<String> {
    let fps = sources.max_fps().min(budget.max_fps);
    let out = sources.canvas(&req.segments, req.frame, budget.max_short);
    let (mut args, graph) = sources.graph(&req.segments, &req.tracks, req.frame, out, fps);
    let kbps = budget.video_kbps;
    args.extend(["-filter_complex".into(), graph, "-map".into(), "[v]".into()]);
    args.extend([
        "-c:v".into(),
        encoder.ffmpeg_encoder().into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-b:v".into(),
        format!("{kbps}k"),
        "-maxrate".into(),
        format!("{kbps}k"),
        "-bufsize".into(),
        format!("{}k", kbps * 2),
        "-movflags".into(),
        "+faststart".into(),
    ]);
    if !req.tracks.is_empty() {
        args.extend(audio_args(budget.audio_kbps));
    }
    args
}

/// Exports have one track, listed as a mix, whatever it was made from.
fn mix_name() -> String {
    format!("handler_name={}", TrackKind::Mix.label())
}

fn audio_args(kbps: u32) -> [String; 8] {
    [
        "-map".into(),
        "[a]".into(),
        "-metadata:s:a:0".into(),
        mix_name(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        format!("{kbps}k"),
    ]
}

/// Longest command Windows accepts is 32,767 characters; longer filters go through a file.
const MAX_INLINE_FILTER: usize = 8_000;

/// Ending of a file that's still being made. It gets its own name once it's complete, so a crash
/// can't leave something that looks like a finished video.
pub const UNFINISHED: &str = "part";

/// Runs FFmpeg to make `output`, reporting progress over `duration`. Whatever goes wrong, no
/// half-written file is left behind.
pub(crate) fn run_ffmpeg(
    paths: &FfmpegPaths,
    job: &JobObject,
    args: &[String],
    output: &Path,
    duration: f64,
    on_progress: &mut dyn FnMut(ExportProgress) -> bool,
) -> Result<(), ExportError> {
    let unfinished = output.with_extension(UNFINISHED);
    let filter_file = output.with_extension("filter.tmp");
    // The name no longer says which kind of file it is.
    let format = output.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
    let mut args = args.to_vec();
    if let Some(i) = args.iter().position(|a| a == "-filter_complex") {
        if args[i + 1].len() > MAX_INLINE_FILTER {
            std::fs::write(&filter_file, &args[i + 1])?;
            args[i] = "-/filter_complex".into();
            args[i + 1] = filter_file.to_string_lossy().into_owned();
        }
    }
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(&args)
        .args(["-progress", "pipe:1", "-f", format])
        .arg(&unfinished)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let result = watch(job, &mut cmd, duration, on_progress)
        .and_then(|()| Ok(std::fs::rename(&unfinished, output)?));
    let _ = std::fs::remove_file(filter_file);
    if result.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    result
}

fn watch(
    job: &JobObject,
    cmd: &mut Command,
    duration: f64,
    on_progress: &mut dyn FnMut(ExportProgress) -> bool,
) -> Result<(), ExportError> {
    let mut child = job.spawn_hidden(cmd)?;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(val) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = val.trim().parse::<f64>() {
                    let secs = (us / 1_000_000.0).max(0.0);
                    let frac = (secs / duration).clamp(0.0, 1.0) as f32;
                    let keep_going = on_progress(ExportProgress {
                        fraction: frac,
                        out_time_secs: secs,
                        done: false,
                    });
                    if !keep_going {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(ExportError::Cancelled);
                    }
                }
            }
        }
    }

    let status = child.wait()?;
    if !status.success() {
        return Err(ExportError::Failed(status.code()));
    }
    Ok(())
}
