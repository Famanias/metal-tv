use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use metal_core::bitrate::compute_target_bitrate_kbps;
use metal_core::models::{EncoderKind, ExportProgress, ExportRequest, ExportTarget, TrackKind};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("Job/spawn error: {0}")]
    Job(#[from] JobError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid trim range: start={0}, end={1}")]
    InvalidTrim(f64, f64),
    #[error("FFmpeg export failed with exit code {0:?}")]
    Failed(Option<i32>),
    #[error("Export cancelled")]
    Cancelled,
}

/// Runs a clip export (trim + optional target-size compression + all tracks mixed into one).
/// `on_progress` returns `false` to cancel, which removes the unfinished file.
pub fn run_export<F>(
    paths: &FfmpegPaths,
    job: &JobObject,
    req: &ExportRequest,
    mut on_progress: F,
) -> Result<(), ExportError>
where
    F: FnMut(ExportProgress) -> bool,
{
    let duration = req.trim_end_secs - req.trim_start_secs;
    if duration <= 0.05 {
        return Err(ExportError::InvalidTrim(
            req.trim_start_secs,
            req.trim_end_secs,
        ));
    }

    if let Some(parent) = req.output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-ss".into(),
        format!("{:.3}", req.trim_start_secs.max(0.0)),
        "-i".into(),
        req.input_path.to_string_lossy().into_owned(),
        "-t".into(),
        format!("{duration:.3}"),
    ];

    let untouched = req.tracks.iter().all(|t| (t.volume() - 1.0).abs() < 0.01);
    let lossless = req.target == ExportTarget::Original && req.tracks.len() <= 1 && untouched;

    if lossless {
        args.extend([
            "-c".into(),
            "copy".into(),
            "-movflags".into(),
            "+faststart".into(),
        ]);
    } else {
        // Video encoding
        if let Some(target_mb) = req.target.target_mb() {
            let audio_kbps = 128;
            let mut video_kbps = compute_target_bitrate_kbps(duration, target_mb, audio_kbps)
                .unwrap_or(1500);
            // Windows' encoder overshoots a low bitrate, by up to five times at 1080p60, and the
            // file would miss its size limit. At 720p it stays within a few percent.
            if req.encoder == EncoderKind::MediaFoundation {
                video_kbps = video_kbps * 9 / 10;
                args.extend(["-vf".into(), "scale=-2:'min(720,ih)'".into()]);
            }
            args.extend([
                "-c:v".into(),
                req.encoder.ffmpeg_encoder().into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-b:v".into(),
                format!("{video_kbps}k"),
                "-maxrate".into(),
                format!("{video_kbps}k"),
                "-bufsize".into(),
                format!("{}k", video_kbps * 2),
            ]);
        } else {
            args.extend(["-c:v".into(), "copy".into()]);
        }

        // Audio mixdown
        args.extend(["-map".into(), "0:v:0".into()]);
        if !req.tracks.is_empty() {
            let mut filter = String::new();
            let mut mixed = String::new();
            for (i, t) in req.tracks.iter().enumerate() {
                filter += &format!("[0:a:{}]volume={:.3}[t{i}];", t.stream, t.volume());
                mixed += &format!("[t{i}]");
            }
            let count = req.tracks.len();
            filter += &format!(
                "{mixed}amix=inputs={count}:duration=longest:dropout_transition=0:normalize=0[aout]"
            );
            args.extend([
                "-filter_complex".into(),
                filter,
                "-map".into(),
                "[aout]".into(),
                "-metadata:s:a:0".into(),
                format!("handler_name={}", TrackKind::Mix.label()),
            ]);
        }

        args.extend([
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
            "-movflags".into(),
            "+faststart".into(),
        ]);
    }

    args.extend([
        "-progress".into(),
        "pipe:1".into(),
        req.output_path.to_string_lossy().into_owned(),
    ]);

    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = job.spawn_hidden(&mut cmd)?;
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
                        let _ = std::fs::remove_file(&req.output_path);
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

    on_progress(ExportProgress {
        fraction: 1.0,
        out_time_secs: duration,
        done: true,
    });
    Ok(())
}
