//! Drives the recorder's decisions with a pretend window, so no game or screen is needed.

use metal_core::sounds::{SoundSettings, SoundStyle};
use metal_core::config::AppConfig;
use metal_core::library::FsLibraryStore;
use metal_core::models::{CaptureSource, CaptureState, CaptureStatus, EncoderKind, ResolutionPreset, TrackKind};
use metal_core::traits::{AudioBackend, CaptureBackend};
use metal_daemon::engine::Engine;
use metal_daemon::recorder::CaptureSession;
use metal_daemon::targets::{Resolution, ResolvedSource};
use metal_daemon::wgc::{CaptureTarget, SourceSize};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::probe::probe_media;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tempfile::tempdir;

struct Video {
    alive: Arc<AtomicBool>,
    bright: Arc<AtomicBool>,
    /// Set by the first read, as time in a capture starts once FFmpeg is ready.
    due: Option<Instant>,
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
        // Keeps to the clock, as the real one does.
        let due = self.due.get_or_insert_with(Instant::now);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        *due += Duration::from_secs(1) / 30;
        let shade = if self.bright.load(Ordering::SeqCst) { 200 } else { 90 };
        out.resize(160 * 90 * 4, shade);
        self.alive.load(Ordering::SeqCst)
    }
}

struct Quiet {
    /// Set by the first read, as time in a capture starts once FFmpeg is ready.
    due: Option<Instant>,
}

impl AudioBackend for Quiet {
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn channels(&self) -> u16 {
        2
    }
    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        let due = self.due.get_or_insert_with(Instant::now);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        *due += Duration::from_millis(20);
        out.clear();
        out.resize(960 * 2, 0.0);
        out.len()
    }
}

/// The world outside the recorder: what's open, and what happened to it.
struct World {
    open: Arc<Mutex<Option<ResolvedSource>>>,
    alive: Arc<AtomicBool>,
    bright: Arc<AtomicBool>,
    size: SourceSize,
    captures_started: Arc<AtomicUsize>,
    newest_encoder: Arc<AtomicU32>,
}

fn window(game: &str) -> ResolvedSource {
    ResolvedSource {
        target: CaptureTarget::Window(1),
        label: format!("{game} window"),
        game: Some(game.into()),
    }
}

fn engine(clips_dir: &Path, ffmpeg: FfmpegPaths, change: impl FnOnce(&mut AppConfig)) -> (Engine, World) {
    log(); // Starts it before anything is logged.
    let mut config = AppConfig {
        clips_dir: clips_dir.to_path_buf(),
        toast_enabled: false,
        sounds: SoundSettings { style: SoundStyle::Off, ..Default::default() },
        buffer_seconds: 10,
        capture_source: CaptureSource::Window {
            hwnd: 1,
            title: "Game".into(),
            exe: "game.exe".into(),
        },
        ..AppConfig::default()
    };
    change(&mut config);
    let world = World {
        open: Arc::default(),
        alive: Arc::new(AtomicBool::new(true)),
        bright: Arc::default(),
        size: SourceSize::default(),
        captures_started: Arc::default(),
        newest_encoder: Arc::default(),
    };
    world.size.set(160, 90);
    let (open, alive) = (Arc::clone(&world.open), Arc::clone(&world.alive));
    let bright = Arc::clone(&world.bright);
    let (size, started) = (world.size.clone(), Arc::clone(&world.captures_started));
    let encoder = Arc::clone(&world.newest_encoder);
    let engine = Engine::with_capture(
        config,
        CaptureStatus::default(),
        Some(ffmpeg),
        Box::new(move |_, _| match open.lock().unwrap().clone() {
            Some(source) => Resolution::Ready(source),
            None => Resolution::Waiting("Game to open".into()),
        }),
        Box::new(move |engine, _, _| {
            started.fetch_add(1, Ordering::SeqCst);
            let session = CaptureSession::start(
                engine.ffmpeg.as_ref().unwrap(),
                Box::new(Video {
                    alive: Arc::clone(&alive),
                    bright: Arc::clone(&bright),
                    due: None,
                }),
                vec![
                    (TrackKind::Game, Box::new(Quiet { due: None })),
                    (TrackKind::Mic, Box::new(Quiet { due: None })),
                ],
                EncoderKind::CpuX264,
                ResolutionPreset::Native,
                800,
            )
            .map_err(|e| e.to_string())?;
            encoder.store(session.encoder_pid().unwrap(), Ordering::SeqCst);
            Ok((session, size.clone()))
        }),
    );
    (engine, world)
}

