use crate::camera::open_camera;
use crate::events;
use crate::gpu_video::GpuCapture;
use crate::mic::{GatedMic, MicControl};
use crate::recorder::{
    finalize_recording, recording_work_path, CaptureSession, RecordingFile, ReplayHandle,
};
use crate::process_loopback;
use crate::screenshot::{Screenshot, SCREENSHOTS_DIR};
use crate::targets::{
    app_name, is_process_alive, is_window_elevated, is_window_minimized, resolve_capture_source,
    window_process, Resolution, ResolvedSource,
};
use crate::voice_app::{find_voice_app, root_process, running_processes, Process};
use crate::voice_clip::VoiceClip;
use crate::wasapi::{AudioSource, WasapiAudioCapture};
use crate::webcam::{Webcam, WithWebcam};
use crate::wgc::{CaptureTarget, SourceSize, WgcCapture};
use chrono::Utc;
use metal_cloud::state::CloudState;
use crate::discord::NewClips;
use metal_core::config::{voice_app_label, AppConfig, GameAudio};
use metal_core::games::GameDetector;
use crate::game_events::Sighting;
use metal_core::highlights::{Game, GameEvent, Highlight, Highlighter, Maps};
use metal_core::ipc::IpcResponse;
use metal_core::library::FsLibraryStore;
use metal_core::models::{
    CaptureSource, CaptureState, CaptureStatus, ClipMetadata, EncoderKind, MicState,
    ResolutionPreset, SessionEvent, TrackKind, VoiceStatus,
};
use metal_core::traits::AudioBackend;
use metal_core::sounds::{self, Sound};
use metal_core::sanitize::{build_clip_filename, resolve_unique_path, sanitize_filename_segment};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::animation::{animate_last, AnimationFormat, MAX_ANIMATION_SECS};
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::job_object::{JobObject, CREATE_NO_WINDOW};
use metal_ffmpeg::probe::probe_media;
use metal_ffmpeg::thumbnail::generate_thumbnail;
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Wait before trying again after capture fails, so a broken encoder isn't restarted nonstop.
const RETRY_DELAY: Duration = Duration::from_secs(5);
/// How long a new window size has to last before the replay restarts at that size.
const RESIZE_SETTLE: Duration = Duration::from_secs(3);

/// The settings a capture keeps for as long as it lasts.
#[derive(PartialEq)]
struct CaptureSettings {
    encoder: EncoderKind,
    fps: u32,
    resolution: ResolutionPreset,
    video_bitrate_kbps: u32,
    mic: Option<Option<String>>,
    voice_track: bool,
    game_audio: GameAudio,
}

/// One capture and its encoder. The replay and a recording of the same thing share it, and
/// whichever lets go of it last ends it.
struct Capture {
    session: CaptureSession,
    target: CaptureTarget,
    settings: CaptureSettings,
    started_size: (u32, u32),
    size: SourceSize,
    /// The replay uses this capture, so the voice command is listened for.
    replaying: Arc<AtomicBool>,
}

impl Capture {
    /// Ignores 1-pixel differences caused by odd-dimension rounding for even-sized H.264 frames.
    fn is_real_size(&self) -> bool {
        let size = self.size.get();
        size.0.abs_diff(self.started_size.0) <= 1 && size.1.abs_diff(self.started_size.1) <= 1
    }

    fn is_running(&self) -> bool {
        !self.session.source_closed() && self.session.encoder_failure().is_none()
    }
}

struct Replay {
    capture: Arc<Capture>,
    source: ResolvedSource,
    resized: Option<((u32, u32), Instant)>,
}

struct Recording {
    capture: Arc<Capture>,
    file: RecordingFile,
    dest: PathBuf,
    game: String,
    source: ResolvedSource,
    started: Instant,
}

type Resolve = Box<dyn Fn(&CaptureSource, &GameDetector) -> Resolution + Send>;
/// The flag says whether the replay is using the session.
type OpenSession = Box<
    dyn Fn(&Engine, &ResolvedSource, &Arc<AtomicBool>) -> Result<(CaptureSession, SourceSize), String>
        + Send,
>;
type CheckHwndElevated = Box<dyn Fn(isize) -> bool + Send>;
type CheckPidAlive = Box<dyn Fn(u32) -> bool + Send>;

/// Decides what to record and when: follows the chosen source, keeps the replay buffer going, and
/// starts and ends recordings.
pub struct Engine {
    pub config: AppConfig,
    pub status: CaptureStatus,
    pub ffmpeg: Option<FfmpegPaths>,
    pub detector: GameDetector,
    pub mic: Arc<MicControl>,
    pub webcam: Arc<Webcam>,
    pub voice_clip: Arc<VoiceClip>,
    /// For the uploader, which must not hold the engine up by asking it.
    pub is_recording: Arc<AtomicBool>,
    /// `cloud.json`, which says what the storage limit has to leave alone.
    pub cloud_state: Option<PathBuf>,
    /// Takes the clips that go to Discord by themselves.
    pub discord: Option<NewClips>,
    replay: Option<Replay>,
    /// The game that a sound said is being captured, so starting over doesn't say it again.
    announced: Option<String>,
    recording: Option<Recording>,
    retry_at: Option<Instant>,
    saving: bool,
    highlighter: Highlighter,
    /// For the thread that looks for kills in the picture.
    pub sighting: Arc<Mutex<Option<Sighting>>>,
    /// Filled in by `GameEvents`.
    pub maps: Arc<Mutex<Maps>>,
    /// Automatic clips of a replay that has ended since.
    unsaved_highlights: Vec<SaveJob>,
    /// The recorder is closing, so nothing new is started.
    closing: bool,
    /// Names given out lately. A clip that's being saved has no file by its name yet.
    given: VecDeque<PathBuf>,
    /// Root process of the voice app, 0 while none is running. Open audio streams follow it.
    voice_pid: Arc<AtomicU32>,
    /// Current foreground window if it is running elevated as Administrator.
    foreground_elevated: Option<String>,
    /// Most recent elevated known game seen in the foreground, kept while its PID stays alive so
    /// Display/Idle warnings remain visible after the user Alt-Tabs to Metal TV.
    last_elevated_game: Option<(u32, String)>,
    // Replaced in tests, which have no games to capture.
    resolve: Resolve,
    open: OpenSession,
    is_hwnd_elevated: CheckHwndElevated,
    is_pid_alive: CheckPidAlive,
}

