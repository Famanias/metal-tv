//! Draws a pretend webcam onto a pretend screen, so no real camera is ever opened.

use metal_core::sounds::{SoundSettings, SoundStyle};
use metal_core::config::AppConfig;
use metal_core::models::{CaptureStatus, EncoderKind, ResolutionPreset, WebcamStatus};
use metal_core::traits::CaptureBackend;
use metal_core::webcam::WebcamSpot;
use metal_daemon::camera::{Camera, Picture};
use metal_daemon::engine::Engine;
use metal_daemon::recorder::CaptureSession;
use metal_daemon::targets::{Resolution, ResolvedSource};
use metal_daemon::webcam::{Webcam, WithWebcam};
use metal_daemon::wgc::{CaptureTarget, SourceSize};
use metal_ffmpeg::discovery::discover_ffmpeg;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SCREEN: (u32, u32) = (320, 180);
const CAM: (u32, u32) = (64, 48);
const FACE: [u8; 4] = [1, 2, 250, 255];

/// The pretend camera, seen from outside.
#[derive(Default)]
struct Desk {
    opened: AtomicUsize,
    open_now: AtomicUsize,
    /// Two were open at the same time.
    clashed: AtomicBool,
    unplugged: AtomicBool,
    stalled: AtomicBool,
    pictures: AtomicUsize,
    last_id: Mutex<Option<String>>,
}

struct PretendCamera(Arc<Desk>);

impl Camera for PretendCamera {
    fn next_picture(&mut self) -> Result<Picture, String> {
        std::thread::sleep(Duration::from_millis(5));
        while self.0.stalled.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if self.0.unplugged.load(SeqCst) {
            return Err("Unplugged".into());
        }
        self.0.pictures.fetch_add(1, SeqCst);
        let bgra = FACE.repeat((CAM.0 * CAM.1) as usize);
        Ok(Picture { width: CAM.0, height: CAM.1, bgra })
    }
}

impl Drop for PretendCamera {
    fn drop(&mut self) {
        self.0.open_now.fetch_sub(1, SeqCst);
    }
}

struct Screen;

fn bare() -> Vec<u8> {
    (0..SCREEN.0 * SCREEN.1).flat_map(|i| [(i % 199) as u8, 90, 20, 255]).collect()
}

impl CaptureBackend for Screen {
    fn width(&self) -> u32 {
        SCREEN.0
    }
    fn height(&self) -> u32 {
        SCREEN.1
    }
    fn fps(&self) -> u32 {
        30
    }
    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        std::thread::sleep(Duration::from_millis(10));
        *out = bare();
        true
    }
}

fn webcam(change: impl FnOnce(&mut AppConfig)) -> (Arc<Webcam>, Arc<Desk>, AppConfig) {
    let mut config = AppConfig { webcam_enabled: true, toast_enabled: false, sounds: SoundSettings { style: SoundStyle::Off, ..Default::default() }, ..AppConfig::default() };
    change(&mut config);
    let desk = Arc::new(Desk::default());
    let seen = Arc::clone(&desk);
    let open = move |id: Option<&str>| {
        *seen.last_id.lock().unwrap() = id.map(str::to_string);
        seen.opened.fetch_add(1, SeqCst);
        if seen.unplugged.load(SeqCst) {
            return Err("No camera found".to_string());
        }
        if seen.open_now.fetch_add(1, SeqCst) > 0 {
            seen.clashed.store(true, SeqCst);
        }
        Ok(Box::new(PretendCamera(Arc::clone(&seen))) as Box<dyn Camera>)
    };
    (Webcam::new(&config, Box::new(open)), desk, config)
}

fn capture(webcam: &Arc<Webcam>) -> WithWebcam<Screen> {
    WithWebcam::new(Screen, Arc::clone(webcam))
}

fn frame(video: &mut WithWebcam<Screen>) -> Vec<u8> {
    let mut out = Vec::new();
    assert!(video.next_bgra_frame(&mut out));
    out
}