fn ffmpeg() -> FfmpegPaths {
    discover_ffmpeg().expect("ffmpeg.exe required")
}

/// What all tests here have logged so far. One log for the whole process, as `tracing` can turn a
/// line off for a test's own log when another test gets to that line first.
fn log() -> String {
    static LOG: OnceLock<tempfile::NamedTempFile> = OnceLock::new();
    let file = LOG.get_or_init(|| {
        let file = tempfile::NamedTempFile::new().unwrap();
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(Mutex::new(file.reopen().unwrap()))
            .init();
        file
    });
    std::fs::read_to_string(file.path()).unwrap()
}

/// Whether `log` has the line that benchmarks read, with believable numbers.
fn reports_frames(log: &str, what: &str, file: &Path) -> bool {
    let start = format!("{what} frames: ");
    let end = format!(" repeated: {}", file.display());
    log.lines().any(|line| {
        let counts = line.split_once(&start).and_then(|(_, rest)| rest.strip_suffix(&end));
        let written = counts.and_then(|c| c.split_once(" written, ")?.0.parse::<u64>().ok());
        written.is_some_and(|n| n > 0)
    })
}

/// Ticks like the daemon does until `done`, failing after `secs`.
fn tick_until(engine: &mut Engine, secs: u64, mut done: impl FnMut(&mut Engine) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !done(engine) {
        assert!(Instant::now() < deadline, "timed out: {:?}", engine.status);
        assert!(engine.tick().is_none());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn replay_waits_for_its_window_and_follows_it() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});

    engine.start_replay();
    assert_eq!(engine.status.state, CaptureState::Idle);
    assert_eq!(engine.status.waiting_for.as_deref(), Some("Game to open"));
    assert_eq!(
        engine.begin_save(None).err().as_deref(),
        Some("Waiting for Game to open")
    );
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 0);

    *world.open.lock().unwrap() = Some(window("Game"));
    engine.tick();
    assert_eq!(engine.status.state, CaptureState::Buffering);
    assert_eq!(engine.status.waiting_for, None);

    *world.open.lock().unwrap() = None;
    world.alive.store(false, Ordering::SeqCst);
    tick_until(&mut engine, 10, |e| e.status.state == CaptureState::Idle);
    assert_eq!(engine.status.waiting_for.as_deref(), Some("Game to open"));
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);
}

#[test]
fn saved_clip_is_filed_under_its_game_and_marked_as_ours() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    // Another game in front must not rename a clip of this window.
    engine.foreground_changed(r"C:\Games\VALORANT-Win64-Shipping.exe".into());
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 2);

    let job = engine.begin_save(None).unwrap();
    assert!(engine.is_saving() && job.is_replay());
    let clip = job.run().unwrap();
    assert!(reports_frames(&log(), "Clip", &clip.file_path), "{}", log());
    engine.finish_save(true, None);

    assert!(!engine.is_saving());
    assert_eq!(engine.status.library_version, 1);
    assert_eq!(clip.game, "Game");
    assert_eq!(clip.file_path.parent().unwrap(), dir.path().join("Game"));
    assert!(clip.made_by_us && clip.tracks.len() == 2 && !clip.is_full_recording);

    let gif = engine.begin_gif().unwrap().run().unwrap();
    engine.finish_save(true, None);
    assert!(std::fs::read(&gif).unwrap().starts_with(b"GIF89a"));
    let exports: Vec<_> = std::fs::read_dir(dir.path().join("exports")).unwrap().collect();
    assert_eq!(exports.len(), 1, "only the GIF is left");
    engine.stop_replay();
}