/// Everything needed to save a clip or recording without holding the daemon's lock: writing files
/// can take a while, and hotkeys and the app must keep working meanwhile.
pub struct SaveJob {
    source: SaveSource,
    dest: PathBuf,
    game: String,
    /// Empty if the game doesn't say.
    map: String,
    config: AppConfig,
    ffmpeg: FfmpegPaths,
    cloud_state: Option<PathBuf>,
    discord: Option<NewClips>,
    /// For an automatic clip: the part of the replay to save, and what happened in it.
    highlight: Option<Highlight>,
}

enum SaveSource {
    Replay(ReplayHandle),
    Recording {
        capture: Arc<Capture>,
        file: RecordingFile,
        stopped: Instant,
        elapsed: Duration,
    },
}

impl Replay {
    /// Lets go of the capture, and ends it unless a recording still needs it.
    fn stop(self) {
        self.capture.replaying.store(false, Ordering::Relaxed);
        self.capture.session.stop_replay();
        if let Some(capture) = Arc::into_inner(self.capture) {
            capture.session.stop();
        }
    }
}

impl SaveJob {
    pub fn is_replay(&self) -> bool {
        matches!(self.source, SaveSource::Replay(_))
    }

    pub fn run(self) -> Result<ClipMetadata, String> {
        let is_recording = !self.is_replay();
        let highlight = self.highlight.as_ref().map(|h| format!("{} Saved", h.label));
        let (what, saved) = match &highlight {
            _ if is_recording => ("Recording", "Recording Saved"),
            Some(title) => ("Clip", title.as_str()),
            None => ("Clip", "Clip Saved"),
        };
        let config = self.config.clone();
        let hotkey = if highlight.is_some() {
            "" // Nobody pressed one.
        } else if is_recording {
            &config.record_hotkey
        } else {
            &config.clip_hotkey
        };
        let discord = self.discord.clone();
        let result = self.write();
        match &result {
            Ok(clip) => {
                if let Some(discord) = discord {
                    discord.add(clip);
                }
                tracing::info!(
                    "{saved}: {} ({} bytes)",
                    clip.file_path.display(),
                    clip.size_bytes
                );
                let secs = clip.duration_secs as u64;
                let detail = format!("{}:{:02} • {}", secs / 60, secs % 60, clip.game);
                notify(&config, Sound::Saved, saved, &detail, hotkey);
            }
            Err(e) => {
                tracing::error!("{what} not saved: {e}");
                notify(&config, Sound::Failed, &format!("{what} Not Saved"), e, hotkey);
            }
        }
        result
    }

    fn write(self) -> Result<ClipMetadata, String> {
        let mut duration_secs = f64::from(self.config.buffer_seconds);
        let is_full_recording = !self.is_replay();
        let mut marks = Vec::new();
        let (size_bytes, frames) = match self.source {
            SaveSource::Replay(replay) => {
                let saved = replay
                    .flush_part(&self.dest, self.highlight.map(|h| (h.from, h.to)))
                    .map_err(|e| e.to_string())?;
                marks = saved.marks;
                (saved.size_bytes, saved.frames)
            }
            SaveSource::Recording { capture, file, stopped, elapsed } => {
                duration_secs = elapsed.as_secs_f64();
                let session = &capture.session;
                let mut failure = session.encoder_failure().filter(|_| !session.source_closed());
                // While the replay goes on, the last moments arrive by themselves. Without it,
                // ending the capture hands them over.
                session.wait_for(stopped, || {
                    Arc::strong_count(&capture) == 1 || file.failed() || failure.is_some()
                });
                if let Some(capture) = Arc::into_inner(capture) {
                    capture.session.finish();
                }
                let (frames, written) = file.close();
                if let Err(e) = written {
                    tracing::error!("Recording cut short: {e}");
                    failure.get_or_insert(e.to_string());
                }
                let raw = recording_work_path(&self.dest);
                let size = finalize_recording(&self.ffmpeg.ffmpeg, &raw, &self.dest)
                    .map_err(|e| failure.unwrap_or_else(|| e.to_string()))?;
                (size, frames)
            }
        };
        let what = if is_full_recording { "Recording" } else { "Clip" };
        tracing::info!("{what} frames: {frames}: {}", self.dest.display());

        let mut clip = ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: self
                .dest
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Clip")
                .to_string(),
            game: self.game,
            map: self.map,
            created_at: Utc::now(),
            duration_secs,
            width: 1920,
            height: 1080,
            fps: self.config.fps,
            size_bytes,
            file_path: self.dest,
            thumbnail_path: None,
            is_full_recording,
            made_by_us: true,
            is_new: true,
            ..ClipMetadata::default()
        };

