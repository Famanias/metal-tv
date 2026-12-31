use metal_core::edit::{BlurBox, BlurStyle, FrameShape, Segment};
use metal_core::models::{
    AudioTrack, EncoderKind, ExportRequest, ExportTarget, ResolutionPreset, TrackKind,
};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::export::run_export;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::pipeline::{build_capture_args, CapturePipelineConfig};
use metal_ffmpeg::preview::{
    decode_single_frame_rgba, decode_thumb_rgba, spawn_audio_preview, spawn_video_preview,
};
use metal_ffmpeg::probe::probe_media;
use metal_ffmpeg::render::Picture;
use metal_ffmpeg::thumbnail::generate_thumbnail;
use metal_ffmpeg::waveform::{scan_waveform, Waveform};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::tempdir;

fn synthesize_two_track_mp4(ffmpeg: &Path, job: &JobObject, out: &Path) {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=2:size=640x360:rate=30",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=48000",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=880:duration=2:sample_rate=48000",
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-map",
        "2:a:0",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        &out.to_string_lossy(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

    let mut child = job.spawn_hidden(&mut cmd).unwrap();
    let status = child.wait().unwrap();
    assert!(status.success(), "failed to synthesize test MP4");
}

#[test]
fn pipeline_args_include_low_latency_pipe_flags() {
    let cfg = CapturePipelineConfig {
        width: 1920,
        height: 1080,
        fps: 60,
        video_bitrate_kbps: 14_000,
        resolution: ResolutionPreset::P1080,
        encoder: EncoderKind::CpuX264,
        encoded: false,
        video_pipe: r"\\.\pipe\v".into(),
        audio: vec![
            (TrackKind::Game, r"\\.\pipe\g".into()),
            (TrackKind::Mic, r"\\.\pipe\m".into()),
        ],
        sample_rate: 48_000,
    };
    let args = build_capture_args(&cfg);
    let probesize_count = args.iter().filter(|a| a.as_str() == "-probesize").count();
    assert_eq!(probesize_count, 3);
    assert!(args.iter().any(|a| a.contains("frag_keyframe")));
}

#[test]
fn real_ffmpeg_probe_thumbnail_export_and_preview() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let job = JobObject::new().unwrap();
    let dir = tempdir().unwrap();

    let src_mp4 = dir.path().join("source.mp4");
    synthesize_two_track_mp4(&paths.ffmpeg, &job, &src_mp4);

    // 1. Probe
    let probe = probe_media(&paths, &src_mp4).unwrap();
    assert_eq!(probe.width, 640);
    assert_eq!(probe.height, 360);
    assert_eq!(probe.audio_streams, 2);
    assert!(probe.duration_secs >= 1.5);

    // 2. Thumbnail
    let thumb = dir.path().join("thumb.jpg");
    generate_thumbnail(&paths, &job, &src_mp4, &thumb, 0.2).unwrap();
    assert!(std::fs::metadata(&thumb).unwrap().len() > 1000);

    // 3. Export with trim + target size + dual-track mix
    let exported = dir.path().join("exported.mp4");
    let req = ExportRequest {
        segments: vec![Segment::new(&src_mp4, 0.2, 1.5)],
        output_path: exported.clone(),
        target: ExportTarget::Discord10Mb,
        tracks: vec![
            AudioTrack {
                gain: 0.8,
                ..AudioTrack::new(TrackKind::Game, 0)
            },
            AudioTrack::new(TrackKind::Mic, 1),
        ],
        frame: FrameShape::Original,
        blur: vec![],
        encoder: EncoderKind::CpuX264,
    };
    let mut saw_done = false;
    run_export(&paths, &job, &req, || req.encoder, |p| {
        if p.done {
            saw_done = true;
        }
        true
    })
    .unwrap();
    assert!(saw_done);
    let exp_probe = probe_media(&paths, &exported).unwrap();
    assert!(exp_probe.size_bytes < 10 * 1024 * 1024);
    assert_eq!(exp_probe.tracks, [AudioTrack::new(TrackKind::Mix, 0)]);

    let files = || std::fs::read_dir(dir.path()).unwrap().count();
    let before = files();
    let again = ExportRequest { output_path: dir.path().join("cancelled.mp4"), ..req };
    let cancelled = run_export(&paths, &job, &again, || again.encoder, |_| false);
    assert!(matches!(cancelled, Err(metal_ffmpeg::export::ExportError::Cancelled)));
    assert_eq!(files(), before, "a cancelled export leaves nothing behind");

    // 4. Video preview frame decode
    let picture = Picture {
        src: (640, 360),
        boxes: &[],
        frame: FrameShape::Original,
        out: (160, 90),
        fps: 15,
    };
    let (mut vchild, mut vout) = spawn_video_preview(&paths, &job, &src_mp4, 0.0, 1.0, &picture).unwrap();
    let mut frame = vec![0u8; 160 * 90 * 4];
    vout.read_exact(&mut frame).unwrap();
    let _ = vchild.kill();
    let _ = vchild.wait();

    // 5. 4-channel f32le audio preview decode
    let mut achild = spawn_audio_preview(&paths, &job, &src_mp4, 0.0, 1.0, &[0, 1]).unwrap();
    let mut aout = achild.stdout.take().unwrap();
    let mut pcm_bytes = vec![0u8; 4096 * 4 * 4];
    aout.read_exact(&mut pcm_bytes).unwrap();
    let _ = achild.kill();
    let _ = achild.wait();

    let mut max_game = 0.0f32;
    let mut max_mic = 0.0f32;
    for chunk in pcm_bytes.chunks_exact(16) {
        let g = f32::from_le_bytes(chunk[0..4].try_into().unwrap()).abs();
        let m = f32::from_le_bytes(chunk[8..12].try_into().unwrap()).abs();
        max_game = max_game.max(g);
        max_mic = max_mic.max(m);
    }
    assert!(max_game > 0.01, "expected non-zero game audio");
    assert!(max_mic > 0.01, "expected non-zero mic audio");

    // 6. Real single-frame seek decodes distinct frames at t=0.1s vs t=1.5s
    let f1 = decode_single_frame_rgba(&paths, &job, &src_mp4, 0.1, &picture)
        .expect("decode frame at 0.1s");
    let f2 = decode_single_frame_rgba(&paths, &job, &src_mp4, 1.5, &picture)
        .expect("decode frame at 1.5s");
    assert_eq!(f1.len(), 160 * 90 * 4);
    assert_ne!(f1, f2, "frames at 0.1s and 1.5s must differ");

    // 7. Timeline thumbnails
    let thumb = decode_thumb_rgba(&paths, &job, &src_mp4, 1.2, (96, 54)).expect("thumbnail");
    assert_eq!(thumb.len(), 96 * 54 * 4);

    // 8. Waveform: both tracks are steady tones, and the saved copy matches the scan
    let tracks = AudioTrack::from_names(&["", ""]);
    let mut scanned = Waveform::empty(&tracks);
    scan_waveform(&paths, &job, &src_mp4, &tracks, |peaks| {
        scanned.peaks.extend_from_slice(peaks);
        true
    })
    .unwrap();
    assert!((38..=41).contains(&(scanned.peaks.len() / 2)), "20 a second for each track");
    assert!(scanned.peaks[4..70].iter().all(|p| (25..40).contains(p)), "sine is an eighth");
    let cache = dir.path().join("source.mp4.peaks");
    assert_eq!(Waveform::load(&cache, 5, &tracks), None);
    scanned.save(&cache, 5).unwrap();
    assert_eq!(Waveform::load(&cache, 5, &tracks), Some(scanned));
    assert_eq!(Waveform::load(&cache, 6, &tracks), None, "the video changed");
}

