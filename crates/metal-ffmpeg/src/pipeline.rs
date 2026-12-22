use metal_core::models::{EncoderKind, ResolutionPreset, TrackKind};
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
    /// One stereo `f32le` pipe per track, in file order.
    pub audio: Vec<(TrackKind, String)>,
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

    // Then one f32le stereo pipe per audio track
    for (_, pipe) in &cfg.audio {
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
            pipe.clone(),
        ]);
    }

    // Stream mapping: video, the mix if there's more than one track, then each track by itself
    let count = cfg.audio.len();
    let mut names: Vec<TrackKind> = cfg.audio.iter().map(|(kind, _)| *kind).collect();
    args.extend(["-map".into(), "0:v:0".into()]);
    if count > 1 {
        let inputs: String = (1..=count).map(|i| format!("[{i}:a]")).collect();
        args.extend([
            "-filter_complex".into(),
            format!("{inputs}amix=inputs={count}:dropout_transition=0:normalize=0[mix]"),
            "-map".into(),
            "[mix]".into(),
        ]);
        names.insert(0, TrackKind::Mix);
    }
    for i in 1..=count {
        args.extend(["-map".into(), format!("{i}:a:0")]);
    }
    // `handler_name` is the only track name that survives the remux to a normal MP4.
    for (i, kind) in names.iter().enumerate() {
        args.extend([
            format!("-metadata:s:a:{i}"),
            format!("handler_name={}", kind.label()),
        ]);
    }

    // Optional scaling filter
    if let Some(target_h) = cfg.resolution.target_height() {
        if target_h < cfg.height {
            args.extend(["-vf".into(), format!("scale=-2:{target_h}")]);
        }
    }

    // Each GOP becomes one fragment. One second keeps the newest, still-open fragment short, so a
    // replay save doesn't have to wait long for the moment the hotkey was pressed.
    let gop = cfg.fps.max(15);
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
        EncoderKind::MediaFoundation => {}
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
        // Fragmented as well: a recording cut short by a crash or power loss stays readable.
        CaptureOutputMode::DirectFile(path) => {
            args.extend([
                "-f".into(),
                "mp4".into(),
                "-movflags".into(),
                "frag_keyframe+empty_moov+default_base_moof".into(),
                "-flush_packets".into(),
                "1".into(),
                path.to_string_lossy().into_owned(),
            ]);
        }
    }

    args
}