#[test]
fn display_clips_use_the_game_in_front_only_while_it_is() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(ResolvedSource {
        target: CaptureTarget::PrimaryDisplay,
        label: "Display 1".into(),
        game: None,
    });
    engine.start_replay();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 1);

    let mut saved_as = |exe: &str| {
        engine.foreground_changed(exe.into());
        let clip = engine.begin_save(None).unwrap().run().unwrap();
        engine.finish_save(true, None);
        clip.game
    };
    assert_eq!(saved_as("VALORANT-Win64-Shipping.exe"), "VALORANT");
    assert_eq!(saved_as("explorer.exe"), "Desktop");
}

#[test]
fn recording_refuses_a_second_start_and_survives_its_window_closing() {
    let dir = tempdir().unwrap();
    let ffmpeg = ffmpeg();
    let (mut engine, world) = engine(dir.path(), ffmpeg.clone(), |_| {});
    assert!(engine.start_recording(None).is_err(), "nothing to record yet");

    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_recording(None).unwrap();
    assert_eq!(engine.status.state, CaptureState::Recording);
    assert_eq!(engine.start_recording(None).err().as_deref(), Some("Already recording"));
    std::thread::sleep(Duration::from_secs(2));

    *world.open.lock().unwrap() = None;
    world.alive.store(false, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(10);
    let job = loop {
        if let Some(job) = engine.tick() {
            break job;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(!job.is_replay());
    let clip = job.run().unwrap();
    assert!(reports_frames(&log(), "Recording", &clip.file_path), "{}", log());
    assert!(clip.is_full_recording && clip.made_by_us);
    assert!(probe_media(&ffmpeg, &clip.file_path).unwrap().duration_secs > 1.0);
    assert_ne!(engine.status.state, CaptureState::Recording);
}

#[test]
fn resized_window_restarts_the_replay_only_once_it_settles() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();

    let resized = Instant::now();
    world.size.set(320, 180);
    let started = Arc::clone(&world.captures_started);
    tick_until(&mut engine, 10, |_| started.load(Ordering::SeqCst) == 2);
    assert!(resized.elapsed() >= Duration::from_secs(3));

    // Now at its real size, it's left alone.
    for _ in 0..5 {
        engine.tick();
    }
    assert_eq!(started.load(Ordering::SeqCst), 2);
    engine.stop_replay();
}

#[test]
fn auto_capture_switched_off_records_nothing() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |c| {
        c.capture_source = CaptureSource::Auto;
        c.auto_capture_games = false;
    });
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    engine.tick();
    assert_eq!(engine.status.state, CaptureState::Idle);
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 0);
}

#[test]
fn broken_encoder_is_reported_and_not_restarted_nonstop() {
    let dir = tempdir().unwrap();
    let broken = FfmpegPaths {
        ffmpeg: r"C:\Windows\System32\where.exe".into(),
        ..ffmpeg()
    };
    let (mut engine, world) = engine(dir.path(), broken, |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    tick_until(&mut engine, 10, |e| e.status.state == CaptureState::Error);
    assert!(engine.status.last_error.as_deref().unwrap().starts_with("Replay stopped"));
    for _ in 0..10 {
        engine.tick();
    }
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);
}

#[test]
fn bookmarks_end_up_in_the_recording_even_after_a_crash() {
    use metal_core::library::FsLibraryStore;
    use metal_core::traits::LibraryStore;
    use metal_daemon::engine::recover_recordings;
    use metal_daemon::events::{append, events_path};
    use metal_daemon::recorder::find_unfinished_recordings;

    let dir = tempdir().unwrap();
    let ffmpeg = ffmpeg();
    let (mut engine, world) = engine(dir.path(), ffmpeg.clone(), |_| {});
    assert_eq!(
        engine.add_event("bookmark", "hotkey", "").err().as_deref(),
        Some("Replay buffer is not active")
    );

    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_recording(None).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let at = engine.add_event("bookmark", "hotkey", "").unwrap().unwrap();
    engine.add_event("kill", "some-game", "Ace").unwrap();
    assert_eq!(engine.status.bookmarks, 1, "only bookmarks are counted");
    let raw = find_unfinished_recordings(dir.path()).pop().unwrap();
    assert!(events_path(&raw).exists());

    let clip = engine.end_recording().unwrap().run().unwrap();
    assert_eq!(engine.status.bookmarks, 0);
    assert_eq!(clip.events.len(), 2);
    assert_eq!(u128::from(clip.events[0].at_ms), at.as_millis());
    assert!(clip.events[0].at_ms > 500 && clip.events[0].at_ms < 3000);
    assert_eq!(clip.events[1].source, "some-game");
    assert!(!events_path(&raw).exists(), "the working file is gone");

    // What a crash leaves: a working file, its events, and a last line cut short.
    let raw = dir.path().join("Game").join("Game_crashed.recording");
    std::fs::copy(&clip.file_path, &raw).unwrap();
    append(&raw, &clip.events[0]).unwrap();
    let mut text = std::fs::read_to_string(events_path(&raw)).unwrap();
    text.push_str("{\"at_ms\":22");
    std::fs::write(events_path(&raw), text).unwrap();
    recover_recordings(vec![raw.clone()], dir.path(), &ffmpeg, 30);
    let clips = FsLibraryStore::new(dir.path().to_path_buf()).list_clips().unwrap();
    let recovered = clips.iter().find(|c| c.title == "Game_crashed").unwrap();
    assert_eq!(recovered.events, clip.events[..1]);
    assert!(!events_path(&raw).exists() && !raw.exists());
}

