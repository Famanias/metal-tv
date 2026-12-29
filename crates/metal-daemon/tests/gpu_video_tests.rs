//! Video that's encoded before FFmpeg gets it. The parts that need an NVIDIA card say when they're
//! skipped.

use metal_core::config::AppConfig;
use metal_core::models::{EncoderKind, ResolutionPreset, TrackKind};
use metal_core::traits::{AudioBackend, CaptureBackend};
use metal_daemon::camera::{Camera, Picture};
use metal_daemon::gpu_video::GpuCapture;
use metal_daemon::recorder::{
    finalize_recording, recording_work_path, CaptureSession, EncodedVideo,
};
use metal_daemon::webcam::{Webcam, WithWebcam};
use metal_daemon::wgc::{CaptureTarget, WgcCapture};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use std::collections::VecDeque;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The windows would cover each other.
static SCREEN: Mutex<()> = Mutex::new(());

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

fn quiet() -> Vec<(TrackKind, Box<dyn AudioBackend>)> {
    vec![(TrackKind::Game, Box::new(Quiet))]
}

fn probe(paths: &FfmpegPaths, file: &Path, show: &str) -> String {
    let out = Command::new(paths.ffprobe.as_ref().expect("ffprobe.exe required"))
        .args(["-v", "error", "-select_streams", "v:0", "-count_frames", "-show_entries", show])
        .args(["-of", "csv=p=0"])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// One second into the video, as RGB.
fn picture(paths: &FfmpegPaths, file: &Path) -> Vec<u8> {
    let out = Command::new(&paths.ffmpeg)
        .args(["-v", "error", "-ss", "1", "-i"])
        .arg(file)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    out.stdout
}

fn assert_colour(rgb: &[u8], width: usize, (x, y): (usize, usize), expected: [u8; 3]) {
    let got = &rgb[(y * width + x) * 3..][..3];
    let close = got.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 10);
    assert!(close, "{got:?} instead of {expected:?} at {x},{y}");
}

/// H.264 that was made beforehand, 30 frames a second. Two of them come too late.
struct Prepared {
    frames: VecDeque<Vec<u8>>,
    encoding: VecDeque<Vec<u8>>,
    count: u32,
}

impl EncodedVideo for Prepared {
    fn size(&self) -> (u32, u32) {
        (320, 180)
    }
    fn fps(&self) -> u32 {
        30
    }
    fn next_frame(&mut self) -> Result<Option<bool>, String> {
        let Some(frame) = self.frames.pop_front() else {
            return Ok(None);
        };
        std::thread::sleep(Duration::from_millis(33));
        self.encoding.push_back(frame);
        self.count += 1;
        Ok(Some(matches!(self.count, 40 | 41)))
    }
    fn take_encoded(&mut self) -> Option<Vec<u8>> {
        // An encoder is always a few frames behind.
        (self.encoding.len() > 3 || self.frames.is_empty()).then(|| self.encoding.pop_front())?
    }
    fn finish(&mut self) {}
    fn screenshot(&mut self) -> Option<Vec<u8>> {
        Some(vec![7; 320 * 180 * 4])
    }
}