        let store = FsLibraryStore::new(self.config.clips_dir.clone());
        if is_full_recording {
            let raw = recording_work_path(&clip.file_path);
            events::move_into(&mut clip, &raw, &store);
        }
        // Marks are counted back from the end, so they need the real length.
        if describe_clip(&mut clip, &self.ffmpeg) {
            let secs = clip.duration_secs;
            clip.events.extend(marks.into_iter().filter_map(|(before_end, event)| {
                let at = secs - before_end.as_secs_f64();
                (at >= 0.0).then_some(SessionEvent { at_ms: (at * 1000.0) as u64, ..event })
            }));
        }
        if let Err(e) = store.save_sidecar(&clip) {
            tracing::warn!("Couldn't write clip details: {e}");
        }
        if let Some(cap_gb) = self.config.storage_cap_gb {
            let cap = u64::from(cap_gb) * 1024 * 1024 * 1024;
            match self.cloud_state.map_or_else(|| Ok(CloudState::default()), |path| CloudState::load(&path)) {
                Ok(cloud) => {
                    let _ = store.enforce_storage_cap_except(cap, &|clip| cloud.keeps(clip));
                }
                Err(e) => tracing::warn!("Storage limit skipped, can't tell what's waiting to upload: {e}"),
            }
        }
        Ok(clip)
    }
}

/// Makes a GIF of the end of the replay.
pub struct GifJob {
    replay: ReplayHandle,
    dest: PathBuf,
    config: AppConfig,
    ffmpeg: FfmpegPaths,
}

impl GifJob {
    pub fn run(self) -> Result<PathBuf, String> {
        let result = self.write();
        let key = &self.config.gif_hotkey;
        match &result {
            Ok(()) => {
                tracing::info!("GIF saved: {}", self.dest.display());
                notify(&self.config, Sound::GifSaved, "GIF Saved", "In your exports folder", key);
            }
            Err(e) => {
                tracing::error!("GIF not saved: {e}");
                notify(&self.config, Sound::Failed, "GIF Not Saved", e, key);
            }
        }
        result.map(|()| self.dest)
    }

    fn write(&self) -> Result<(), String> {
        // Always the same name, so one left by a crash is replaced by the next.
        let whole = self.dest.with_file_name("gif-replay.tmp");
        let made = self.replay.flush_clip(&whole).map_err(|e| e.to_string()).and_then(|_| {
            let job = JobObject::new().map_err(|e| e.to_string())?;
            let secs = MAX_ANIMATION_SECS;
            animate_last(&self.ffmpeg, &job, &whole, &self.dest, secs, AnimationFormat::Gif)
                .map_err(|e| e.to_string())
        });
        let _ = std::fs::remove_file(&whole);
        made
    }
}

/// Fills in what the finished file says about itself, and makes its thumbnail. False if the file
/// couldn't be read.
fn describe_clip(clip: &mut ClipMetadata, paths: &FfmpegPaths) -> bool {
    let probe = probe_media(paths, &clip.file_path);
    let known = probe.is_ok();
    if let Ok(probe) = probe {
        clip.duration_secs = probe.duration_secs;
        clip.width = probe.width;
        clip.height = probe.height;
        clip.fps = probe.fps;
        clip.tracks = probe.tracks;
    }
    if let Ok(job) = JobObject::new() {
        let thumb = FsLibraryStore::thumbnail_path_for(&clip.file_path);
        let at = (clip.duration_secs * 0.1).min(2.0);
        if generate_thumbnail(paths, &job, &clip.file_path, &thumb, at).is_ok() {
            clip.thumbnail_path = Some(thumb);
        }
    }
    known
}

impl Engine {
    pub fn new(config: AppConfig, status: CaptureStatus, ffmpeg: Option<FfmpegPaths>) -> Self {
        Self::with_capture(
            config,
            status,
            ffmpeg,
            Box::new(resolve_capture_source),
            Box::new(open_real_session),
        )
    }

    pub fn with_capture(
        config: AppConfig,
        status: CaptureStatus,
        ffmpeg: Option<FfmpegPaths>,
        resolve: Resolve,
        open: OpenSession,
    ) -> Self {
        let mut engine = Self {
            detector: GameDetector::from_embedded(&config.custom_game_exes),
            mic: MicControl::new(&config),
            webcam: Webcam::new(&config, Box::new(open_camera)),
            voice_clip: Arc::default(),
            is_recording: Arc::default(),
            cloud_state: None,
            discord: None,
            config,
            status,
            ffmpeg,
            replay: None,
            recording: None,
            retry_at: None,
            saving: false,
            highlighter: Highlighter::default(),
            sighting: Arc::default(),
            maps: Arc::default(),
            unsaved_highlights: Vec::new(),
            closing: false,
            given: VecDeque::new(),
            voice_pid: Arc::default(),
            foreground_elevated: None,
            last_elevated_game: None,
            announced: None,
            resolve,
            open,
            is_hwnd_elevated: Box::new(is_window_elevated),
            is_pid_alive: Box::new(is_process_alive),
        };
        engine.watch_voice_app();
        engine
    }

    /// Replaces the Win32 elevation and process-liveness checks for deterministic tests.
    pub fn with_elevation_checks(
        mut self,
        is_hwnd_elevated: CheckHwndElevated,
        is_pid_alive: CheckPidAlive,
    ) -> Self {
        self.is_hwnd_elevated = is_hwnd_elevated;
        self.is_pid_alive = is_pid_alive;
        self
    }

    /// Notices the voice app opening, quitting or restarting.
    pub fn watch_voice_app(&mut self) {
        self.watch_voice_app_in(&running_processes());
    }