/// When the picture turns bright, in seconds.
fn turns_bright_at(ffmpeg: &FfmpegPaths, clip: &Path) -> f64 {
    let out = std::process::Command::new(&ffmpeg.ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(clip)
        .args(["-vf", "fps=30,scale=1:1", "-pix_fmt", "gray", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    out.stdout.iter().position(|&shade| shade > 140).expect("never bright") as f64 / 30.0
}

#[test]
fn a_mark_lands_at_its_moment_in_the_next_clips_and_the_recording() {
    let dir = tempdir().unwrap();
    let ffmpeg = ffmpeg();
    let (mut engine, world) = engine(dir.path(), ffmpeg.clone(), |c| c.buffer_seconds = 60);
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 1);
    assert_eq!(engine.add_event("bookmark", "hotkey", ""), Ok(None), "only the replay is on");
    assert_eq!(engine.status.bookmarks, 0);
    engine.start_recording(None).unwrap();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 3);
    let before = engine.status.buffer_fragments;

    world.bright.store(true, Ordering::SeqCst);
    let at = engine.add_event("bookmark", "hotkey", "").unwrap().unwrap();
    assert_eq!(engine.status.bookmarks, 1);
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments > before);

    for _ in 0..2 {
        let clip = engine.begin_save(None).unwrap().run().unwrap();
        engine.finish_save(true, None);
        assert_eq!(clip.events.len(), 2, "{} s long", clip.duration_secs);
        let marked = clip.events[1].at_ms as f64 / 1000.0;
        let seen = turns_bright_at(&ffmpeg, &clip.file_path);
        assert!((marked - seen).abs() < 0.5, "marked {marked}, seen {seen}");
    }
    let recording = engine.end_recording().unwrap().run().unwrap();
    assert_eq!(recording.events.len(), 1);
    assert_eq!(u128::from(recording.events[0].at_ms), at.as_millis());
    let seen = turns_bright_at(&ffmpeg, &recording.file_path);
    assert!((at.as_secs_f64() - seen).abs() < 0.5, "marked {at:?}, seen {seen}");
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1, "both use one capture");

    engine.add_event("bookmark", "hotkey", "").unwrap();
    engine.restart_replay();
    tick_until(&mut engine, 10, |e| e.status.buffer_fragments >= 1);
    let clip = engine.begin_save(None).unwrap().run().unwrap();
    assert!(clip.events.is_empty(), "a mark from before the replay started over");
    engine.stop_replay();
}

#[test]
fn screenshot_is_the_captured_picture_at_full_size() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    assert_eq!(engine.take_screenshot().err().as_deref(), Some("Replay buffer is not active"));
    engine.start_replay();
    assert_eq!(engine.take_screenshot().err().as_deref(), Some("Waiting for Game to open"));

    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    tick_until(&mut engine, 10, |e| e.take_screenshot().is_ok());
    let path = engine.take_screenshot().unwrap().save().unwrap();
    assert_eq!(path.parent().unwrap(), dir.path().join("Screenshots"));
    let png = image::open(&path).unwrap().to_rgb8();
    assert_eq!(png.dimensions(), (160, 90));
    assert!(png.pixels().all(|p| p.0 == [90, 90, 90]));
    engine.stop_replay();
}

