use crate::discovery::FfmpegPaths;
use crate::job_object::{JobError, JobObject};
use metal_core::bitrate::compute_target_bitrate_kbps;
use metal_core::models::{AudioMix, ExportProgress, ExportRequest, ExportTarget};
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
}

fn is_default_unmuted_mix(mix: &AudioMix) -> bool {
    !mix.game_muted
        && !mix.mic_muted
        && (mix.game_gain - 1.0).abs() < 0.01
        && (mix.mic_gain - 1.0).abs() < 0.01
}

/// Runs a clip export (trim + optional target-size compression + dual-track audio mixdown).
pub fn run_export<F>(
    paths: &FfmpegPaths,
    job: &JobObject,
    req: &ExportRequest,
    mut on_progress: F,
) -> Result<(), ExportError>
where
    F: FnMut(ExportProgress),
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

    let lossless =
        req.target == ExportTarget::Original && !req.has_mic_track && is_default_unmuted_mix(&req.audio_mix);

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
            let video_kbps = compute_target_bitrate_kbps(duration, target_mb, audio_kbps)
                .unwrap_or(1500);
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
        let g_vol = if req.audio_mix.game_muted {
            0.0
        } else {
            req.audio_mix.game_gain.clamp(0.0, 2.0)
        };
        let m_vol = if req.audio_mix.mic_muted {
            0.0
        } else {
            req.audio_mix.mic_gain.clamp(0.0, 2.0)
        };

        if req.has_mic_track {
            let filter = format!(
                "[0:a:0]volume={g_vol:.3}[g];[0:a:1]volume={m_vol:.3}[m];[g][m]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0[aout]"
            );
            args.extend([
                "-filter_complex".into(),
                filter,
                "-map".into(),
                "0:v:0".into(),
                "-map".into(),
                "[aout]".into(),
            ]);
        } else {
            args.extend([
                "-af".into(),
                format!("volume={g_vol:.3}"),
                "-map".into(),
                "0:v:0".into(),
                "-map".into(),
                "0:a:0?".into(),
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
                    on_progress(ExportProgress {
                        fraction: frac,
                        out_time_secs: secs,
                        done: false,
                    });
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