    /// Updates voice chat status against a snapshot of running processes.
    pub fn watch_voice_app_in(&mut self, processes: &[Process]) {
        let (pid, voice) = if !process_loopback::is_supported() {
            (0, VoiceStatus::Unsupported)
        } else {
            let selected = self
                .config
                .voice_app
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let found = match selected {
                Some(exe) => find_voice_app(processes, &[exe])
                    .map(|(pid, _)| (pid, voice_app_label(exe))),
                None => find_voice_app(processes, &self.config.voice_apps)
                    .map(|(pid, exe)| (pid, voice_app_label(exe))),
            };
            match found {
                Some((pid, label)) => (pid, VoiceStatus::Running(label)),
                None => (0, VoiceStatus::NotRunning),
            }
        };
        if self.voice_pid.swap(pid, Ordering::Relaxed) != pid {
            tracing::info!("Voice chat: {voice:?} (process {pid})");
        }
        self.status.voice = voice;
    }

    /// The tracks a new session records. They stay the same for as long as it lasts.
    pub fn audio_sources(&self, target: CaptureTarget) -> Vec<(TrackKind, AudioSource)> {
        let supported = self.status.voice != VoiceStatus::Unsupported;
        let split_voice = self.config.voice_track && supported;
        let game_pid = match target {
            CaptureTarget::Window(hwnd)
                if supported && self.config.game_audio == GameAudio::OnlyGame =>
            {
                window_process(hwnd).map(|pid| root_process(&running_processes(), pid))
            }
            _ => None,
        };
        let voice_pid = self.voice_pid.load(Ordering::Relaxed);
        let game = match game_pid {
            // Capturing the voice app itself: its sound already has a track.
            Some(pid) if !(split_voice && pid == voice_pid) => AudioSource::App(pid),
            _ if split_voice => AudioSource::ExceptVoice(Arc::clone(&self.voice_pid)),
            _ => AudioSource::Speakers,
        };
        let mut sources = vec![(TrackKind::Game, game)];
        if split_voice {
            let voice = AudioSource::Voice(Arc::clone(&self.voice_pid));
            sources.push((TrackKind::Voice, voice));
        }
        if self.config.mic_enabled {
            let device_id = self
                .config
                .mic_device_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            sources.push((TrackKind::Mic, AudioSource::Microphone(device_id)));
        }
        sources
    }

    pub fn is_saving(&self) -> bool {
        self.saving
    }

    /// Name to file a clip of `source` under. A display is named after the game in front, if any.
    fn game_for(&self, source: &ResolvedSource) -> String {
        source
            .game
            .clone()
            .or_else(|| self.status.active_game.clone())
            .unwrap_or_else(|| "Desktop".to_string())
    }

    fn clip_path(&mut self, game: &str) -> PathBuf {
        let dir = self.config.clips_dir.join(sanitize_filename_segment(game));
        self.new_path(&dir, game, "mp4")
    }

    /// A name for a file made now, that nothing else made in the same second has or will get.
    fn new_path(&mut self, dir: &Path, game: &str, ending: &str) -> PathBuf {
        let name = build_clip_filename(game, chrono::Local::now());
        let stem = name.trim_end_matches(".mp4");
        let mut path = resolve_unique_path(dir, stem, ending);
        let mut n = 2;
        while self.given.contains(&path) {
            path = resolve_unique_path(dir, &format!("{stem} ({n})"), ending);
            n += 1;
        }
        self.given.push_back(path.clone());
        if self.given.len() > 32 {
            self.given.pop_front();
        }
        path
    }

    fn why_no_replay(&self) -> String {
        match (&self.status.waiting_for, &self.status.last_error) {
            (Some(app), _) => format!("Waiting for {app}"),
            (None, Some(e)) => e.clone(),
            (None, None) => "Replay buffer is not active".to_string(),
        }
    }

    /// Takes the newest picture from whatever is already being captured.
    pub fn take_screenshot(&mut self) -> Result<Screenshot, String> {
        let (session, game) = match (&self.replay, &self.recording) {
            (Some(replay), _) => (&replay.capture.session, self.game_for(&replay.source)),
            (None, Some(rec)) => (&rec.capture.session, rec.game.clone()),
            (None, None) => return Err(self.why_no_replay()),
        };
        let frame = session.latest_frame().ok_or("Capture is still starting")?;
        let dir = self.config.clips_dir.join(SCREENSHOTS_DIR);
        Ok(Screenshot {
            frame,
            dest: self.new_path(&dir, &game, "png"),
            game,
            config: self.config.clone(),
        })
    }

    /// Marks this moment for the next clip, and in the recording if there is one. `source` is what
    /// reported it: `hotkey`, or a game integration. Returns the time into the recording.
    pub fn add_event(
        &mut self,
        kind: &str,
        source: &str,
        label: &str,
    ) -> Result<Option<Duration>, String> {
        let at = (self.recording.as_ref())
            .map(|rec| rec.capture.session.elapsed().saturating_sub(rec.file.start()));
        let event = SessionEvent {
            // A clip's time is only known once it's saved.
            at_ms: at.map_or(0, |at| at.as_millis() as u64),
            kind: kind.to_string(),
            source: source.to_string(),
            label: label.to_string(),
        };
        if let Some(replay) = &self.replay {
            replay.capture.session.mark(event.clone());
        }
        let Some(rec) = &self.recording else {
            return if self.replay.is_some() { Ok(None) } else { Err(self.why_no_replay()) };
        };
        events::append(&recording_work_path(&rec.dest), &event).map_err(|e| e.to_string())?;
        if kind == "bookmark" {
            self.status.bookmarks += 1;
        }
        Ok(at)
    }