/// The bare screen with the webcam at `spot`.
fn with_face(spot: WebcamSpot) -> Vec<u8> {
    let (left, top, width, height) = spot.place(SCREEN, CAM);
    let mut picture = bare();
    for y in top..top + height {
        for x in left..left + width {
            picture[((y * SCREEN.0 + x) * 4) as usize..][..4].copy_from_slice(&FACE);
        }
    }
    picture
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn draws_the_webcam_where_it_belongs_and_changes_nothing_else() {
    let (webcam, desk, mut config) = webcam(|_| {});
    let mut video = capture(&webcam);
    wait_for("the webcam", || frame(&mut video) == with_face(config.webcam_spot));
    assert_eq!(webcam.status(), WebcamStatus::On);

    // Sizes that don't divide evenly mustn't leave a black edge.
    for i in 0..=20 {
        let part = i as f32 / 20.0;
        config.webcam_spot = WebcamSpot { x: part, y: 1.0 - part, width: 0.1 + part / 2.0 };
        webcam.configure(&config);
        assert!(frame(&mut video) == with_face(config.webcam_spot), "{:?}", config.webcam_spot);
    }
    assert_eq!(desk.opened.load(SeqCst), 1, "moving it doesn't reopen the camera");
}

#[test]
fn never_opens_the_camera_while_off_paused_or_not_capturing() {
    let (webcam, desk, mut config) = webcam(|c| c.webcam_enabled = false);
    assert_eq!(webcam.toggle_pause(), None);
    let mut video = capture(&webcam);
    for _ in 0..5 {
        assert!(frame(&mut video) == bare());
    }
    assert_eq!(webcam.status(), WebcamStatus::Off);
    drop(video);

    config.webcam_enabled = true;
    webcam.configure(&config);
    assert_eq!(webcam.status(), WebcamStatus::Off, "nothing is captured");
    assert_eq!(webcam.toggle_pause(), Some(false));
    let mut video = capture(&webcam);
    for _ in 0..5 {
        assert!(frame(&mut video) == bare());
    }
    assert_eq!(webcam.status(), WebcamStatus::Paused);
    assert_eq!(desk.opened.load(SeqCst), 0);

    // Switching it on in Settings ends the pause.
    config.webcam_enabled = false;
    webcam.configure(&config);
    config.webcam_enabled = true;
    webcam.configure(&config);
    wait_for("the webcam", || frame(&mut video) != bare());
}

#[test]
fn captures_share_one_camera_and_a_restart_keeps_it_open() {
    let (webcam, desk, _) = webcam(|_| {});
    let (mut replay, mut recording) = (capture(&webcam), capture(&webcam));
    wait_for("both", || frame(&mut replay) != bare() && frame(&mut recording) != bare());
    drop(recording);

    drop(replay);
    let mut replay = capture(&webcam);
    let seen = desk.pictures.load(SeqCst);
    wait_for("newer pictures", || desk.pictures.load(SeqCst) > seen + 2);
    assert!(frame(&mut replay) != bare());
    assert_eq!(desk.opened.load(SeqCst), 1);

    drop(replay);
    wait_for("the camera to close", || desk.open_now.load(SeqCst) == 0);
}

#[test]
fn turning_off_closes_the_camera_and_forgets_the_picture() {
    let (webcam, desk, mut config) = webcam(|_| {});
    let mut video = capture(&webcam);
    wait_for("the webcam", || frame(&mut video) != bare());

    assert_eq!(webcam.toggle_pause(), Some(false));
    assert!(frame(&mut video) == bare());
    wait_for("the camera to close", || desk.open_now.load(SeqCst) == 0);

    for _ in 0..51 {
        webcam.toggle_pause();
        std::thread::sleep(Duration::from_millis(1));
    }
    wait_for("the webcam", || frame(&mut video) != bare());

    config.webcam_device_id = Some("other".into());
    webcam.configure(&config);
    wait_for("the other camera", || frame(&mut video) != bare());
    assert_eq!(desk.last_id.lock().unwrap().as_deref(), Some("other"));

    config.webcam_enabled = false;
    webcam.configure(&config);
    assert!(frame(&mut video) == bare());
    wait_for("the camera to close", || desk.open_now.load(SeqCst) == 0);
    assert!(!desk.clashed.load(SeqCst), "two were open at once");
}

#[test]
fn capture_goes_on_without_a_camera_and_gets_it_back() {
    let (webcam, desk, _) = webcam(|_| {});
    let mut video = capture(&webcam);
    wait_for("the webcam", || frame(&mut video) != bare());

    desk.unplugged.store(true, SeqCst);
    wait_for("the reason", || webcam.status() == WebcamStatus::Problem("Unplugged".into()));
    assert!(frame(&mut video) == bare());
    wait_for("another try", || {
        frame(&mut video);
        webcam.status() == WebcamStatus::Problem("No camera found".into())
    });

    desk.unplugged.store(false, SeqCst);
    wait_for("the webcam to return", || frame(&mut video) != bare());
}

#[test]
fn a_stalled_camera_leaves_no_frozen_face_and_cannot_hold_up_shutdown() {
    let (webcam, desk, _) = webcam(|_| {});
    let mut video = capture(&webcam);
    wait_for("the webcam", || frame(&mut video) != bare());

    desk.stalled.store(true, SeqCst);
    wait_for("the face to go", || frame(&mut video) == bare());
    assert!(matches!(webcam.status(), WebcamStatus::Problem(_)));

    // Returns although the camera never answers.
    webcam.shut_down();
    assert_eq!(desk.open_now.load(SeqCst), 1);

    desk.stalled.store(false, SeqCst);
    wait_for("the camera to close", || desk.open_now.load(SeqCst) == 0);
    let _another = capture(&webcam);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(desk.opened.load(SeqCst), 1, "it stays closed after shutdown");
}

#[test]
fn screenshots_leave_the_webcam_out_until_told_otherwise() {
    let (webcam, desk, mut config) = webcam(|_| {});
    let mut engine = Engine::with_capture(
        config.clone(),
        CaptureStatus::default(),
        Some(discover_ffmpeg().expect("ffmpeg.exe required")),
        Box::new(|_, _| {
            Resolution::Ready(ResolvedSource {
                target: CaptureTarget::Window(1),
                label: "Game window".into(),
                game: Some("Game".into()),
            })
        }),
        Box::new(|engine, _, _| {
            let session = CaptureSession::start(
                engine.ffmpeg.as_ref().unwrap(),
                Box::new(WithWebcam::new(Screen, Arc::clone(&engine.webcam))),
                Vec::new(),
                EncoderKind::CpuX264,
                ResolutionPreset::Native,
                800,
            )
            .map_err(|e| e.to_string())?;
            Ok((session, SourceSize::default()))
        }),
    );
    engine.webcam = webcam;
    assert_eq!(engine.current_status().webcam, WebcamStatus::Off);
    engine.start_replay();
    let shot = |engine: &mut Engine| engine.take_screenshot().ok().map(|s| s.frame.bgra.to_vec());

    wait_for("a screenshot", || shot(&mut engine).is_some());
    wait_for("the webcam", || engine.current_status().webcam == WebcamStatus::On);
    for _ in 0..20 {
        assert!(shot(&mut engine).unwrap() == bare());
        std::thread::sleep(Duration::from_millis(7));
    }

    config.webcam_in_screenshots = true;
    engine.webcam.configure(&config);
    wait_for("the webcam in it", || shot(&mut engine).unwrap() == with_face(config.webcam_spot));

    config.webcam_in_screenshots = false;
    engine.webcam.configure(&config);
    wait_for("it to be gone", || shot(&mut engine).unwrap() == bare());
    assert_eq!(engine.current_status().webcam, WebcamStatus::On);
    assert_eq!(desk.opened.load(SeqCst), 1);

    engine.stop_replay();
    assert_eq!(engine.current_status().webcam, WebcamStatus::Off);
}