#[test]
fn the_uploader_is_told_about_a_recording() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    let is_recording = Arc::clone(&engine.is_recording);
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    assert!(!is_recording.load(Ordering::SeqCst), "the replay alone doesn't hold uploads up");
    engine.start_recording(None).unwrap();
    assert!(is_recording.load(Ordering::SeqCst));
    drop(engine.end_recording());
    assert!(!is_recording.load(Ordering::SeqCst));
    engine.stop_replay();
}

#[test]
fn elevated_window_target_keeps_hotkey_warning_after_alt_tab_and_clears_when_closed() {
    let dir = tempdir().unwrap();
    let (engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    let mut engine = engine.with_elevation_checks(
        Box::new(|hwnd| hwnd == 1),
        Box::new(|_| true),
    );
    *world.open.lock().unwrap() = Some(window("Marvel Rivals"));
    engine.start_replay();
    assert_eq!(engine.status.elevated_target.as_deref(), Some("Marvel Rivals"));

    // Alt-tabbing to Metal TV (standard user) keeps the warning visible while capturing the game.
    engine.foreground_changed_with_elevation("metal-ui.exe".into(), 100, false);
    assert_eq!(engine.status.elevated_target.as_deref(), Some("Marvel Rivals"));

    // When the elevated window closes, the warning clears.
    *world.open.lock().unwrap() = None;
    world.alive.store(false, Ordering::SeqCst);
    tick_until(&mut engine, 10, |e| e.status.state == CaptureState::Idle);
    assert_eq!(engine.status.elevated_target, None);
}

#[test]
fn elevated_daemon_never_reports_blocked_hotkeys() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    engine.status.daemon_elevated = true;
    let mut engine = engine.with_elevation_checks(
        Box::new(|_| true),
        Box::new(|_| true),
    );
    *world.open.lock().unwrap() = Some(window("Marvel Rivals"));
    engine.start_replay();
    engine.foreground_changed_with_elevation("Marvel-Win64-Shipping.exe".into(), 34832, true);
    assert_eq!(engine.status.elevated_target, None);
    engine.stop_replay();
}

#[test]
fn display_capture_remembers_elevated_game_until_it_exits_but_not_admin_utilities() {
    let dir = tempdir().unwrap();
    let game_alive = Arc::new(AtomicBool::new(true));
    let game_alive_check = Arc::clone(&game_alive);
    let (engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    let mut engine = engine.with_elevation_checks(
        Box::new(|_| false),
        Box::new(move |pid| pid == 42 && game_alive_check.load(Ordering::SeqCst)),
    );
    *world.open.lock().unwrap() = Some(ResolvedSource {
        target: CaptureTarget::PrimaryDisplay,
        label: "Display 1".into(),
        game: None,
    });
    engine.start_replay();
    assert_eq!(engine.status.elevated_target, None);

    // An elevated utility (not a known game) warns only while focused.
    engine.foreground_changed_with_elevation(r"C:\Windows\System32\Taskmgr.exe".into(), 99, true);
    assert_eq!(engine.status.elevated_target.as_deref(), Some("Taskmgr"));
    engine.foreground_changed_with_elevation("metal-ui.exe".into(), 100, false);
    assert_eq!(engine.status.elevated_target, None);

    // An elevated known game keeps the warning after Alt-Tab while its PID is alive.
    engine.foreground_changed_with_elevation("VALORANT-Win64-Shipping.exe".into(), 42, true);
    assert_eq!(engine.status.elevated_target.as_deref(), Some("VALORANT"));
    engine.foreground_changed_with_elevation("metal-ui.exe".into(), 100, false);
    assert_eq!(engine.status.elevated_target.as_deref(), Some("VALORANT"));

    // Once the elevated game exits, the next tick clears the warning.
    game_alive.store(false, Ordering::SeqCst);
    engine.tick();
    assert_eq!(engine.status.elevated_target, None);
    engine.stop_replay();
}

#[test]
fn auto_detect_switches_replay_when_another_game_becomes_active() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |c| {
        c.capture_source = CaptureSource::Auto;
        c.auto_capture_games = true;
    });
    *world.open.lock().unwrap() = Some(ResolvedSource {
        target: CaptureTarget::Window(101),
        label: "Auto • Minecraft".into(),
        game: Some("Minecraft".into()),
    });
    engine.start_replay();
    assert_eq!(engine.status.state, CaptureState::Buffering);
    assert_eq!(
        engine.status.active_source_label.as_deref(),
        Some("Auto • Minecraft")
    );
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);

    // Another game launches or takes foreground while the first window stays open.
    *world.open.lock().unwrap() = Some(ResolvedSource {
        target: CaptureTarget::Window(202),
        label: "Auto • Marvel Rivals".into(),
        game: Some("Marvel Rivals".into()),
    });
    engine.tick();
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 2);
    assert_eq!(
        engine.status.active_source_label.as_deref(),
        Some("Auto • Marvel Rivals")
    );

    // Briefly minimizing the only open game (resolve returns Waiting) keeps the buffer alive.
    *world.open.lock().unwrap() = None;
    engine.tick();
    assert_eq!(engine.status.state, CaptureState::Buffering);
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 2);
    engine.stop_replay();
}