    pub fn begin_save(&mut self, game_override: Option<String>) -> Result<SaveJob, String> {
        self.check_open()?;
        let Some(replay) = &self.replay else {
            return Err(self.why_no_replay());
        };
        let ffmpeg = self.ffmpeg.clone().ok_or("ffmpeg.exe not found")?;
        let game = game_override.unwrap_or_else(|| self.game_for(&replay.source));
        let now = Instant::now();
        let from = now.checked_sub(Duration::from_secs(self.config.buffer_seconds.into())).unwrap_or(now);
        let job = SaveJob {
            source: SaveSource::Replay(
                replay.capture.session.replay_handle().ok_or_else(|| self.why_no_replay())?,
            ),
            dest: self.clip_path(&game),
            map: self.map_between(&game, from, now),
            game,
            config: self.config.clone(),
            ffmpeg,
            cloud_state: self.cloud_state.clone(),
            discord: self.discord.clone(),
            highlight: None,
        };
        self.saving = true;
        Ok(job)
    }

    /// A game reported something the player did. It's marked in the next clip and the recording, and
    /// may become a clip of its own.
    pub fn game_event(&mut self, event: &GameEvent) {
        if !self.config.auto_clip.watches(event.game) {
            return;
        }
        // The replay may be showing something else, such as another window.
        let game = self.detector.lookup_exe(event.game.exe());
        let shows_it = |source: &ResolvedSource| game == Some(self.game_for(source).as_str());
        let replay = self.replay.as_ref().is_some_and(|r| shows_it(&r.source));
        let recording = self.recording.as_ref().is_some_and(|r| shows_it(&r.source));
        if !replay && !recording {
            return;
        }
        let (moment, label) = (&event.moment, event.moment.label(event.game));
        tracing::info!("{}: {label}", event.game.id());
        if let Err(e) = self.add_event(moment.kind(), event.game.id(), &label) {
            tracing::warn!("{label} not marked: {e}");
        }
        // A recording has the whole match already, so there it's only marked.
        if replay && !recording {
            self.highlighter.add(Instant::now(), event, &self.config.auto_clip);
        }
    }

    /// Where `game` was played then. Only Counter-Strike 2 says so.
    fn map_between(&self, game: &str, from: Instant, to: Instant) -> String {
        if self.detector.lookup_exe(Game::Cs2.exe()) != Some(game) {
            return String::new();
        }
        self.maps.lock().unwrap().between(from, to).unwrap_or_default().to_string()
    }

    /// Says which picture to look for kills in, if the captured game doesn't report them.
    fn point_eyes(&self) {
        let replay = self.replay.as_ref().map(|r| (&r.capture, &r.source));
        let recording = self.recording.as_ref().map(|r| (&r.capture, &r.source));
        let sighting = replay.or(recording).and_then(|(capture, source)| {
            let shown = self.game_for(source);
            let game = Game::SEEN
                .into_iter()
                .filter(|g| self.config.auto_clip.watches(*g))
                .find(|g| self.detector.lookup_exe(g.exe()) == Some(shown.as_str()))?;
            Some(Sighting { eyes: capture.session.eyes(), game })
        });
        *self.sighting.lock().unwrap() = sighting;
    }

    /// Automatic clips that are ready to be saved. These don't count as `saving`, so the clip hotkey
    /// works meanwhile.
    pub fn take_highlights(&mut self) -> Vec<SaveJob> {
        let (config, secs) = (&self.config.auto_clip, self.config.buffer_seconds);
        if let Some(clip) = self.highlighter.due(Instant::now(), config, secs) {
            self.queue_highlight(clip);
        }
        std::mem::take(&mut self.unsaved_highlights)
    }

    /// The replay is about to go, and a clip that's waiting for its fight to end with it.
    fn keep_highlight(&mut self) {
        let (config, secs) = (&self.config.auto_clip, self.config.buffer_seconds);
        if let Some(clip) = self.highlighter.take(config, secs) {
            self.queue_highlight(clip);
        }
    }

    fn queue_highlight(&mut self, clip: Highlight) {
        let handle = self.replay.as_ref().and_then(|r| r.capture.session.replay_handle());
        let (Some(replay), Some(ffmpeg)) = (handle, self.ffmpeg.clone()) else {
            return;
        };
        let game = self
            .detector
            .lookup_exe(clip.game.exe())
            .map_or_else(|| "Desktop".to_string(), str::to_string);
        let dir = self.config.clips_dir.join(sanitize_filename_segment(&game));
        let job = SaveJob {
            source: SaveSource::Replay(replay),
            dest: self.new_path(&dir, &format!("{game} {}", clip.label), "mp4"),
            map: self.map_between(&game, clip.from, clip.to),
            game,
            config: self.config.clone(),
            ffmpeg,
            cloud_state: self.cloud_state.clone(),
            discord: self.discord.clone(),
            highlight: Some(clip),
        };
        self.unsaved_highlights.push(job);
    }

    pub fn begin_gif(&mut self) -> Result<GifJob, String> {
        let job = self.begin_save(None)?;
        let SaveSource::Replay(replay) = job.source else {
            return Err(self.why_no_replay());
        };
        let name = job.dest.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let dir = self.config.clips_dir.join(FsLibraryStore::EXPORTS_DIR);
        let dest = resolve_unique_path(&dir, &name, "gif");
        Ok(GifJob { replay, dest, config: job.config, ffmpeg: job.ffmpeg })
    }

    pub fn finish_save(&mut self, replay: bool, error: Option<String>) {
        if replay {
            self.saving = false;
        }
        match error {
            None => self.status.library_version += 1,
            Some(e) => self.status.last_error = Some(e),
        }
    }

    /// Keeps the reported state in line with what's actually running.
    pub fn sync_state(&mut self) {
        self.is_recording.store(self.recording.is_some(), Ordering::SeqCst);
        self.status.state = if self.recording.is_some() {
            CaptureState::Recording
        } else if self.replay.is_some() {
            CaptureState::Buffering
        } else if self.status.waiting_for.is_none() && self.status.last_error.is_some() {
            CaptureState::Error
        } else {
            CaptureState::Idle
        };
        if self.recording.is_none() {
            self.status.recording_elapsed_secs = 0;
            self.status.bookmarks = 0;
        }
        self.sync_elevated_target();
    }