/// Noisy 1080p60 is the worst case for Windows' encoder, which ignores low bitrates at that size.
#[test]
fn windows_encoder_makes_a_playable_export_within_the_size_limit() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let job = JobObject::new().unwrap();
    let dir = tempdir().unwrap();
    let src = dir.path().join("noisy.mp4");
    let made = Command::new(&paths.ffmpeg)
        .args(["-loglevel", "error", "-f", "lavfi", "-i"])
        .arg("testsrc2=s=1920x1080:r=60:d=5,noise=alls=12:allf=t")
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "24"])
        .arg(&src)
        .status()
        .unwrap();
    assert!(made.success());

    let out = dir.path().join("small.mp4");
    let req = ExportRequest {
        segments: vec![Segment::new(src, 0.0, 5.0)],
        output_path: out.clone(),
        target: ExportTarget::CustomMb(2),
        tracks: Vec::new(),
        frame: FrameShape::Original,
        blur: Vec::new(),
        encoder: EncoderKind::MediaFoundation,
    };
    run_export(&paths, &job, &req, || req.encoder, |_| true).unwrap();

    let probe = probe_media(&paths, &out).unwrap();
    assert!(probe.size_bytes < 2 * 1024 * 1024, "got {} bytes", probe.size_bytes);
    assert!((probe.duration_secs - 5.0).abs() < 0.1);
    let picture = Picture {
        src: (probe.width, probe.height),
        boxes: &[],
        frame: FrameShape::Original,
        out: (160, 90),
        fps: 60,
    };
    assert!(decode_single_frame_rgba(&paths, &job, &out, 2.5, &picture).is_some());
}