#[test]
fn one_pixel_odd_size_jitter_does_not_restart_replay() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Marvel Rivals"));
    engine.start_replay();
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);

    // Mirrors DWM reporting 1920x1079 vs 1920x1080 even-rounded encoder dims.
    world.size.set(160, 89);
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(3400) {
        engine.tick();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        world.captures_started.load(Ordering::SeqCst),
        1,
        "1px odd rounding difference must not restart and wipe the replay buffer"
    );
    engine.stop_replay();
}

#[test]
fn recording_joins_the_replay_and_leaves_it_running() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |c| c.buffer_seconds = 60);
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 4);

    // Shorter than a fragment, and one after the other.
    for _ in 0..2 {
        engine.start_recording(None).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let clip = engine.end_recording().unwrap().run().unwrap();
        assert!(clip.is_full_recording && clip.tracks.len() == 2);
        let secs = clip.duration_secs;
        assert!((1.5..4.5).contains(&secs), "only what was recorded, got {secs}s");
    }
    assert_eq!(engine.status.state, CaptureState::Buffering);
    let clip = engine.begin_save(None).unwrap().run().unwrap();
    assert!(clip.duration_secs > 6.0, "the replay kept what came before");
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);
    engine.stop_replay();
}

#[test]
fn replay_joins_a_recording_and_can_stop_first() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_recording(None).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(engine.begin_save(None).is_err(), "a recording alone keeps no replay");

    for _ in 0..2 {
        engine.start_replay();
        assert_eq!(engine.current_status().buffer_fragments, 0, "starts empty");
        tick_until(&mut engine, 10, |e| e.status.buffer_fragments >= 1);
        engine.begin_save(None).unwrap().run().unwrap();
        engine.finish_save(true, None);
        engine.stop_replay();
    }
    assert_eq!(engine.status.state, CaptureState::Recording);
    engine.start_replay();

    // The replay stops while the recording is still being closed.
    let recorded = Instant::now();
    let job = engine.end_recording().unwrap();
    engine.stop_replay();
    let clip = job.run().unwrap();
    assert!(clip.duration_secs > 5.0, "got {}s", clip.duration_secs);
    assert!(recorded.elapsed() < Duration::from_secs(8));
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);
}

#[test]
fn new_settings_reach_the_replay_without_touching_the_recording() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    let started = Arc::clone(&world.captures_started);
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    engine.start_recording(None).unwrap();

    // The length of the replay isn't part of the capture.
    engine.config.buffer_seconds = 20;
    engine.restart_replay();
    assert_eq!(started.load(Ordering::SeqCst), 1);

    engine.config.video_bitrate_kbps += 1000;
    engine.restart_replay();
    assert_eq!(started.load(Ordering::SeqCst), 2);
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 3);
    let clip = engine.end_recording().unwrap().run().unwrap();
    assert!(clip.duration_secs > 2.5, "got {}s", clip.duration_secs);

    engine.start_recording(None).unwrap();
    assert_eq!(started.load(Ordering::SeqCst), 2, "the next one shares again");
    drop(engine.end_recording());
    engine.stop_replay();
}