    /// Updates `status.elevated_target` when the recorder is running as a standard user and an
    /// Administrator game/window is active, so Windows UIPI hotkey blocks are surfaced clearly.
    pub fn sync_elevated_target(&mut self) {
        if self.status.daemon_elevated {
            self.last_elevated_game = None;
            self.status.elevated_target = None;
            return;
        }
        if let Some((pid, _)) = &self.last_elevated_game {
            if !(self.is_pid_alive)(*pid) {
                self.last_elevated_game = None;
            }
        }
        let elevated_active_window = |source: &ResolvedSource| match source.target {
            CaptureTarget::Window(hwnd) if (self.is_hwnd_elevated)(hwnd) => {
                Some(self.game_for(source))
            }
            _ => None,
        };
        let target_is_window = self
            .recording
            .as_ref()
            .is_some_and(|r| matches!(r.source.target, CaptureTarget::Window(_)))
            || self
                .replay
                .as_ref()
                .is_some_and(|r| matches!(r.source.target, CaptureTarget::Window(_)));

        let next = self
            .recording
            .as_ref()
            .and_then(|r| elevated_active_window(&r.source))
            .or_else(|| self.replay.as_ref().and_then(|r| elevated_active_window(&r.source)))
            .or_else(|| self.foreground_elevated.clone())
            .or_else(|| {
                (!target_is_window)
                    .then(|| self.last_elevated_game.as_ref().map(|(_, name)| name.clone()))
                    .flatten()
            });

        if self.status.elevated_target != next {
            match &next {
                Some(app) => tracing::warn!(
                    "{app} is running as Administrator; Windows UIPI blocks global hotkeys while it has focus unless Metal TV also runs as Administrator"
                ),
                None => tracing::info!("No Administrator target blocking global hotkeys"),
            }
            self.status.elevated_target = next;
        }
    }

    pub fn restart_replay(&mut self) {
        self.keep_highlight();
        if let Some(old) = self.replay.take() {
            old.stop();
        }
        self.status.buffer_fragments = 0;
        self.retry_at = None;
        // The list of voice apps may have changed.
        self.watch_voice_app();
        self.start_replay();
    }

    /// The running capture of `source` if there's one with the current settings, or a new one.
    fn capture(&self, source: &ResolvedSource) -> Result<Arc<Capture>, String> {
        let settings = CaptureSettings {
            encoder: self.status.encoder,
            fps: self.config.fps,
            resolution: self.config.resolution,
            video_bitrate_kbps: self.config.video_bitrate_kbps,
            mic: self.config.mic_enabled.then(|| self.config.mic_device_id.clone()),
            voice_track: self.config.voice_track,
            game_audio: self.config.game_audio,
        };
        let replay = self.replay.as_ref().map(|r| &r.capture);
        let running = replay.into_iter().chain(self.recording.as_ref().map(|r| &r.capture)).find(|c| {
            c.target == source.target && c.settings == settings && c.is_real_size() && c.is_running()
        });
        if let Some(capture) = running {
            tracing::info!("Sharing the running capture of {}", source.label);
            return Ok(Arc::clone(capture));
        }
        let replaying = Arc::default();
        let (session, size) = (self.open)(self, source, &replaying)?;
        Ok(Arc::new(Capture {
            session,
            target: source.target,
            settings,
            started_size: size.get(),
            size,
            replaying,
        }))
    }

    pub fn start_replay(&mut self) {
        if self.replay.is_some() || self.closing {
            return;
        }
        let auto_off = self.config.capture_source == CaptureSource::Auto
            && !self.config.auto_capture_games;
        let resolution = if auto_off {
            Resolution::Waiting("Auto-Capture to be turned on".into())
        } else {
            (self.resolve)(&self.config.capture_source, &self.detector)
        };
        let source = match resolution {
            Resolution::Ready(source) => source,
            Resolution::Waiting(app) => {
                if self.status.waiting_for.as_ref() != Some(&app) {
                    tracing::info!("Replay is waiting for {app}");
                }
                self.status.active_source_label = None;
                self.status.waiting_for = Some(app);
                self.announced = None;
                self.sync_state();
                return;
            }
        };
        self.status.waiting_for = None;
        self.status.active_source_label = Some(source.label.clone());
        tracing::info!(
            "Starting replay buffer: {:?} ({}), encoder={:?}, {}fps, {}s",
            source.target,
            source.label,
            self.status.encoder,
            self.config.fps,
            self.config.buffer_seconds
        );
        match self.capture(&source) {
            Ok(capture) => {
                capture.session.start_replay(self.config.buffer_seconds);
                capture.replaying.store(true, Ordering::Relaxed);
                if source.game.is_some() && source.game != self.announced {
                    sounds::play(&self.config.sounds, Sound::GameFound);
                }
                self.announced.clone_from(&source.game);
                self.replay = Some(Replay {
                    capture,
                    source,
                    resized: None,
                });
                self.status.last_error = None;
                self.retry_at = None;
            }
            Err(e) => {
                tracing::error!("Replay buffer failed to start: {e}");
                self.status.last_error = Some(e);
                self.retry_at = Some(Instant::now() + RETRY_DELAY);
            }
        }
        self.sync_state();
    }

