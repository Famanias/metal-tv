use metal_core::models::{EncoderKind, ResolutionPreset, TrackKind};
use metal_core::traits::{AudioBackend, CaptureBackend};
use metal_daemon::recorder::{
    finalize_recording, find_unfinished_recordings, recording_work_path, CaptureSession,
    RecordingFile,
};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::probe::probe_media;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// How many video frames a file really has.
fn frames_in(paths: &FfmpegPaths, file: &Path) -> u64 {
    let ffprobe = paths.ffprobe.as_ref().expect("ffprobe.exe required");
    let out = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-count_packets"])
        .args(["-show_entries", "stream=nb_read_packets", "-of", "default=nk=1:nw=1"])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
}

/// Grey frames at 30 fps, ending after `frames` the way a closed window does.
struct Video {
    frames: u32,
}

impl CaptureBackend for Video {
    fn width(&self) -> u32 {
        160
    }
    fn height(&self) -> u32 {
        90
    }
    fn fps(&self) -> u32 {
        30
    }
    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        if self.frames == 0 {
            return false;
        }
        self.frames -= 1;
        std::thread::sleep(Duration::from_millis(30));
        out.resize(160 * 90 * 4, 90);
        true
    }
}

/// Frames as fast as they're taken, which is faster than FFmpeg can be.
struct Flood {
    frames: u64,
}

impl CaptureBackend for Flood {
    fn width(&self) -> u32 {
        640
    }
    fn height(&self) -> u32 {
        360
    }
    fn fps(&self) -> u32 {
        30
    }
    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        if self.frames == 0 {
            return false;
        }
        self.frames -= 1;
        // A pause now and then lets the recorder make up for some of what it dropped.
        if self.frames % 50 < 10 {
            std::thread::sleep(Duration::from_millis(20));
        }
        out.resize(640 * 360 * 4, 90);
        true
    }
}

struct Quiet;

impl AudioBackend for Quiet {
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn channels(&self) -> u16 {
        2
    }
    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        std::thread::sleep(Duration::from_millis(20));
        out.clear();
        out.resize(960 * 2, 0.0);
        out.len()
    }
}

fn record(paths: &FfmpegPaths, frames: u32, raw: &Path) -> (CaptureSession, RecordingFile) {
    let session = capture(paths, Box::new(Video { frames }));
    let file = session.record_to(raw).unwrap();
    (session, file)
}

fn capture(paths: &FfmpegPaths, video: Box<dyn CaptureBackend>) -> CaptureSession {
    CaptureSession::start(
        paths,
        video,
        vec![(TrackKind::Game, Box::new(Quiet)), (TrackKind::Mic, Box::new(Quiet))],
        EncoderKind::CpuX264,
        ResolutionPreset::Native,
        800,
    )
    .unwrap()
}

#[test]
fn stopped_recording_is_a_playable_file() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();
    let dest = dir.path().join("session.mp4");
    let raw = recording_work_path(&dest);

    let (session, file) = record(&paths, u32::MAX, &raw);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(find_unfinished_recordings(dir.path()), vec![raw.clone()]);
    session.finish();
    file.close().1.unwrap();

    assert!(finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap() > 1024);
    let probe = probe_media(&paths, &dest).unwrap();
    assert_eq!(probe.tracks.len(), 2);
    assert!(probe.duration_secs > 2.0, "got {}s", probe.duration_secs);
    assert!(!raw.exists(), "working file should be cleaned up");
}

#[test]
fn dropped_and_repeated_frames_are_counted() {
    const CAPTURED: u64 = 1000;
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();
    let dest = dir.path().join("flood.mp4");
    let raw = recording_work_path(&dest);

    let session = capture(&paths, Box::new(Flood { frames: CAPTURED }));
    let file = session.record_to(&raw).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !session.source_closed() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(session.source_closed());
    session.finish();
    let (frames, written) = file.close();
    written.unwrap();
    finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap();

    println!("{frames}");
    assert!(frames.dropped > 0 && frames.repeated > 0, "{frames}");
    assert_eq!(frames.written, frames_in(&paths, &dest));
    // Every captured frame is accounted for, but for the few still waiting at the end.
    let waiting = CAPTURED + frames.repeated - frames.dropped - frames.written;
    assert!(waiting <= 4, "{waiting} missing: {frames}");
}

#[test]
fn recording_beside_a_replay_counts_only_its_own_frames() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();
    let (dest, clip) = (dir.path().join("late.mp4"), dir.path().join("clip.mp4"));
    let raw = recording_work_path(&dest);

    let session = capture(&paths, Box::new(Video { frames: u32::MAX }));
    session.start_replay(30);
    std::thread::sleep(Duration::from_millis(3500));
    let file = session.record_to(&raw).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let replay = session.replay_handle().unwrap().flush_clip(&clip).unwrap();
    session.finish();
    let (frames, written) = file.close();
    written.unwrap();
    finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap();

    assert_eq!(frames.written, frames_in(&paths, &dest));
    assert_eq!(replay.frames.written, frames_in(&paths, &clip));
    assert!(frames.written < replay.frames.written, "{frames} against {}", replay.frames);
}

#[test]
fn recording_survives_its_window_closing_and_a_crash() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();

    // Window closes after about a second.
    let dest = dir.path().join("closed.mp4");
    let raw = recording_work_path(&dest);
    let (session, file) = record(&paths, 40, &raw);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !session.source_closed() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(session.source_closed());
    session.finish();
    file.close().1.unwrap();
    finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap();
    assert!(probe_media(&paths, &dest).unwrap().duration_secs > 1.0);

    // Killed outright, as in a crash: what reached the disk is still recoverable.
    let dest = dir.path().join("crashed.mp4");
    let raw = recording_work_path(&dest);
    let (session, file) = record(&paths, u32::MAX, &raw);
    std::thread::sleep(Duration::from_millis(3500));
    session.stop();
    file.close().1.unwrap();
    finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap();
    assert!(probe_media(&paths, &dest).unwrap().duration_secs > 0.9);
}

#[test]
fn encoder_that_dies_is_reported_and_never_hangs() {
    let real = discover_ffmpeg().expect("ffmpeg.exe required");
    // Exits immediately without opening any of the pipes.
    let broken = FfmpegPaths {
        ffmpeg: r"C:\Windows\System32\where.exe".into(),
        ..real
    };
    let dir = tempdir().unwrap();
    let (session, _file) = record(&broken, u32::MAX, &dir.path().join("x.recording"));
    let started = Instant::now();
    while session.encoder_failure().is_none() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(session.encoder_failure().is_some());
    session.stop();
    assert!(started.elapsed() < Duration::from_secs(8));
}
