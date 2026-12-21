use metal_core::models::{EncoderKind, ResolutionPreset};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct CapturePipelineConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bitrate_kbps: u32,
    pub resolution: ResolutionPreset,
    pub encoder: EncoderKind,
    pub video_pipe: String,
    pub game_audio_pipe: String,
    pub mic_audio_pipe: Option<String>,
    pub sample_rate: u32,
    pub output_mode: CaptureOutputMode,
}

#[derive(Debug, Clone)]
pub enum CaptureOutputMode {
    /// Writes fragmented MP4 (`ftyp+moov`, `moof+mdat`...) to stdout (`pipe:1`).
    FragmentedStdout,
    /// Writes standard MP4 with `+faststart` directly to a file.
    DirectFile(PathBuf),
}

/// Builds FFmpeg CLI arguments for the live capture pipeline.
/// Uses `-probesize 32 -analyzeduration 0 -thread_queue_size 64` per pipe input
/// to prevent startup deadlocks on Windows named pipes.
pub fn build_capture_args(cfg: &CapturePipelineConfig) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "warning".into(),
        "-y".into(),
    ];

    // Input 0: raw BGRA video pipe
    args.extend([
        "-probesize".into(),
        "32".into(),
        "-analyzeduration".into(),
        "0".into(),
        "-thread_queue_size".into(),
        "64".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "bgra".into(),
        "-s".into(),
        format!("{}x{}", cfg.width, cfg.height),
        "-r".into(),
        cfg.fps.to_string(),
        "-i".into(),
        cfg.video_pipe.clone(),
    ]);

    // Input 1: game audio f32le stereo pipe
    args.extend([
        "-probesize".into(),
        "32".into(),
        "-analyzeduration".into(),
        "0".into(),
        "-thread_queue_size".into(),
        "64".into(),
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        cfg.sample_rate.to_string(),
        "-ac".into(),
        "2".into(),
        "-i".into(),
        cfg.game_audio_pipe.clone(),
    ]);

    // Optional Input 2: mic audio f32le stereo pipe
    if let Some(mic_pipe) = &cfg.mic_audio_pipe {
        args.extend([
            "-probesize".into(),
            "32".into(),
            "-analyzeduration".into(),
            "0".into(),
            "-thread_queue_size".into(),
            "64".into(),
            "-f".into(),
            "f32le".into(),
            "-ar".into(),
            cfg.sample_rate.to_string(),
            "-ac".into(),
            "2".into(),
            "-i".into(),
            mic_pipe.clone(),
        ]);
    }

    // Stream mapping
    args.extend(["-map".into(), "0:v:0".into(), "-map".into(), "1:a:0".into()]);
    if cfg.mic_audio_pipe.is_some() {
        args.extend(["-map".into(), "2:a:0".into()]);
    }

    // Optional scaling filter
    if let Some(target_h) = cfg.resolution.target_height() {
        if target_h < cfg.height {
            args.extend(["-vf".into(), format!("scale=-2:{target_h}")]);
        }
    }

    // Video encoder + 2-second GOP for clean fragment boundaries
    let gop = (cfg.fps * 2).max(30);
    args.extend([
        "-c:v".into(),
        cfg.encoder.ffmpeg_encoder().into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-b:v".into(),
        format!("{}k", cfg.video_bitrate_kbps),
        "-maxrate".into(),
        format!("{}k", cfg.video_bitrate_kbps),
        "-bufsize".into(),
        format!("{}k", cfg.video_bitrate_kbps * 2),
        "-g".into(),
        gop.to_string(),
    ]);

    match cfg.encoder {
        EncoderKind::Nvenc => {
            args.extend(["-preset".into(), "p4".into(), "-tune".into(), "ll".into()]);
        }
        EncoderKind::Amf => {
            args.extend(["-quality".into(), "speed".into()]);
        }
        EncoderKind::Qsv => {
            args.extend(["-preset".into(), "veryfast".into()]);
        }
        EncoderKind::CpuX264 => {
            args.extend([
                "-preset".into(),
                "ultrafast".into(),
                "-tune".into(),
                "zerolatency".into(),
            ]);
        }
    }

    // Audio encoding (AAC 192k per track)
    args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);

    match &cfg.output_mode {
        CaptureOutputMode::FragmentedStdout => {
            args.extend([
                "-f".into(),
                "mp4".into(),
                "-movflags".into(),
                "frag_keyframe+empty_moov+default_base_moof".into(),
                "pipe:1".into(),
            ]);
        }
        CaptureOutputMode::DirectFile(path) => {
            args.extend([
                "-f".into(),
                "mp4".into(),
                "-movflags".into(),
                "+faststart".into(),
                path.to_string_lossy().into_owned(),
            ]);
        }
    }

    args
}