    /// Once a second: follow the source as windows open, close and change size.
    fn maintain_replay(&mut self) {
        let Some(replay) = self.replay.as_mut() else {
            if self.ffmpeg.is_some() && self.retry_at.is_none_or(|at| Instant::now() >= at) {
                self.start_replay();
            }
            return;
        };
        self.status.buffer_fragments = replay.capture.session.fragment_count();

        if replay.capture.session.source_closed() {
            tracing::info!("{} closed", replay.source.label);
            self.restart_replay();
            return;
        }
        if let Some(log) = replay.capture.session.encoder_failure() {
            tracing::error!("Replay encoder stopped: {log}");
            self.keep_highlight();
            if let Some(old) = self.replay.take() {
                old.stop();
            }
            self.status.last_error = Some(format!("Replay stopped: {log}"));
            self.retry_at = Some(Instant::now() + RETRY_DELAY);
            self.sync_state();
            return;
        }

        // In Auto-Detect mode, switch cleanly if another game opens or takes the foreground.
        // Keep the current replay alive when resolve returns Waiting (e.g. sole game minimized).
        let current_target = replay.source.target;
        if self.config.capture_source == CaptureSource::Auto
            && self.config.auto_capture_games
            && !self.saving
        {
            if let Resolution::Ready(next) =
                (self.resolve)(&self.config.capture_source, &self.detector)
            {
                if next.target != current_target {
                    tracing::info!(
                        "Switching auto-capture from {} to {}",
                        replay.source.label,
                        next.label
                    );
                    self.restart_replay();
                    return;
                }
            }
        }

        // A resized source is scaled to fit. If it stays that way, start over at its real size.
        let size = replay.capture.size.get();
        if replay.capture.is_real_size() {
            replay.resized = None;
        } else {
            match replay.resized {
                Some((seen, since)) if seen == size => {
                    let minimized = matches!(
                        replay.source.target,
                        CaptureTarget::Window(hwnd) if is_window_minimized(hwnd)
                    );
                    if since.elapsed() >= RESIZE_SETTLE && !self.saving && !minimized {
                        tracing::info!("Source is now {}x{}; restarting replay", size.0, size.1);
                        self.restart_replay();
                    }
                }
                _ => replay.resized = Some((size, Instant::now())),
            }
        }
    }

    /// Runs once a second. Returns a recording to save if its source has gone.
    pub fn tick(&mut self) -> Option<SaveJob> {
        self.watch_voice_app();
        self.maintain_replay();
        self.point_eyes();
        self.sync_elevated_target();
        let ended = self.recording.as_ref().is_some_and(|r| {
            !r.capture.is_running() || r.file.failed()
        });
        if ended {
            return self.end_recording();
        }
        if let Some(rec) = &self.recording {
            self.status.recording_elapsed_secs = rec.started.elapsed().as_secs();
        }
        None
    }

    /// Current status, with the buffer's fill level, the microphone and the webcam up to date.
    pub fn current_status(&mut self) -> CaptureStatus {
        let mic_on =
            self.config.mic_enabled && (self.replay.is_some() || self.recording.is_some());
        self.status.mic_db = mic_on.then(|| self.mic.level_db());
        self.status.mic = match (mic_on, self.mic.is_live()) {
            (false, _) => MicState::Off,
            (true, false) => MicState::Muted,
            (true, true) => MicState::Live,
        };
        self.status.webcam = self.webcam.status();
        self.status.voice_clip_error = self.voice_clip.error();
        if let Some(replay) = &self.replay {
            self.status.buffer_fragments = replay.capture.session.fragment_count();
        }
        self.status.clone()
    }

    fn check_open(&self) -> Result<(), String> {
        if self.closing { Err("Metal TV is closing".into()) } else { Ok(()) }
    }

    /// Stops capturing for good. Returns the recording that still has to be saved: that can take
    /// a while, and nothing may start again meanwhile.
    pub fn shut_down(&mut self) -> Option<SaveJob> {
        self.closing = true;
        self.stop_replay();
        self.end_recording()
    }

    pub fn stop_replay(&mut self) {
        self.keep_highlight();
        if let Some(replay) = self.replay.take() {
            replay.stop();
        }
        self.sync_state();
    }

    /// The front window changed. Forgets the last game when something else comes forward, or
    /// later clips of the desktop would still be named after it.
    pub fn foreground_changed(&mut self, exe: String) {
        self.foreground_changed_with_elevation(exe, 0, false);
    }

    /// Updates foreground game identity and Administrator elevation state when focus changes.
    pub fn foreground_changed_with_elevation(&mut self, exe: String, pid: u32, elevated: bool) {
        let known_game = self.detector.lookup_exe(&exe).map(str::to_string);
        self.foreground_elevated = elevated.then(|| {
            known_game
                .clone()
                .unwrap_or_else(|| app_name(&exe, &exe))
        });
        if elevated {
            if let Some(game) = &known_game {
                if pid != 0 {
                    self.last_elevated_game = Some((pid, game.clone()));
                }
            }
        }
        self.status.active_game = known_game;
        self.status.active_exe = Some(exe);
        self.sync_elevated_target();
    }

    pub fn start_recording(&mut self, game_override: Option<String>) -> Result<IpcResponse, String> {
        self.check_open()?;
        if self.recording.is_some() {
            return Err("Already recording".into());
        }
        let source = match (self.resolve)(&self.config.capture_source, &self.detector) {
            Resolution::Ready(source) => source,
            Resolution::Waiting(app) => return Err(format!("Waiting for {app}")),
        };
        let game = game_override.unwrap_or_else(|| self.game_for(&source));
        let dest = self.clip_path(&game);
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
        }
        let capture = self.capture(&source)?;
        let raw = recording_work_path(&dest);
        let file = (capture.session.record_to(&raw))
            .map_err(|e| format!("Couldn't create {}: {e}", raw.display()))?;
        tracing::info!("Recording {} to {}", source.label, dest.display());
        sounds::play(&self.config.sounds, Sound::RecordingStarted);
        let path = dest.to_string_lossy().into_owned();
        self.recording = Some(Recording {
            capture,
            file,
            dest,
            game,
            source,
            started: Instant::now(),
        });
        self.sync_state();
        Ok(IpcResponse::RecordingStarted { path })
    }

    pub fn end_recording(&mut self) -> Option<SaveJob> {
        let ffmpeg = self.ffmpeg.clone()?;
        let rec = self.recording.take()?;
        sounds::play(&self.config.sounds, Sound::RecordingStopped);
        self.sync_state();
        Some(SaveJob {
            source: SaveSource::Recording {
                capture: rec.capture,
                file: rec.file,
                stopped: Instant::now(),
                elapsed: rec.started.elapsed(),
            },
            dest: rec.dest,
            map: self.map_between(&rec.game, rec.started, Instant::now()),
            game: rec.game,
            config: self.config.clone(),
            ffmpeg,
            cloud_state: self.cloud_state.clone(),
            discord: self.discord.clone(),
            highlight: None,
        })
    }
}

