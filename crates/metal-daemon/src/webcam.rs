//! Draws the webcam onto what's being captured.

use crate::camera::{Camera, Picture};
use crate::wgc::fit_bgra;
use metal_core::config::AppConfig;
use metal_core::models::WebcamStatus;
use metal_core::traits::{CaptureBackend, Patch};
use metal_core::webcam::WebcamSpot;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long the camera stays open without a capture, so restarting the replay doesn't reopen it.
const LINGER: Duration = Duration::from_secs(1);
const RETRY_DELAY: Duration = Duration::from_secs(3);
/// A camera that stalls must not leave a frozen face in the video.
const TOO_OLD: Duration = Duration::from_secs(2);
/// Longest that shutting down waits for the camera to close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

pub type OpenCamera = Box<dyn Fn(Option<&str>) -> Result<Box<dyn Camera>, String> + Send + Sync>;

/// Webcam settings and state shared by every running capture, so they use one camera together and
/// changing a setting doesn't restart the replay buffer.
pub struct Webcam {
    open: OpenCamera,
    // Never held while waiting for the camera: every captured frame takes it.
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    enabled: bool,
    device_id: Option<String>,
    spot: WebcamSpot,
    in_screenshots: bool,
    paused: bool,
    shut_down: bool,
    sessions: usize,
    /// When the last session ended.
    idle_since: Option<Instant>,
    /// The camera's thread exists.
    running: bool,
    /// Goes up when the camera has to be closed, even if it's wanted again right after.
    turn: u64,
    newest: Option<(Arc<Picture>, Instant)>,
    /// What the camera's thread last reported.
    camera: WebcamStatus,
}

impl State {
    fn is_on(&self) -> bool {
        self.enabled && !self.paused && !self.shut_down
    }

    fn lingers(&self) -> bool {
        self.sessions > 0 || self.idle_since.is_some_and(|at| at.elapsed() < LINGER)
    }
}