#[test]
fn encoded_video_is_packed_with_every_frame_and_the_right_times() {
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();
    let made = Command::new(&paths.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=4"])
        .args(["-c:v", "libx264", "-bf", "0", "-g", "30", "-tune", "zerolatency"])
        .args(["-x264-params", "aud=1", "-pix_fmt", "yuv420p", "-f", "h264", "-"])
        .output()
        .unwrap();
    // Each frame starts with a delimiter.
    let marks: Vec<usize> =
        (0..made.stdout.len() - 5).filter(|&i| made.stdout[i..i + 5] == [0, 0, 0, 1, 9]).collect();
    assert_eq!(marks.len(), 120);
    let ends = marks.iter().skip(1).copied().chain([made.stdout.len()]);
    let frames = marks.iter().zip(ends).map(|(&a, b)| made.stdout[a..b].to_vec()).collect();

    let dest = dir.path().join("packed.mp4");
    let raw = recording_work_path(&dest);
    let video = Prepared { frames, encoding: VecDeque::new(), count: 0 };
    let session = CaptureSession::start_encoded(&paths, Box::new(video), quiet()).unwrap();
    session.start_replay(30);
    let file = session.record_to(&raw).unwrap();
    // FFmpeg can take longer to start than a screenshot waits.
    let shot = (0..15).find_map(|_| session.latest_frame()).expect("a screenshot");
    assert_eq!((shot.width, shot.height, shot.bgra.len()), (320, 180, 320 * 180 * 4));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut fragments = 0;
    while !session.source_closed() && Instant::now() < deadline {
        fragments = session.fragment_count();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(session.source_closed());
    assert!(fragments >= 2, "a replay has to fill up while the video goes on: {fragments}");
    assert!(session.latest_frame().is_none(), "nobody answers anymore");
    session.finish();
    let (counts, written) = file.close();
    written.unwrap();
    finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap();

    assert_eq!(counts.to_string(), "120 written, 2 dropped, 2 repeated");
    let about = probe(&paths, &dest, "stream=width,height,color_space,nb_read_frames");
    assert_eq!(about, "320,180,bt709,120");
    let times = probe(&paths, &dest, "packet=pts_time");
    let times: Vec<f64> =
        times.lines().filter_map(|l| l.trim_end_matches(',').parse().ok()).collect();
    let length = times.last().unwrap() - times[0];
    assert!((length - 119.0 / 30.0).abs() < 0.05, "{length} s");
    assert!(times.windows(2).all(|t| t[1] > t[0]), "out of order");
}

struct Pink;

impl Camera for Pink {
    fn next_picture(&mut self) -> Result<Picture, String> {
        std::thread::sleep(Duration::from_millis(33));
        let bgra = [255, 0, 255, 255].repeat(160 * 90);
        Ok(Picture { width: 160, height: 90, bgra })
    }
}

fn webcam(on: bool) -> Arc<Webcam> {
    let config = AppConfig { webcam_enabled: on, ..AppConfig::default() };
    Webcam::new(&config, Box::new(|_| Ok(Box::new(Pink))))
}

/// A window without a frame, on its own thread, which `draw` fills over and over.
struct TestWindow {
    hwnd: isize,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TestWindow {
    fn open(size: (i32, i32), draw: impl FnMut(HWND) + Send + 'static) -> Self {
        let mut draw = draw;
        // Or Windows would enlarge the window along with everything else.
        let _ = unsafe { SetProcessDPIAware() };
        let stop = Arc::new(AtomicBool::new(false));
        let shown = Arc::new(AtomicIsize::new(0));
        let (stopped, handle) = (Arc::clone(&stop), Arc::clone(&shown));
        let thread = std::thread::spawn(move || unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Metal TV test"),
                WS_POPUP,
                0,
                0,
                size.0,
                size.1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            draw(hwnd);
            handle.store(hwnd.0 as isize, Ordering::SeqCst);
            let mut msg = MSG::default();
            while !stopped.load(Ordering::Relaxed) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                draw(hwnd);
            }
            drop(draw);
            let _ = DestroyWindow(hwnd);
        });
        while shown.load(Ordering::SeqCst) == 0 && !thread.is_finished() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let hwnd = shown.load(Ordering::SeqCst);
        assert_ne!(hwnd, 0, "no window");
        Self { hwnd, stop, thread: Some(thread) }
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        self.close();
    }
}

const RED: [u8; 3] = [200, 30, 30];
const GREEN: [u8; 3] = [30, 180, 60];
const BLUE: [u8; 3] = [40, 60, 210];
const GREY: [u8; 3] = [128, 128, 128];

/// Red, green, blue and grey quarters.
fn quarters((width, height): (i32, i32)) -> impl FnMut(HWND) + Send {
    move |hwnd| unsafe {
        let dc = GetDC(hwnd);
        for (i, c) in [RED, GREEN, BLUE, GREY].into_iter().enumerate() {
            let (left, top) = (i as i32 % 2 * width / 2, i as i32 / 2 * height / 2);
            let part = RECT { left, top, right: left + width / 2, bottom: top + height / 2 };
            let brush = CreateSolidBrush(COLORREF(u32::from_le_bytes([c[0], c[1], c[2], 0])));
            FillRect(dc, &part, brush);
            let _ = DeleteObject(brush);
        }
        ReleaseDC(hwnd, dc);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn open_gpu(
    window: &TestWindow,
    resolution: ResolutionPreset,
    webcam: Arc<Webcam>,
) -> Option<GpuCapture> {
    let target = CaptureTarget::Window(window.hwnd);
    GpuCapture::open(target, 60, EncoderKind::Nvenc, resolution, 14_000, webcam)
        .inspect_err(|why| println!("SKIPPED: no encoding on the graphics card ({why})"))
        .ok()
}

#[test]
fn frames_encoded_on_the_card_look_right() {
    let _screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let dir = tempdir().unwrap();
    for (resolution, size, with_webcam) in [
        (ResolutionPreset::Native, (1280, 720), false),
        (ResolutionPreset::P720, (1920, 1080), true),
    ] {
        let mut window = TestWindow::open(size, quarters(size));
        let Some(video) = open_gpu(&window, resolution, webcam(with_webcam)) else {
            return;
        };
        let dest = dir.path().join(format!("{}.mp4", size.1));
        let raw = recording_work_path(&dest);
        let session = CaptureSession::start_encoded(&paths, Box::new(video), quiet()).unwrap();
        session.start_replay(30);
        let file = session.record_to(&raw).unwrap();
        std::thread::sleep(Duration::from_secs(4));

        let shot = session.latest_frame().expect("a screenshot");
        assert_eq!((shot.width, shot.height), (size.0 as u32, size.1 as u32));
        let rgb: Vec<u8> = shot.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        let (w, h) = (size.0 as usize, size.1 as usize);
        // In eighths. The webcam covers the corner of the grey part.
        let spots = [((1, 1), RED), ((5, 1), GREEN), ((1, 5), BLUE), ((5, 5), GREY)];
        for ((x, y), colour) in spots {
            assert_colour(&rgb, w, (x * w / 8, y * h / 8), colour);
        }
        assert!(!rgb.chunks_exact(3).any(|p| p == [255, 0, 255]), "the webcam is in a screenshot");
        assert!(session.fragment_count() >= 2, "{} fragments", session.fragment_count());

        // The window closes, which ends the video.
        window.close();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !session.source_closed() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(session.source_closed());
        session.finish();
        let (counts, written) = file.close();
        written.unwrap();
        finalize_recording(&paths.ffmpeg, &raw, &dest).unwrap();

        let height = resolution.target_height().unwrap_or(720).min(size.1 as u32) as usize;
        let width = height * 16 / 9;
        let about = probe(&paths, &dest, "stream=width,height,color_space,nb_read_frames");
        println!("{size:?} to {about}: {counts}");
        assert_eq!(about, format!("{width},{height},bt709,{}", counts.written));
        assert!(counts.written >= 200, "{counts}");
        let rgb = picture(&paths, &dest);
        for ((x, y), colour) in spots {
            assert_colour(&rgb, width, (x * width / 8, y * height / 8), colour);
        }
        let pink = rgb
            .chunks_exact(3)
            .filter(|p| p[0].abs_diff(255) < 12 && p[1] < 12 && p[2].abs_diff(255) < 12)
            .count();
        assert_eq!(pink > width * height / 100, with_webcam, "{pink} pink pixels");
    }
}

/// Draws as fast as it can, like a game without a frame rate limit, and counts what it finishes.
struct Game {
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain1,
    textures: [ID3D11Texture2D; 2],
    copies: u32,
    done: Arc<AtomicU32>,
}

unsafe impl Send for Game {}

impl Game {
    fn new(hwnd: HWND, (width, height): (u32, u32), copies: u32, done: Arc<AtomicU32>) -> Self {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
            let (device, context): (ID3D11Device, ID3D11DeviceContext) =
                (device.unwrap(), context.unwrap());
            let about = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32,
                ..Default::default()
            };
            let factory: IDXGIFactory2 = CreateDXGIFactory1().unwrap();
            let chain = factory.CreateSwapChainForHwnd(&device, hwnd, &about, None, None).unwrap();
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let textures = std::array::from_fn(|_| {
                let mut texture = None;
                device.CreateTexture2D(&desc, None, Some(&mut texture)).unwrap();
                texture.unwrap()
            });
            Self { context, chain, textures, copies, done }
        }
    }

    fn draw(&self) {
        unsafe {
            let [a, b] = &self.textures;
            for i in 0..self.copies {
                let (to, from) = if i % 2 == 0 { (a, b) } else { (b, a) };
                self.context.CopyResource(to, from);
            }
            let back: ID3D11Texture2D = self.chain.GetBuffer(0).unwrap();
            self.context.CopyResource(&back, a);
            let _ = self.chain.Present(0, DXGI_PRESENT_ALLOW_TEARING);
        }
        self.done.fetch_add(1, Ordering::Relaxed);
    }
}

/// What capturing costs a program that keeps the graphics card busy. Not what it costs a real game.
/// `cargo test --release -p metal-daemon --test gpu_video_tests -- --ignored --nocapture`
#[test]
#[ignore = "covers the screen for a minute"]
fn measure() {
    let _screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let paths = discover_ffmpeg().expect("ffmpeg.exe required");
    let _ = unsafe { SetProcessDPIAware() };
    let screen = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let size = (screen.0 as u32, screen.1 as u32);
    let done = Arc::new(AtomicU32::new(0));
    let rate = |secs: u64| {
        let (before, began) = (done.load(Ordering::Relaxed), Instant::now());
        std::thread::sleep(Duration::from_secs(secs));
        f64::from(done.load(Ordering::Relaxed) - before) / began.elapsed().as_secs_f64()
    };
    let open = |copies: u32| {
        let done = Arc::clone(&done);
        let mut game = None;
        TestWindow::open(screen, move |hwnd| {
            game.get_or_insert_with(|| Game::new(hwnd, size, copies, Arc::clone(&done))).draw();
        })
    };
    // As much work as gives about 130 frames a second.
    let mut copies = 200;
    for _ in 0..3 {
        let window = open(copies);
        std::thread::sleep(Duration::from_millis(500));
        copies = (f64::from(copies) * rate(1) / 130.0).clamp(1.0, 20_000.0) as u32;
        drop(window);
    }
    println!("{}x{}, {copies} copies per frame", size.0, size.1);
    let window = open(copies);
    std::thread::sleep(Duration::from_secs(1));
    let target = CaptureTarget::Window(window.hwnd);
    for round in 1..=3 {
        for way in ["off", "through memory", "on the card"] {
            let session = match way {
                "off" => None,
                "through memory" => {
                    let video = WgcCapture::for_target(target, 60).unwrap();
                    let video: Box<dyn CaptureBackend> =
                        Box::new(WithWebcam::new(video, webcam(false)));
                    let (encoder, native) = (EncoderKind::Nvenc, ResolutionPreset::Native);
                    let session =
                        CaptureSession::start(&paths, video, quiet(), encoder, native, 14_000);
                    Some(session.unwrap())
                }
                _ => {
                    let Some(video) = open_gpu(&window, ResolutionPreset::Native, webcam(false))
                    else {
                        return;
                    };
                    let session = CaptureSession::start_encoded(&paths, Box::new(video), quiet());
                    Some(session.unwrap())
                }
            };
            if let Some(session) = &session {
                session.start_replay(30);
            }
            std::thread::sleep(Duration::from_millis(1500));
            let fps = rate(5);
            let fragments = session.as_ref().map_or(0, CaptureSession::fragment_count);
            println!("round {round}, {way}: {fps:.1} fps, {fragments} fragments");
            if let Some(session) = session {
                session.stop();
            }
        }
    }
}