#[test]
fn recording_that_cant_be_written_ends_without_the_replay() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 1);
    engine.start_recording(None).unwrap();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 3);

    // Windows refuses writes to a file that someone else has locked.
    let raw = metal_daemon::recorder::find_unfinished_recordings(dir.path()).pop().unwrap();
    let locked = std::fs::File::options().read(true).write(true).open(&raw).unwrap();
    locked.lock().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let job = loop {
        if let Some(job) = engine.tick() {
            break job;
        }
        assert!(Instant::now() < deadline, "the failure wasn't noticed");
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(locked);
    assert!(job.run().unwrap().duration_secs > 0.9, "what was written is kept");

    assert_eq!(engine.status.state, CaptureState::Buffering);
    engine.begin_save(None).unwrap().run().unwrap();
    assert_eq!(world.captures_started.load(Ordering::SeqCst), 1);
    engine.stop_replay();
}

#[test]
fn recording_is_kept_and_the_replay_returns_when_their_encoder_dies() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    engine.start_recording(None).unwrap();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 3);

    // With what it started, as `ffmpeg.exe` can be a stand-in that starts the real one.
    let pid = world.newest_encoder.load(Ordering::SeqCst).to_string();
    let kill = ["/F", "/T", "/PID", &pid];
    let killed = std::process::Command::new("taskkill").args(kill).output().unwrap();
    assert!(killed.status.success(), "{killed:?}");
    let job = engine.tick().expect("the recording ends");
    assert!(job.run().unwrap().duration_secs > 1.5);
    let started = Arc::clone(&world.captures_started);
    tick_until(&mut engine, 15, |_| started.load(Ordering::SeqCst) == 2);
    assert_eq!(engine.status.state, CaptureState::Buffering);
    engine.stop_replay();
}

#[test]
fn a_clip_and_a_recording_of_the_same_second_get_their_own_files() {
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |_| {});
    *world.open.lock().unwrap() = Some(window("Game"));
    engine.start_replay();
    tick_until(&mut engine, 20, |e| e.current_status().buffer_fragments >= 2);

    let clip = engine.begin_save(None).unwrap();
    engine.start_recording(None).unwrap();
    let another = engine.begin_save(None).unwrap();
    let clip = clip.run().unwrap();
    let another = another.run().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let recording = engine.shut_down().expect("the recording still has to be saved").run().unwrap();
    let mut files = vec![clip.file_path, another.file_path, recording.file_path];
    assert!(files.iter().all(|f| f.exists()));
    files.sort();
    files.dedup();
    assert_eq!(files.len(), 3);

    // Closing has begun, so nothing starts again while that was being saved.
    let captures = world.captures_started.load(Ordering::SeqCst);
    engine.tick();
    assert!(engine.start_recording(None).is_err() && engine.begin_save(None).is_err());
    assert_eq!(world.captures_started.load(Ordering::SeqCst), captures);
}