impl Webcam {
    pub fn new(config: &AppConfig, open: OpenCamera) -> Arc<Self> {
        let webcam = Arc::new(Self {
            open,
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        webcam.configure(config);
        webcam
    }

    pub fn configure(self: &Arc<Self>, config: &AppConfig) {
        let id = config.webcam_device_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let mut st = self.state.lock().unwrap();
        st.spot = config.webcam_spot;
        st.in_screenshots = config.webcam_in_screenshots;
        if st.enabled != config.webcam_enabled || st.device_id.as_deref() != id {
            if !st.enabled {
                st.paused = false;
            }
            st.enabled = config.webcam_enabled;
            st.device_id = id.map(str::to_string);
            self.start_over(&mut st);
        }
    }

    /// Turns the webcam off or back on until it's switched on in Settings again. Returns whether
    /// it's on now, or `None` if it's off in Settings.
    pub fn toggle_pause(self: &Arc<Self>) -> Option<bool> {
        let mut st = self.state.lock().unwrap();
        if !st.enabled {
            return None;
        }
        st.paused = !st.paused;
        self.start_over(&mut st);
        Some(!st.paused)
    }

    pub fn status(&self) -> WebcamStatus {
        let st = self.state.lock().unwrap();
        if !st.enabled || st.shut_down || st.sessions == 0 {
            return WebcamStatus::Off;
        }
        if st.paused {
            return WebcamStatus::Paused;
        }
        match &st.newest {
            Some((_, taken)) if taken.elapsed() >= TOO_OLD => {
                WebcamStatus::Problem("The camera stopped sending pictures".into())
            }
            _ => st.camera.clone(),
        }
    }

    /// Closes the camera for good. Gives up waiting if the camera doesn't respond.
    pub fn shut_down(self: &Arc<Self>) {
        let mut st = self.state.lock().unwrap();
        st.shut_down = true;
        self.start_over(&mut st);
        let _ = self.changed.wait_timeout_while(st, CLOSE_TIMEOUT, |st| st.running);
    }

    /// Closes the camera, and opens it again if it's still wanted.
    fn start_over(self: &Arc<Self>, st: &mut State) {
        st.turn += 1;
        st.newest = None;
        st.camera = WebcamStatus::Starting;
        self.changed.notify_all();
        self.start_if_wanted(st);
    }

    fn start_if_wanted(self: &Arc<Self>, st: &mut State) {
        if st.running || !st.is_on() || st.sessions == 0 {
            return;
        }
        st.running = true;
        st.camera = WebcamStatus::Starting;
        let webcam = Arc::clone(self);
        std::thread::spawn(move || webcam.run());
    }

    /// The camera's thread. There's never more than one, so two can't fight over the camera.
    fn run(&self) {
        loop {
            let (turn, id) = {
                let mut st = self.state.lock().unwrap();
                if !st.is_on() || st.sessions == 0 {
                    st.newest = None;
                    st.running = false;
                    self.changed.notify_all();
                    return;
                }
                (st.turn, st.device_id.clone())
            };
            let problem = match (self.open)(id.as_deref()) {
                Ok(camera) => self.read(camera, turn),
                Err(e) => Some(e),
            };
            let Some(problem) = problem.map(WebcamStatus::Problem) else {
                continue;
            };
            let mut st = self.state.lock().unwrap();
            if st.turn != turn {
                continue;
            }
            // Not on every try, or an unplugged camera fills the log.
            if st.camera != problem {
                tracing::warn!("Webcam: {problem:?}");
            }
            st.newest = None;
            st.camera = problem;
            let _ = self.changed.wait_timeout_while(st, RETRY_DELAY, |st| st.turn == turn);
        }
    }

    /// Keeps the newest picture until the camera isn't wanted anymore, or fails and says why.
    ///
    /// shortcut: a read can't be interrupted, so the camera closes after its next picture. One
    /// that hangs stays open until its driver answers; its pictures are never used.
    fn read(&self, mut camera: Box<dyn Camera>, turn: u64) -> Option<String> {
        loop {
            let got = camera.next_picture();
            let mut st = self.state.lock().unwrap();
            if st.turn != turn || !st.lingers() {
                return None;
            }
            let picture = match got {
                Ok(picture) => picture,
                Err(e) => return Some(e),
            };
            let size = picture.width as usize * picture.height as usize * 4;
            if size == 0 || picture.bgra.len() != size {
                return Some("The camera sent a broken picture".into());
            }
            let old = st.newest.replace((Arc::new(picture), Instant::now()));
            st.camera = WebcamStatus::On;
            drop(st);
            drop(old);
        }
    }
}

/// The webcam at the size it's drawn.
pub(crate) struct Scaled {
    taken: Instant,
    /// Left, top, width and height.
    pub(crate) place: (u32, u32, u32, u32),
    /// One pixel larger than `place` on every side.
    bgra: Vec<u8>,
}

impl Scaled {
    /// The pixels from the first one that's drawn, and the bytes from one row to the next.
    pub(crate) fn pixels(&self) -> (&[u8], usize) {
        let pitch = (self.place.2 as usize + 2) * 4;
        (&self.bgra[pitch + 4..], pitch)
    }
}

/// One capture's use of the webcam. The camera is open while there's any.
pub(crate) struct Overlay {
    webcam: Arc<Webcam>,
    scaled: Option<Scaled>,
    pub(crate) in_screenshots: bool,
}

impl Overlay {
    pub(crate) fn new(webcam: Arc<Webcam>) -> Self {
        let mut st = webcam.state.lock().unwrap();
        st.sessions += 1;
        webcam.start_if_wanted(&mut st);
        drop(st);
        Self { webcam, scaled: None, in_screenshots: false }
    }

    /// What to draw onto a frame of this size now, if anything.
    pub(crate) fn next(&mut self, frame: (u32, u32)) -> Option<&Scaled> {
        let (newest, spot) = {
            let st = self.webcam.state.lock().unwrap();
            self.in_screenshots = st.in_screenshots;
            (st.newest.clone(), st.spot)
        };
        let Some((picture, taken)) = newest.filter(|(_, taken)| taken.elapsed() < TOO_OLD) else {
            self.scaled = None;
            return None;
        };
        let cam = (picture.width, picture.height);
        let place = spot.place(frame, cam);
        // `fit_bgra` can leave a black line at an edge when the shape doesn't divide evenly, so
        // the outermost pixels are cut off.
        let scaled = match self.scaled.take() {
            Some(s) if s.taken == taken && s.place == place => s,
            old => {
                let mut bgra = old.map_or_else(Vec::new, |s| s.bgra);
                let size = (place.2 as usize + 2, place.3 as usize + 2);
                bgra.resize(size.0 * size.1 * 4, 0);
                let cam = (cam.0 as usize, cam.1 as usize);
                fit_bgra(&picture.bgra, cam.0 * 4, cam, &mut bgra, size);
                Scaled { taken, place, bgra }
            }
        };
        Some(self.scaled.insert(scaled))
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // The camera's thread notices by itself, with its next picture.
        let mut st = self.webcam.state.lock().unwrap();
        st.sessions -= 1;
        st.idle_since = Some(Instant::now());
    }
}

/// A video source with the webcam drawn onto it.
pub struct WithWebcam<B> {
    inner: B,
    overlay: Overlay,
    covered: Option<Patch>,
}

impl<B: CaptureBackend> WithWebcam<B> {
    pub fn new(inner: B, webcam: Arc<Webcam>) -> Self {
        Self { inner, overlay: Overlay::new(webcam), covered: None }
    }

    fn draw(&mut self, frame: &mut [u8]) {
        self.covered = None;
        let frame_width = self.inner.width();
        let Some(scaled) = self.overlay.next((frame_width, self.inner.height())) else {
            return;
        };
        let (left, top, width, height) = scaled.place;
        let (pixels, pitch) = scaled.pixels();
        let row = width as usize * 4;
        let mut covered = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            let at = ((top as usize + y) * frame_width as usize + left as usize) * 4;
            let under = &mut frame[at..][..row];
            covered.extend_from_slice(under);
            under.copy_from_slice(&pixels[y * pitch..][..row]);
        }
        let hide = !self.overlay.in_screenshots;
        self.covered = hide.then_some(Patch { left, top, width, bgra: covered });
    }
}

impl<B: CaptureBackend> CaptureBackend for WithWebcam<B> {
    fn width(&self) -> u32 {
        self.inner.width()
    }

    fn height(&self) -> u32 {
        self.inner.height()
    }

    fn fps(&self) -> u32 {
        self.inner.fps()
    }

    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        if !self.inner.next_bgra_frame(out) {
            return false;
        }
        self.draw(out);
        true
    }

    fn take_covered(&mut self) -> Option<Patch> {
        self.covered.take()
    }
}