#[test]
fn the_preview_at_every_speed_has_the_right_length_and_hides_every_picture() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let job = JobObject::new().unwrap();
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.mp4");
    synthesize_two_track_mp4(&paths.ffmpeg, &job, &source);
    let hidden = BlurBox::new(0.0, 0.0, 0.5, 1.0, BlurStyle::Solid);
    let (w, h) = (160, 90);
    let picture = Picture {
        src: (640, 360),
        boxes: &[hidden],
        frame: FrameShape::Original,
        out: (w, h),
        fps: 30,
    };
    for speed in [0.25, 0.5, 1.0, 1.5, 2.0] {
        let output = |mut from: Box<dyn Read>| {
            let mut bytes = Vec::new();
            from.read_to_end(&mut bytes).unwrap();
            bytes
        };
        // The clip is 2 seconds long.
        let secs = 2.0 / speed;
        let (mut child, rgba) =
            spawn_video_preview(&paths, &job, &source, 0.0, speed, &picture).unwrap();
        let rgba = output(Box::new(rgba));
        let _ = child.wait();
        let frames = rgba.len() as f64 / f64::from(w * h * 4);
        assert!((frames - secs * 30.0).abs() <= 2.0, "{speed}x: {frames} pictures");
        for (i, px) in rgba.chunks_exact(4).enumerate() {
            let x = i as u32 % w;
            assert!(x >= w / 2 - 2 || px[..3].iter().all(|c| *c < 8), "{speed}x: {px:?} at {x}");
        }
        let mut child =
            spawn_audio_preview(&paths, &job, &source, 0.0, speed, &[0, 1]).unwrap();
        let pcm = output(Box::new(child.stdout.take().unwrap()));
        let _ = child.wait();
        let heard = pcm.len() as f64 / (48_000.0 * 2.0 * 8.0);
        assert!((heard - secs).abs() < 0.15, "{speed}x: {heard} seconds of sound");
    }
}

#[test]
fn the_preview_hides_a_box_at_its_own_times_at_every_speed() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let job = JobObject::new().unwrap();
    let dir = tempdir().unwrap();
    // White only while it should be hidden.
    let source = dir.path().join("source.mp4");
    let video = "color=black:s=64x36:r=60:d=3,drawbox=color=white:t=fill:enable='between(n,60,119)'";
    let made = Command::new(&paths.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", video])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&source)
        .status();
    assert!(made.unwrap().success());
    let (w, h) = (64, 36);
    let mut hidden = BlurBox::new(0.0, 0.0, 1.0, 1.0, BlurStyle::Solid);
    for (during, shown) in [((1.0, 2.0), false), ((2.5, 3.0), true)] {
        hidden.during = Some(during);
        let boxes = [hidden];
        let picture = Picture { src: (w, h), boxes: &boxes, frame: FrameShape::Original, out: (w, h), fps: 30 };
        for (speed, start) in [(0.5, 0.75), (1.0, 0.0), (1.0, 1.5), (2.0, 0.25)] {
            let (mut child, mut pictures) = spawn_video_preview(&paths, &job, &source, start, speed, &picture).unwrap();
            let mut rgba = Vec::new();
            pictures.read_to_end(&mut rgba).unwrap();
            let _ = child.wait();
            assert_eq!(rgba.chunks_exact(4).any(|px| px[0] > 60), shown, "{during:?} at {speed}x from {start}");
        }
    }
}