fn open_real_session(
    engine: &Engine,
    source: &ResolvedSource,
    replaying: &Arc<AtomicBool>,
) -> Result<(CaptureSession, SourceSize), String> {
    let paths = engine.ffmpeg.as_ref().ok_or("ffmpeg.exe not found")?;
    let audio = engine
        .audio_sources(source.target)
        .into_iter()
        .map(|(kind, source)| {
            let capture = WasapiAudioCapture::new(source, 48_000);
            let capture: Box<dyn AudioBackend> = match kind {
                TrackKind::Mic => {
                    let mic = Arc::clone(&engine.mic);
                    let voice_clip = Some(Arc::clone(&engine.voice_clip));
                    // The command saves from the replay, so a recording alone doesn't listen.
                    let mic = GatedMic::new(capture, mic, voice_clip);
                    Box::new(mic.listening_while(Arc::clone(replaying)))
                }
                _ => Box::new(capture),
            };
            (kind, capture)
        })
        .collect();
    let (config, webcam) = (&engine.config, Arc::clone(&engine.webcam));
    match GpuCapture::open(
        source.target,
        config.fps,
        engine.status.encoder,
        config.resolution,
        config.video_bitrate_kbps,
        webcam,
    ) {
        Ok(video) => {
            tracing::info!("Frames stay on the graphics card");
            let size = video.source_size();
            let session = CaptureSession::start_encoded(paths, Box::new(video), audio);
            return Ok((session.map_err(|e| e.to_string())?, size));
        }
        Err(why) => tracing::info!("Frames go through normal memory: {why}"),
    }
    let video = WgcCapture::for_target(source.target, config.fps)
        .map_err(|e| format!("Couldn't capture {}: {}", source.label, e.message()))?;
    let size = video.source_size();
    let session = CaptureSession::start(
        paths,
        Box::new(WithWebcam::new(video, Arc::clone(&engine.webcam))),
        audio,
        engine.status.encoder,
        engine.config.resolution,
        engine.config.video_bitrate_kbps,
    )
    .map_err(|e| e.to_string())?;
    Ok((session, size))
}

/// Finishes recordings that a crash or shutdown interrupted.
pub fn recover_recordings(found: Vec<PathBuf>, clips_dir: &Path, ffmpeg: &FfmpegPaths, fps: u32) {
    for raw in found {
        let stem = raw.file_stem().and_then(|s| s.to_str()).unwrap_or("Recording");
        let dir = raw.parent().unwrap_or(clips_dir);
        let dest = resolve_unique_path(dir, stem, "mp4");
        // When it was cut off. The finished file is only as old as this recovery.
        let modified = std::fs::metadata(&raw).and_then(|m| m.modified());
        if let Err(e) = finalize_recording(&ffmpeg.ffmpeg, &raw, &dest) {
            tracing::warn!("Couldn't recover {}: {e}", raw.display());
            continue;
        }
        let mut clip = ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: stem.to_string(),
            game: dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Desktop")
                .to_string(),
            created_at: modified.map_or_else(|_| Utc::now(), Into::into),
            duration_secs: 0.0,
            width: 1920,
            height: 1080,
            fps,
            size_bytes: std::fs::metadata(&dest).map_or(0, |m| m.len()),
            file_path: dest,
            thumbnail_path: None,
            is_full_recording: true,
            made_by_us: true,
            is_new: true,
            ..ClipMetadata::default()
        };
        let store = FsLibraryStore::new(clips_dir.to_path_buf());
        events::move_into(&mut clip, &raw, &store);
        describe_clip(&mut clip, ffmpeg);
        let _ = store.save_sidecar(&clip);
        tracing::info!("Recovered recording {}", clip.file_path.display());
    }
}

/// `metal-toast.exe`, which sits beside the recorder.
pub fn toast_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.with_file_name("metal-toast.exe");
    if !exe.is_file() {
        tracing::warn!("metal-toast.exe not found alongside metal-daemon.exe");
        return None;
    }
    Some(exe)
}

/// Plays the sound and shows the corner notification, unless they're turned off.
pub fn notify(config: &AppConfig, sound: Sound, title: &str, subtitle: &str, hotkey: &str) {
    sounds::play(&config.sounds, sound);
    if !config.toast_enabled {
        return;
    }
    let Some(toast_exe) = toast_exe() else {
        return;
    };
    match Command::new(toast_exe)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "--title",
            title,
            "--subtitle",
            subtitle,
            "--hotkey",
            hotkey,
            "--corner",
            config.toast_corner.as_str(),
        ])
        .args((sound == Sound::Failed).then_some("--failed"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => tracing::info!("Spawned toast notification: {title}: {subtitle}"),
        Err(e) => tracing::warn!("Failed to spawn metal-toast.exe: {e}"),
    }
}