#[test]
fn a_recovered_recording_keeps_its_date() {
    let dir = tempdir().unwrap();
    let raw = dir.path().join("Game_2026-01-02_03-04-05.recording");
    let ffmpeg = ffmpeg();
    let made = std::process::Command::new(&ffmpeg.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=s=160x90:r=30:d=1"])
        .args(["-c:v", "libx264", "-f", "mp4", "-movflags", "frag_keyframe+empty_moov"])
        .arg(&raw)
        .status();
    assert!(made.unwrap().success());
    let cut_off = std::time::SystemTime::now() - Duration::from_secs(4 * 24 * 3600);
    std::fs::File::options().write(true).open(&raw).unwrap().set_modified(cut_off).unwrap();

    metal_daemon::engine::recover_recordings(vec![raw.clone()], dir.path(), &ffmpeg, 30);
    let clip = FsLibraryStore::saved_details(&raw.with_extension("mp4")).unwrap();
    let off = chrono::DateTime::<chrono::Utc>::from(cut_off) - clip.created_at;
    assert!(off.num_seconds().abs() < 3, "{off}");
}

#[test]
fn a_multi_kill_is_saved_by_itself_while_the_clip_hotkey_still_works() {
    use metal_core::highlights::{AutoClipConfig, Game, GameEvent, Moment};
    let kill = |n| GameEvent { game: Game::Cs2, moment: Moment::Kill(n) };
    let dir = tempdir().unwrap();
    let ffmpeg = ffmpeg();
    let (mut engine, world) = engine(dir.path(), ffmpeg, |c| {
        c.buffer_seconds = 60;
        c.auto_clip = AutoClipConfig { enabled: true, before_secs: 3, after_secs: 2, ..Default::default() };
    });
    *world.open.lock().unwrap() = Some(window("Some Other Game"));
    engine.start_replay();
    engine.game_event(&kill(5));
    engine.stop_replay();
    assert!(engine.take_highlights().is_empty(), "the replay doesn't show that game");

    *world.open.lock().unwrap() = Some(window("Counter-Strike 2"));
    engine.start_replay();
    tick_until(&mut engine, 20, |e| e.status.buffer_fragments >= 6);
    engine.maps.lock().unwrap().set(std::time::Instant::now(), Some("Mirage".into()));
    engine.game_event(&kill(1));
    engine.game_event(&kill(2));
    assert!(engine.take_highlights().is_empty(), "the fight may go on");
    tick_until(&mut engine, 10, |e| e.status.buffer_fragments >= 11);

    // The replay ends, as when the game closes, and the clip is still saved.
    engine.restart_replay();
    let mut jobs = engine.take_highlights();
    assert_eq!(jobs.len(), 1);
    assert!(!engine.is_saving());
    let clip = jobs.pop().unwrap().run().unwrap();
    assert!(clip.title.starts_with("Counter-Strike 2 Double Kill_"), "{}", clip.title);
    assert_eq!((clip.game.as_str(), clip.map.as_str()), ("Counter-Strike 2", "Mirage"));
    assert!((4.0..=8.0).contains(&clip.duration_secs), "{} s long", clip.duration_secs);
    let labels: Vec<&str> = clip.events.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Kill", "Double Kill"]);

    // A recording has everything already, so a kill is only marked there.
    engine.start_recording(None).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    engine.game_event(&kill(3));
    engine.stop_replay();
    assert!(engine.take_highlights().is_empty());
    let recording = engine.end_recording().unwrap().run().unwrap();
    assert_eq!(recording.events.len(), 1);
    assert_eq!(recording.events[0].label, "Triple Kill");
    assert_eq!(recording.map, "Mirage");

    // Another game doesn't say where it's played, whatever Counter-Strike 2 said before.
    *world.open.lock().unwrap() = Some(window("Some Other Game"));
    engine.start_replay();
    tick_until(&mut engine, 20, |e| e.status.buffer_fragments >= 2);
    assert_eq!(engine.begin_save(None).unwrap().run().unwrap().map, "");
}

#[test]
fn kills_are_looked_for_only_in_games_that_do_not_report_them() {
    use metal_core::highlights::AutoClipConfig;
    use metal_core::sight::Sign;
    let dir = tempdir().unwrap();
    let (mut engine, world) = engine(dir.path(), ffmpeg(), |c| c.auto_clip.enabled = true);
    *world.open.lock().unwrap() = Some(window("Some Other Game"));
    engine.start_replay();
    engine.tick();
    assert!(engine.sighting.lock().unwrap().is_none());

    *world.open.lock().unwrap() = Some(window("Marvel Rivals"));
    engine.restart_replay();
    tick_until(&mut engine, 15, |e| e.status.buffer_fragments >= 1);
    let sighting = engine.sighting.lock().unwrap().clone().unwrap();
    let glimpse = sighting.eyes.look(Sign::RivalsBanner).unwrap();
    let area = Sign::RivalsBanner.area((160, 90));
    assert_eq!((glimpse.width, glimpse.screen_height), (area.width, 90));
    assert_eq!(glimpse.bgra.len(), area.width * area.height * 4);

    engine.config.auto_clip.games.rivals.on = false;
    engine.tick();
    assert!(engine.sighting.lock().unwrap().is_none());
    engine.config.auto_clip = AutoClipConfig { enabled: false, ..Default::default() };
    engine.tick();
    assert!(engine.sighting.lock().unwrap().is_none());
    engine.stop_replay();
}