#[test]
fn the_preview_never_shows_a_picture_from_after_a_cut() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let job = JobObject::new().unwrap();
    let dir = tempdir().unwrap();
    // White from frame 67 on, where the part ends.
    let source = dir.path().join("source.mp4");
    let video = "color=black:s=64x36:r=60:d=2,drawbox=color=white:t=fill:enable='gte(n,67)'";
    let status = Command::new(&paths.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", video])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&source)
        .status()
        .unwrap();
    assert!(status.success());
    let (w, h) = (64, 36);
    let picture = Picture {
        src: (w, h),
        boxes: &[],
        frame: FrameShape::Original,
        out: (w, h),
        fps: 30,
    };
    for speed in [0.25, 0.5, 1.0, 1.5, 2.0] {
        for first in 40..44 {
            let start = f64::from(first) / 60.0;
            let (mut child, mut pictures) =
                spawn_video_preview(&paths, &job, &source, start, speed, &picture).unwrap();
            // As many as playback takes for a part this long.
            let plays = (67.0 / 60.0 - start) / speed;
            let frames = (plays * 30.0 - 0.01).ceil() as usize;
            let mut rgba = vec![0u8; frames * (w * h * 4) as usize];
            pictures.read_exact(&mut rgba).unwrap();
            let _ = child.kill();
            let _ = child.wait();
            let shown = rgba.chunks_exact(4).any(|px| px[0] > 60);
            assert!(!shown, "{speed}x from frame {first} shows what was cut off");
        }
    }
}

#[test]
fn an_export_that_came_out_too_large_is_not_left_behind_when_the_next_try_is_cancelled() {
    let dir = tempdir().unwrap();
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let job = JobObject::new().unwrap();
    let source = dir.path().join("noise.mp4");
    // Noise, at a size where even the worst quality is over the limit.
    let made = Command::new(&paths.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
        .args(["color=s=1280x720:r=60:d=4,noise=alls=100:allf=t", "-c:v", "libx264"])
        .args(["-preset", "ultrafast", "-qp", "20"])
        .arg(&source)
        .status();
    assert!(made.unwrap().success());
    let out = dir.path().join("small.mp4");
    let req = ExportRequest {
        segments: vec![Segment::new(&source, 0.0, 4.0)],
        output_path: out.clone(),
        target: ExportTarget::CustomMb(1),
        tracks: vec![],
        frame: FrameShape::Original,
        blur: vec![],
        encoder: EncoderKind::CpuX264,
    };
    // Goes on until a finished try is there, and then cancels the next one.
    let mut too_large = false;
    let result = run_export(&paths, &job, &req, || req.encoder, |_| {
        too_large |= out.exists();
        !too_large
    });
    assert!(too_large, "the first try fitted: {result:?}");
    assert!(result.is_err());
    assert!(!out.exists());
}

#[test]
fn a_cover_picture_is_not_taken_for_the_video() {
    let dir = tempdir().unwrap();
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let video = dir.path().join("covered.mp4");
    let made = Command::new(&paths.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "color=s=320x180:r=30:d=1"])
        .args(["-f", "lavfi", "-i", "color=c=red:s=100x100:r=1:d=1"])
        .args(["-map", "0", "-map", "1", "-c:v:0", "libx264", "-c:v:1", "mjpeg", "-frames:v:1", "1"])
        .args(["-disposition:v:1", "attached_pic"])
        .arg(&video)
        .status();
    assert!(made.unwrap().success());
    let probe = probe_media(&paths, &video).unwrap();
    assert_eq!((probe.width, probe.height, probe.fps), (320, 180, 30));
}
