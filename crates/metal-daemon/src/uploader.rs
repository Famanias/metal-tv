//! Uploads clips to the user's own Google Drive, on a thread of its own.
//!
//! The recorder must never wait for that thread, which runs in Windows' background mode and can be
//! starved by a game. So it shares no lock with it: news goes one way through a channel, and the
//! status is only ever read with `try_lock`.

use crate::recorder::remux_command;
use crate::targets::enumerate_windows;
use chrono::{DateTime, Utc};
use metal_cloud::details::{current_picture, ClipDetails};
use metal_cloud::drive::{md5_of, About, Drive, DriveError, FileKind, GoogleDrive, NewFile, PhoneFile};
use metal_cloud::secrets::{SecretKind, SecretStore};
use metal_cloud::state::{AccountState, CloudClip, CloudState};
use metal_core::config::AppConfig;
use metal_core::games::GameDetector;
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, DriveActivity, DriveStatus};
use metal_ffmpeg::job_object::JobObject;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetPriorityClass, SetThreadPriority, IDLE_PRIORITY_CLASS,
    THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};

mod phone_changes;
pub use phone_changes::Recycle;

/// Left free on Drive. A full account also stops getting email.
pub const RESERVE: u64 = 2 * 1024 * 1024 * 1024;
/// Left free on this PC when a clip has to be copied first.
const LOCAL_RESERVE: u64 = 1024 * 1024 * 1024;
const SCAN_EVERY: Duration = Duration::from_secs(30);
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_LONGEST: Duration = Duration::from_secs(30 * 60);
/// How long the folder on Drive is taken to be still there.
const FOLDER_FOR: Duration = Duration::from_secs(10 * 60);
/// Older uploads looked at each time there's nothing to do, to notice ones deleted on Drive.
const CHECKS_AT_ONCE: usize = 10;
/// How often to look for files from the phone.
const PHONE_EVERY: Duration = Duration::from_secs(60);
const A_LONG_TIME: Duration = Duration::from_secs(3600);
/// How often to ask how full Drive is while there's nothing to upload.
const STORAGE_EVERY: Duration = Duration::from_secs(30 * 60);

pub type SharedDrive = Arc<dyn Drive + Send + Sync>;
/// The signed-in Drive, or `None` when not connected.
pub type Connect = Box<dyn Fn() -> Result<Option<SharedDrive>, String> + Send>;
/// Why videos have to wait now, completing "Waiting …".
pub type Busy = Box<dyn FnMut(&GameDetector) -> Option<String> + Send>;

pub struct Setup {
    /// `cloud.json`. Copies made for uploading go in a folder beside it.
    pub state_path: PathBuf,
    pub config: AppConfig,
    pub ffmpeg: Option<PathBuf>,
    pub connect: Connect,
    pub busy: Busy,
    /// How often `busy` is asked, also during an upload.
    pub check_every: Duration,
    pub recycle: Recycle,
}

pub enum News {
    /// The Google sign-in was added, changed or removed.
    SignIn,
    /// The user chose Upload for this clip.
    Upload(PathBuf),
    Settings(Box<AppConfig>),
}

#[derive(Default)]
struct Shared {
    status: Mutex<DriveStatus>,
    news: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut DriveStatus)) {
        change(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner));
    }

    fn interrupted(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || self.news.load(Ordering::SeqCst)
    }
}

/// The recorder's end. Nothing here waits, except `finish`.
pub struct Uploader {
    shared: Arc<Shared>,
    news: Sender<News>,
    thread: Option<JoinHandle<()>>,
}

impl Uploader {
    pub fn start(setup: Setup) -> Self {
        let (queue, mut uploader) = Queue::new(setup);
        let thread = std::thread::Builder::new().name("uploader".into()).spawn(move || queue.run());
        uploader.thread = thread.ok();
        uploader
    }

    pub fn tell(&self, news: News) {
        let _ = self.news.send(news);
        self.shared.news.store(true, Ordering::SeqCst);
        self.wake();
    }

    /// `None` if it's being changed at this moment.
    pub fn status(&self) -> Option<DriveStatus> {
        self.shared.status.try_lock().ok().map(|status| status.clone())
    }

    pub fn ask_to_stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.wake();
    }

    /// Stops, but doesn't wait long for a line that hangs: what matters is saved already.
    pub fn finish(self) {
        self.ask_to_stop();
        let until = Instant::now() + Duration::from_secs(2);
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wake(&self) {
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

/// Runs `work` outside background mode, for the moments that hold something the recorder could be
/// waiting for, such as the log.
fn at_normal_priority<T>(work: impl FnOnce() -> T) -> T {
    unsafe {
        let was_background = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END).is_ok();
        let done = work();
        if was_background {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        done
    }
}

/// The user's Drive, if they're connected.
pub fn google_drive(config_path: &Path) -> Connect {
    let secrets = SecretStore::for_config(config_path);
    Box::new(move || {
        let signed_in = secrets.load(SecretKind::GoogleDrive)?.is_some();
        Ok(signed_in.then(|| Arc::new(GoogleDrive::new(secrets.clone())) as SharedDrive))
    })
}

/// Whether a listed game is open, also minimised, or something is running full screen.
pub fn game_or_full_screen(detector: &GameDetector) -> Option<String> {
    let windows = enumerate_windows(detector);
    if let Some(name) = windows.iter().find_map(|w| detector.lookup_exe(&w.exe)) {
        return Some(format!("until {name} closes"));
    }
    let state = unsafe { SHQueryUserNotificationState() }.ok()?;
    [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE]
        .contains(&state)
        .then(|| "until nothing is full screen".to_string())
}

/// Dates of a clip's files, to notice changes without reading them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stamp {
    details: SystemTime,
    edit: Option<SystemTime>,
    picture: Option<SystemTime>,
    size: u64,
    created: Option<SystemTime>,
}

/// Every clip in the library that has saved details. Only looks at folders, not into files.
pub(crate) fn walk(root: &Path) -> std::io::Result<HashMap<PathBuf, Stamp>> {
    let mut found = HashMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            // The drive may be unplugged, which doesn't mean the clips are gone.
            Err(e) if dir == root => return Err(e),
            Err(_) => continue,
        };
        let mut files = HashMap::new();
        for entry in entries.flatten() {
            let (path, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
            if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
                dirs.push(path);
            } else if let Ok(meta) = entry.metadata() {
                files.insert(path, meta);
            }
        }
        let date = |path: PathBuf| files.get(&path).and_then(|m| m.modified().ok());
        for (path, meta) in &files {
            let is_mp4 = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
            let Some(details) = is_mp4.then(|| date(FsLibraryStore::sidecar_path_for(path))).flatten()
            else {
                continue;
            };
            let stamp = Stamp {
                details,
                edit: date(FsLibraryStore::companion_path(path, ".edit.json")),
                picture: date(FsLibraryStore::thumbnail_path_for(path)),
                size: meta.len(),
                created: meta.created().ok(),
            };
            found.insert(path.clone(), stamp);
        }
    }
    Ok(found)
}

#[derive(Debug, Clone)]
struct Found {
    clip: ClipMetadata,
    stamp: Stamp,
}

/// What can end an upload early.
struct Watch {
    shared: Arc<Shared>,
    clips_dir: PathBuf,
    detector: GameDetector,
    busy: Busy,
    check_every: Duration,
    busy_at: Instant,
    walk_at: Instant,
    /// The library when it was last looked through.
    files: HashMap<PathBuf, Stamp>,
}

impl Watch {
    fn busy(&mut self) -> Option<String> {
        self.busy_at = Instant::now() + self.check_every;
        at_normal_priority(|| (self.busy)(&self.detector))
    }

    /// False when the user or the recorder wants something, a game opens, or a clip changed: its
    /// details go first.
    fn keep_going(&mut self) -> bool {
        if self.shared.interrupted() {
            return false;
        }
        if Instant::now() >= self.busy_at && self.busy().is_some() {
            return false;
        }
        if Instant::now() >= self.walk_at {
            self.walk_at = Instant::now() + self.check_every * 6;
            return !walk(&self.clips_dir).is_ok_and(|files| files != self.files);
        }
        true
    }
}

/// Decides what to upload and when. `step` does one thing at a time, so tests can go through it
/// without a thread or a clock.
pub struct Queue {
    shared: Arc<Shared>,
    inbox: Receiver<News>,
    connect: Connect,
    ffmpeg: Option<PathBuf>,
    state_path: PathBuf,
    /// No details files or pictures. Those already on Drive stay as they are.
    videos_only: bool,
    /// `CloudState::favorites_only` follows it.
    favorites_only: bool,
    watch: Watch,

    /// `None` until it's been read.
    state: Option<CloudState>,
    /// The state couldn't be written, so it says something that isn't saved yet.
    unsaved: bool,
    drive: Option<SharedDrive>,
    connected_at: DateTime<Utc>,
    /// Google said whose account this is.
    known: bool,
    folder_until: Option<Instant>,

    now: Instant,
    scan_at: Instant,
    read: HashMap<PathBuf, Found>,
    /// One per clip ID.
    clips: Vec<Found>,
    /// The clips folder could be read at the last scan.
    library_there: bool,
    asked: Vec<PathBuf>,
    /// What the phone left on Drive, as of the last look.
    phone_files: Vec<PhoneFile>,
    phone_at: Instant,
    changes: phone_changes::Changes,
    recycle: Recycle,
    /// The files each clip's details and picture were last sent from, or found to be the same.
    sent: HashMap<String, Stamp>,
    /// Uploads looked at on Drive since the start.
    checked: HashSet<String>,
    /// When to ask again how full Drive is.
    storage_at: Instant,

    pause: Option<(DriveActivity, Instant)>,
    /// Failures in a row.
    failures: u32,
    full_until: Option<Instant>,
    /// Clips that ran into something. They go after the others.
    tries: HashMap<String, u32>,
    /// Clips whose copy came out different.
    different: HashSet<String>,
    why_failed: HashMap<String, String>,
}

type Outcome<T = ()> = Result<T, DriveError>;

fn fingerprint(contents: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    contents.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn slot(entry: &mut CloudClip, kind: FileKind) -> &mut Option<String> {
    match kind {
        FileKind::Video => &mut entry.video_id,
        FileKind::Details => &mut entry.details_id,
        FileKind::Picture => &mut entry.picture_id,
    }
}

/// A local file that can't be read. `Gone` when the clip was moved or deleted meanwhile.
fn unreadable(path: &Path, e: &std::io::Error) -> DriveError {
    if path.exists() {
        DriveError::Later(format!("A clip can't be read: {e}."))
    } else {
        DriveError::Gone
    }
}

/// Whether an MP4 is made of pieces, which players can't skip through while streaming.
fn is_fragmented(path: &Path) -> std::io::Result<bool> {
    let mut file = File::open(path)?;
    let (len, mut at) = (file.metadata()?.len(), 0u64);
    while at + 16 <= len {
        let mut head = [0u8; 16];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head)?;
        let [a, b, c, d, kind @ .., _, _, _, _, _, _, _, _] = head;
        if kind == *b"moof" {
            return Ok(true);
        }
        let size = match u32::from_be_bytes([a, b, c, d]) {
            1 => u64::from_be_bytes(head[8..].try_into().unwrap_or_default()),
            size => u64::from(size),
        };
        // 0 means up to the end of the file; anything else this small isn't an MP4.
        if size < 8 {
            break;
        }
        at = at.saturating_add(size);
    }
    Ok(false)
}

fn free_space(dir: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

impl Queue {
    pub fn new(setup: Setup) -> (Self, Uploader) {
        let shared = Arc::<Shared>::default();
        // The app compares this, also with what the recorder said before it was restarted.
        shared.change(|s| s.version = Utc::now().timestamp_millis().unsigned_abs());
        let (news, inbox) = channel();
        let uploader = Uploader { shared: Arc::clone(&shared), news, thread: None };
        let now = Instant::now();
        let watch = Watch {
            shared: Arc::clone(&shared),
            clips_dir: setup.config.clips_dir.clone(),
            detector: GameDetector::from_embedded(&setup.config.custom_game_exes),
            busy: setup.busy,
            check_every: setup.check_every,
            busy_at: now,
            walk_at: now,
            files: HashMap::new(),
        };
        let queue = Self {
            shared,
            inbox,
            connect: setup.connect,
            ffmpeg: setup.ffmpeg,
            state_path: setup.state_path,
            videos_only: setup.config.drive_videos_only,
            favorites_only: setup.config.drive_favorites_only,
            watch,
            state: None,
            unsaved: false,
            drive: None,
            connected_at: Utc::now(),
            known: false,
            folder_until: None,
            now,
            scan_at: now,
            read: HashMap::new(),
            clips: Vec::new(),
            library_there: false,
            asked: Vec::new(),
            phone_files: Vec::new(),
            phone_at: now,
            changes: HashMap::new(),
            recycle: setup.recycle,
            sent: HashMap::new(),
            checked: HashSet::new(),
            storage_at: now,
            pause: None,
            failures: 0,
            full_until: None,
            tries: HashMap::new(),
            different: HashSet::new(),
            why_failed: HashMap::new(),
        };
        (queue, uploader)
    }

    fn run(mut self) {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let shared = Arc::clone(&self.shared);
        let ended = catch_unwind(AssertUnwindSafe(|| {
            while !shared.stop.load(Ordering::SeqCst) {
                let wait = self.step(Instant::now());
                if !shared.interrupted() {
                    std::thread::park_timeout(wait);
                }
            }
        }));
        if ended.is_err() {
            let why = "Uploading ran into a problem. Restart Metal TV to go on.".to_string();
            shared.change(|s| s.activity = DriveActivity::Stopped { why });
        }
    }

    /// Does the next thing there is to do. Returns how long to wait before the next step.
    pub fn step(&mut self, now: Instant) -> Duration {
        self.now = now;
        self.read_news();
        match self.work() {
            Ok(wait) => wait,
            Err(e) => self.trouble(e),
        }
    }

    fn read_news(&mut self) {
        if !self.shared.news.swap(false, Ordering::SeqCst) {
            return;
        }
        while let Ok(news) = self.inbox.try_recv() {
            match news {
                News::SignIn => {
                    self.drive = None;
                    self.try_failed_again();
                }
                News::Upload(path) => self.asked.push(path),
                News::Settings(config) => {
                    self.videos_only = config.drive_videos_only;
                    self.favorites_only = config.drive_favorites_only;
                    self.watch.clips_dir = config.clips_dir;
                    self.watch.detector = GameDetector::from_embedded(&config.custom_game_exes);
                    self.scan_at = self.now;
                    continue;
                }
            }
            // The user did something, so don't make them wait for the next try.
            self.pause = None;
            self.failures = 0;
            self.full_until = None;
            self.scan_at = self.now;
        }
    }

    /// Turns an error that stops everything into a wait.
    fn trouble(&mut self, e: DriveError) -> Duration {
        let (activity, wait) = match e {
            DriveError::Cancelled => {
                // Whatever it was, look at everything again.
                self.scan_at = self.now;
                return Duration::ZERO;
            }
            DriveError::Gone => {
                self.scan_at = self.now;
                return Duration::from_secs(1);
            }
            DriveError::SignedOut => (DriveActivity::SignedOut, A_LONG_TIME * 24),
            DriveError::Full => {
                let why = "Google Drive is full. Uploading goes on once there's room.".into();
                (DriveActivity::Stopped { why }, RETRY_LONGEST)
            }
            DriveError::Failed(why) => (DriveActivity::Stopped { why }, RETRY_LONGEST),
            DriveError::Later(why) => {
                let wait = RETRY_FIRST * 2u32.pow(self.failures.min(6));
                self.failures += 1;
                (DriveActivity::Waiting { why: format!("to try again. {why}") }, wait.min(RETRY_LONGEST))
            }
            DriveError::Exists => {
                let why = "Google Drive gave an answer that doesn't fit.".into();
                (DriveActivity::Stopped { why }, RETRY_LONGEST)
            }
        };
        at_normal_priority(|| tracing::warn!("Uploading to Google Drive: {activity:?}"));
        if !matches!(activity, DriveActivity::Waiting { .. }) {
            self.set_stopped(true);
        }
        self.show(activity.clone());
        self.pause = Some((activity, self.now + wait));
        wait.min(A_LONG_TIME)
    }

    fn work(&mut self) -> Outcome<Duration> {
        self.load_state()?;
        let favorites_only = self.favorites_only;
        if let Some(state) = self.state.as_mut().filter(|s| s.favorites_only != favorites_only) {
            state.favorites_only = favorites_only;
            self.unsaved = true;
        }
        if self.unsaved {
            self.save()?;
        }
        if self.drive.is_none() {
            self.known = false;
            self.folder_until = None;
            match (self.connect)().map_err(DriveError::Later)? {
                Some(drive) => self.drive = Some(drive),
                None => {
                    self.disconnected()?;
                    return Ok(A_LONG_TIME);
                }
            }
            self.connected_at = Utc::now();
            self.scan()?;
            self.show(DriveActivity::Idle);
        } else if self.now >= self.scan_at {
            self.scan()?;
        }
        if let Some((activity, until)) = self.pause.clone() {
            if self.now < until {
                self.show(activity);
                return Ok((until - self.now).min(SCAN_EVERY));
            }
            self.pause = None;
        }
        if !self.known {
            self.recognise()?;
            self.scan()?;
        }

        self.look_at_phone_files()?;
        let used = self.apply_changes()?;

        for found in self.clips.clone() {
            if self.shared.interrupted() {
                return Ok(Duration::ZERO);
            }
            if !self.details_changed(&found) {
                continue;
            }
            match self.send_details(&found) {
                Err(DriveError::Failed(why)) => {
                    let id = &found.clip.id;
                    at_normal_priority(|| tracing::warn!("Details of clip {id} not uploaded: {why}"));
                }
                sent => sent?,
            }
            self.sent.insert(found.clip.id.clone(), found.stamp);
        }
        // The phone shows its own change until the file is gone, so that comes after the details.
        self.drop_changes(used)?;

        let until_scan = self.scan_at.saturating_duration_since(self.now);
        let mut waiting: Vec<Found> =
            self.clips.iter().filter(|f| self.is_waiting(&f.clip)).cloned().collect();
        if waiting.is_empty() {
            self.set_stopped(false);
            self.show(self.resting());
            self.look_for_deleted()?;
            self.look_at_storage()?;
            return Ok(until_scan);
        }
        let almost_full = || DriveActivity::Stopped {
            why: "Google Drive is almost full. Uploading goes on once there's room.".into(),
        };
        if self.full_until.is_some_and(|until| self.now < until) {
            self.show(almost_full());
            return Ok(until_scan);
        }
        if let Some(why) = self.watch.busy() {
            self.show(DriveActivity::Waiting { why });
            return Ok(self.watch.check_every.min(until_scan));
        }

        waiting.sort_by_key(|f| {
            let known = self.entry_of(&f.clip.id);
            let tries = self.tries.get(&f.clip.id).copied().unwrap_or(0);
            let started = known.is_some_and(|c| c.upload_address.is_some());
            (tries, !known.is_some_and(|c| c.asked), !started, f.clip.created_at)
        });
        let about = self.drive()?.about()?;
        if !self.is_same_account(&about)? {
            return Ok(Duration::ZERO);
        }
        let fits = |f: &Found| about.free().is_none_or(|free| f.stamp.size.saturating_add(RESERVE) <= free);
        let Some(next) = waiting.into_iter().find(fits) else {
            self.full_until = Some(self.now + RETRY_LONGEST);
            self.set_stopped(true);
            self.show(almost_full());
            return Ok(until_scan);
        };
        self.set_stopped(false);

        let id = next.clip.id.clone();
        match self.send_video(&next) {
            Ok(()) => {
                self.failures = 0;
                self.tries.remove(&id);
                self.storage_at = self.now;
            }
            Err(DriveError::Failed(why)) => {
                at_normal_priority(|| tracing::warn!("Clip {id} not uploaded: {why}"));
                self.why_failed.insert(id.clone(), why);
                self.entry(&id)?.failed = true;
                self.save()?;
            }
            Err(e) => {
                if matches!(e, DriveError::Later(_)) {
                    *self.tries.entry(id).or_default() += 1;
                }
                return Err(e);
            }
        }
        Ok(Duration::ZERO)
    }

    fn load_state(&mut self) -> Outcome {
        if self.state.is_some() {
            return Ok(());
        }
        let state = match CloudState::load(&self.state_path) {
            Ok(state) => state,
            Err(e) if e.kind() == ErrorKind::InvalidData => {
                // The error can quote the file, which may have an upload address in it.
                at_normal_priority(|| tracing::warn!("cloud.json is damaged, starting a new one"));
                let _ = std::fs::rename(&self.state_path, self.state_path.with_extension("json.broken"));
                CloudState::default()
            }
            Err(e) => return Err(DriveError::Later(format!("The list of uploads can't be read: {e}."))),
        };
        self.state = Some(state);
        self.try_failed_again();
        Ok(())
    }

    fn try_failed_again(&mut self) {
        self.tries.clear();
        self.different.clear();
        let accounts = self.state.iter_mut().flat_map(|s| s.accounts.values_mut());
        for clip in accounts.flat_map(|a| a.clips.values_mut()) {
            clip.failed = false;
        }
    }

    fn state(&self) -> Outcome<&CloudState> {
        self.state.as_ref().ok_or(DriveError::Cancelled)
    }

    fn drive(&self) -> Outcome<SharedDrive> {
        self.drive.clone().ok_or(DriveError::Cancelled)
    }

    fn account(&mut self) -> Outcome<&mut AccountState> {
        let state = self.state.as_mut().ok_or(DriveError::Cancelled)?;
        let account = state.current.as_ref().and_then(|id| state.accounts.get_mut(id));
        account.ok_or(DriveError::Cancelled)
    }

    fn entry(&mut self, id: &str) -> Outcome<&mut CloudClip> {
        Ok(self.account()?.clips.entry(id.to_string()).or_default())
    }

    fn entry_of(&self, id: &str) -> Option<&CloudClip> {
        self.state.as_ref()?.account()?.clips.get(id)
    }

    fn is_waiting(&self, clip: &ClipMetadata) -> bool {
        self.state.as_ref().is_some_and(|s| s.is_waiting(clip))
    }

    /// Everything that says what's on Drive has to be saved before the next request, or a restart
    /// would make a second copy.
    fn save(&mut self) -> Outcome {
        self.unsaved = true;
        let path = &self.state_path;
        self.state()?
            .save(path)
            .map_err(|e| DriveError::Later(format!("The list of uploads can't be saved: {e}.")))?;
        self.unsaved = false;
        self.shared.change(|s| s.version += 1);
        Ok(())
    }

    fn set_stopped(&mut self, stopped: bool) {
        if let Some(state) = self.state.as_mut().filter(|s| s.stopped != stopped) {
            state.stopped = stopped;
            let _ = self.save();
        }
    }

    fn left(&self) -> u32 {
        self.clips.iter().filter(|f| self.is_waiting(&f.clip)).count() as u32
    }

    fn show(&self, activity: DriveActivity) {
        let left = self.left();
        let account = self.state.as_ref().and_then(CloudState::account);
        let email = account.map(|a| a.email.clone());
        self.shared.change(|s| {
            s.email = email;
            s.activity = activity;
            s.left = left;
        });
    }

    /// With no videos left: done, or what's wrong with the ones that can't be uploaded.
    fn resting(&self) -> DriveActivity {
        let failed = self.clips.iter().find(|f| self.state.as_ref().is_some_and(|s| s.has_failed(&f.clip)));
        failed.map_or(DriveActivity::Idle, |f| {
            let why = self.why_failed.get(&f.clip.id).map_or("", String::as_str);
            let why = format!("“{}” couldn't be uploaded. {why}", f.clip.title).trim_end().to_string();
            DriveActivity::Stopped { why }
        })
    }

    fn disconnected(&mut self) -> Outcome {
        self.asked.clear();
        self.phone_files.clear();
        self.phone_at = self.now;
        self.changes.clear();
        self.clips.clear();
        self.sent.clear();
        self.checked.clear();
        self.clean_up(&HashSet::new());
        self.shared.change(|s| *s = DriveStatus { version: s.version, ..DriveStatus::default() });
        let state = self.state.as_mut().ok_or(DriveError::Cancelled)?;
        if state.current.take().is_some() {
            self.save()?;
        }
        Ok(())
    }

    /// Finds out whose account this is. Clips made from now on upload to it; ones that were waiting
    /// for it before still do.
    fn recognise(&mut self) -> Outcome {
        let about = self.drive()?.about()?;
        self.show_storage(&about);
        let since = self.connected_at;
        let state = self.state.as_mut().ok_or(DriveError::Cancelled)?;
        let new = AccountState { email: String::new(), since, folder: None, clips: Default::default() };
        let account = state.accounts.entry(about.account.clone()).or_insert(new);
        account.email = about.email;
        if state.current.as_ref() != Some(&about.account) {
            account.since = since;
            state.current = Some(about.account);
            self.sent.clear();
            self.checked.clear();
            self.phone_files.clear();
            self.phone_at = self.now;
        }
        state.stopped = false;
        self.folder_until = None;
        self.known = true;
        self.save()
    }

    fn show_storage(&mut self, about: &About) {
        self.storage_at = self.now + STORAGE_EVERY;
        self.shared.change(|s| (s.used_bytes, s.limit_bytes) = (Some(about.used), about.limit));
    }

    /// False if the app signed in to another one a moment ago.
    fn is_same_account(&mut self, about: &About) -> Outcome<bool> {
        self.known = Some(&about.account) == self.state()?.current.as_ref();
        if self.known {
            self.show_storage(about);
        }
        Ok(self.known)
    }

    /// Now and then with nothing to upload, but not during a game.
    fn look_at_storage(&mut self) -> Outcome {
        if self.now < self.storage_at || self.watch.busy().is_some() {
            return Ok(());
        }
        self.storage_at = self.now + STORAGE_EVERY;
        match self.drive()?.about() {
            Ok(about) => self.is_same_account(&about).map(drop),
            Err(DriveError::SignedOut) => Err(DriveError::SignedOut),
            // Nothing the user is waiting for.
            Err(_) => Ok(()),
        }
    }

    /// Now and then, but not during a game.
    fn look_at_phone_files(&mut self) -> Outcome {
        if self.now < self.phone_at || self.watch.busy().is_some() {
            return Ok(());
        }
        self.phone_at = self.now + PHONE_EVERY;
        match self.drive()?.phone_files() {
            Ok(files) => self.phone_files = files,
            Err(DriveError::SignedOut) => return Err(DriveError::SignedOut),
            // Nothing the user is waiting for here. It's tried again in a minute.
            Err(_) => {}
        }
        Ok(())
    }

    /// Looks through the library for new, changed and moved clips.
    fn scan(&mut self) -> Outcome {
        self.scan_at = self.now + SCAN_EVERY;
        self.watch.walk_at = Instant::now() + self.watch.check_every * 6;
        if self.known {
            self.add_asked()?;
        }
        let files = walk(&self.watch.clips_dir);
        self.library_there = files.is_ok();
        let Ok(files) = files else { return Ok(()) };
        let mut read = HashMap::with_capacity(files.len());
        for (path, stamp) in &files {
            let kept = self.read.remove(path).filter(|f| f.stamp.details == stamp.details);
            let Some(mut clip) = kept.map(|f| f.clip).or_else(|| FsLibraryStore::saved_details(path)) else {
                continue;
            };
            clip.file_path.clone_from(path);
            clip.size_bytes = stamp.size;
            read.insert(path.clone(), Found { clip, stamp: stamp.clone() });
        }
        self.read = read;
        self.watch.files = files;

        // A clip copied in Explorer has the same ID as the original, which was there first.
        let mut clips: Vec<Found> = self.read.values().filter(|f| !f.clip.id.is_empty()).cloned().collect();
        clips.sort_by(|a, b| {
            (a.stamp.created, &a.clip.file_path).cmp(&(b.stamp.created, &b.clip.file_path))
        });
        let mut ids = HashSet::new();
        clips.retain(|f| ids.insert(f.clip.id.clone()));
        clips.sort_by_key(|f| std::cmp::Reverse(f.clip.created_at));
        self.clips = clips;

        if self.known {
            let waiting = self.clips.iter().map(|f| &f.clip).filter(|clip| self.is_waiting(clip));
            let waiting: Vec<String> = waiting.map(|clip| clip.id.clone()).collect();
            self.clean_up(&waiting.iter().map(|id| self.copy_path(id)).collect());
            let before = self.account()?.clips.len();
            for id in &waiting {
                self.entry(id)?;
            }
            if self.account()?.clips.len() != before {
                self.save()?;
            }
        }
        // Details go before the first video, and the count has to be right during that too.
        let left = self.left();
        self.shared.change(|s| s.left = left);
        Ok(())
    }

    /// Clips the user chose Upload for, also ones that were uploaded before.
    fn add_asked(&mut self) -> Outcome {
        if self.asked.is_empty() {
            return Ok(());
        }
        for path in std::mem::take(&mut self.asked) {
            let mut clip = FsLibraryStore::saved_details(&path);
            if clip.is_none() && path.exists() {
                // Another program's video that hasn't got details yet, and so no lasting ID.
                let store = FsLibraryStore::new(self.watch.clips_dir.clone());
                clip = at_normal_priority(|| store.update_clip(&path, |_| {})).ok();
            }
            let Some(clip) = clip.filter(|c| !c.id.is_empty()) else {
                continue;
            };
            self.tries.remove(&clip.id);
            self.different.remove(&clip.id);
            let entry = self.entry(&clip.id)?;
            entry.asked = true;
            entry.done = false;
            entry.failed = false;
        }
        self.save()
    }

    fn details_changed(&self, found: &Found) -> bool {
        let known = self.entry_of(&found.clip.id);
        // A clip that stopped waiting needs none, unless there are some that could now be wrong.
        let wanted = self.state.as_ref().is_some_and(|s| s.is_wanted(&found.clip));
        // An export's details also depend on the clips in it, which can change by themselves.
        !self.videos_only
            && known.is_some_and(|c| (!c.removed || c.asked) && (wanted || c.done || c.details_id.is_some()))
            && (self.sent.get(&found.clip.id) != Some(&found.stamp) || !found.clip.made_from.is_empty())
    }

    /// Sends the picture and the details, if they're not what's on Drive.
    fn send_details(&mut self, found: &Found) -> Outcome {
        let (id, path) = (&found.clip.id, &found.clip.file_path);
        let edit_date = || std::fs::metadata(FsLibraryStore::companion_path(path, ".edit.json"))
            .and_then(|m| m.modified())
            .ok();
        let edited = edit_date();
        let picture = current_picture(path);
        let picture_mark = picture.as_deref().map(fingerprint);
        let entry = self.entry(id)?.clone();
        let details = ClipDetails::new(
            &found.clip,
            entry.video_id.clone().unwrap_or_default(),
            entry.picture_id.clone().filter(|_| picture.is_some()),
        );
        // While a clip is renamed, its edit is elsewhere for a moment, with what it hides.
        if edited != edit_date() || edited.is_some() != found.stamp.edit.is_some() || !path.exists() {
            return Err(DriveError::Gone);
        }
        let same_picture = picture_mark.is_none() || picture_mark == entry.picture_sent;
        let to_json = |details: &ClipDetails| {
            serde_json::to_vec(details).map_err(|e| DriveError::Failed(e.to_string()))
        };
        if same_picture && entry.details_sent == Some(fingerprint(&to_json(&details)?)) {
            return Ok(());
        }

        if entry.done {
            // Changing the details of a clip the user deleted there would bring it half back.
            let there = self.drive()?.file(entry.video_id.as_deref().unwrap_or_default());
            if self.note_if_deleted(id, there)? {
                return Ok(());
            }
        }
        let mut details = ClipDetails { video: self.file_id(id, FileKind::Video)?, ..details };
        if let Some(picture) = picture.filter(|_| !same_picture) {
            match self.put_small(&found.clip, FileKind::Picture, &picture) {
                Ok(()) => {
                    self.entry(id)?.picture_sent = picture_mark;
                    details.picture.clone_from(&self.entry(id)?.picture_id);
                }
                Err(DriveError::Failed(_)) => details.picture = None,
                Err(e) => return Err(e),
            }
        }
        let json = to_json(&details)?;
        self.put_small(&found.clip, FileKind::Details, &json)?;
        self.entry(id)?.details_sent = Some(fingerprint(&json));
        self.failures = 0;
        self.save()
    }

    /// The ID of one of a clip's files on Drive. A new one is saved before it's used.
    fn file_id(&mut self, clip: &str, kind: FileKind) -> Outcome<String> {
        if let Some(id) = slot(self.entry(clip)?, kind) {
            return Ok(id.clone());
        }
        let id = self.drive()?.new_id()?;
        *slot(self.entry(clip)?, kind) = Some(id.clone());
        self.save()?;
        Ok(id)
    }

    fn folder(&mut self) -> Outcome<String> {
        let kept = self.account()?.folder.clone();
        if let Some(folder) = kept.filter(|_| self.folder_until.is_some_and(|until| self.now < until)) {
            return Ok(folder);
        }
        let folder = self.drive()?.folder()?;
        self.account()?.folder = Some(folder.clone());
        self.folder_until = Some(self.now + FOLDER_FOR);
        self.save()?;
        Ok(folder)
    }

    fn new_file(&mut self, clip: &ClipMetadata, kind: FileKind) -> Outcome<NewFile> {
        let extension = match kind {
            FileKind::Video => "mp4",
            FileKind::Details => "json",
            FileKind::Picture => "jpg",
        };
        Ok(NewFile {
            id: self.file_id(&clip.id, kind)?,
            name: clip.file_path.with_extension(extension).file_name().unwrap_or_default().to_string_lossy().into(),
            parent: self.folder()?,
            clip_id: clip.id.clone(),
            kind,
        })
    }

    fn put_small(&mut self, clip: &ClipMetadata, kind: FileKind, contents: &[u8]) -> Outcome {
        for _ in 0..2 {
            let file = self.new_file(clip, kind)?;
            match self.drive()?.put_small(&file, contents) {
                // The folder was deleted, or this file for good, which uses up its ID.
                Err(DriveError::Gone) => {
                    self.folder_until = None;
                    *slot(self.entry(&clip.id)?, kind) = None;
                }
                done => return done,
            }
        }
        Err(DriveError::Later("The folder on Google Drive can't be found.".into()))
    }

    /// Remembers that a finished video was deleted on Drive. It then stays deleted, unless the user
    /// chooses Upload.
    fn note_if_deleted(
        &mut self,
        id: &str,
        there: Outcome<metal_cloud::drive::RemoteFile>,
    ) -> Outcome<bool> {
        match there {
            Ok(file) if !file.trashed => return Ok(false),
            Ok(_) | Err(DriveError::Gone) => {}
            Err(e) => return Err(e),
        }
        self.entry(id)?.removed = true;
        self.save()?;
        Ok(true)
    }

    /// Once per clip each time the recorder runs, a few at a time.
    fn look_for_deleted(&mut self) -> Outcome {
        let unchecked = self.clips.iter().map(|f| f.clip.id.clone()).filter(|id| {
            !self.checked.contains(id) && self.entry_of(id).is_some_and(|c| c.done && !c.removed)
        });
        let unchecked: Vec<String> = unchecked.take(CHECKS_AT_ONCE).collect();
        if unchecked.is_empty() || self.watch.busy().is_some() {
            return Ok(());
        }
        for id in unchecked {
            if self.shared.interrupted() {
                break;
            }
            let video = self.entry(&id)?.video_id.clone().unwrap_or_default();
            let there = self.drive()?.file(&video);
            if matches!(there, Err(DriveError::Later(_))) {
                // Nothing the user is waiting for.
                break;
            }
            self.note_if_deleted(&id, there)?;
            self.checked.insert(id);
        }
        Ok(())
    }

    fn send_video(&mut self, found: &Found) -> Outcome {
        let (id, title) = (&found.clip.id, &found.clip.title);
        self.show(DriveActivity::Uploading { title: title.clone(), percent: 0, clip: id.clone() });
        let (path, size) = self.file_to_send(&found.clip)?;
        let drive = self.drive()?;
        let entry = self.entry(id)?;
        let started = entry.upload_address.clone().filter(|_| entry.upload_size == size);
        let address = match started {
            Some(address) => address,
            None => {
                let file = self.new_file(&found.clip, FileKind::Video)?;
                match drive.start_upload(&file, size) {
                    Ok(address) => {
                        let entry = self.entry(id)?;
                        entry.upload_address = Some(address.clone());
                        entry.upload_size = size;
                        self.save()?;
                        address
                    }
                    Err(DriveError::Exists) => return self.check_copy(&found.clip, &path, size, true),
                    Err(DriveError::Gone) => {
                        self.folder_until = None;
                        return Err(DriveError::Later("The folder on Google Drive can't be found.".into()));
                    }
                    Err(e) => return Err(e),
                }
            }
        };

        let (shared, watch) = (Arc::clone(&self.shared), &mut self.watch);
        let (mut first, mut last) = (None, 0);
        let uploaded = drive.upload(&address, &path, &mut |sent| {
            first.get_or_insert(sent);
            last = sent;
            let percent = (sent.min(size) * 100 / size.max(1)) as u8;
            shared.change(|s| {
                s.activity = DriveActivity::Uploading { title: title.clone(), percent, clip: id.clone() };
            });
            watch.keep_going()
        });
        if last > first.unwrap_or(0) {
            // It's getting somewhere, so the next try needn't wait as long.
            self.failures = 0;
        }
        match uploaded {
            Ok(()) | Err(DriveError::Exists) => self.check_copy(&found.clip, &path, size, false),
            Err(DriveError::Gone) => {
                // Google keeps an unfinished upload for a week. Starting again tells whether it was
                // finished after all.
                self.entry(id)?.upload_address = None;
                self.save()?;
                Err(DriveError::Later("Google Drive let go of an unfinished upload.".into()))
            }
            Err(DriveError::Failed(_)) if !path.exists() => Err(DriveError::Gone),
            Err(e) => Err(e),
        }
    }

    /// The upload is finished, or its ID was used before (`existed`): sees what's on Drive.
    fn check_copy(&mut self, clip: &ClipMetadata, path: &Path, size: u64, existed: bool) -> Outcome {
        let id = &clip.id;
        let video = self.file_id(id, FileKind::Video)?;
        let there = match self.drive()?.file(&video) {
            Ok(file) => Some(file),
            Err(DriveError::Gone) => None,
            Err(e) => return Err(e),
        };
        match there {
            Some(file) if !file.trashed => {
                let watch = &mut self.watch;
                let same = file.size == size && {
                    let md5 = md5_of(path, &mut || watch.keep_going()).map_err(|e| unreadable(path, &e))?;
                    md5.ok_or(DriveError::Cancelled)?.eq_ignore_ascii_case(&file.md5)
                };
                if same {
                    let entry = self.entry(id)?;
                    entry.done = true;
                    entry.removed = false;
                    self.finished(id)?;
                    at_normal_priority(|| tracing::info!("Clip {id} is on Google Drive ({size} bytes)"));
                    return Ok(());
                }
                // Can't be trusted, so the details have to name another video.
                self.forget_video(id)?;
                if self.different.insert(id.clone()) {
                    Err(DriveError::Cancelled)
                } else {
                    Err(DriveError::Failed("The copy on Google Drive came out different.".into()))
                }
            }
            None if !existed => {
                self.entry(id)?.upload_address = None;
                self.save()?;
                Err(DriveError::Later("Google Drive doesn't show the finished upload yet.".into()))
            }
            // It was finished, and the user has deleted it since.
            _ if self.entry(id)?.asked => {
                for kind in [FileKind::Details, FileKind::Picture] {
                    let Some(file) = slot(self.entry(id)?, kind).clone() else { continue };
                    match self.drive()?.file(&file) {
                        Ok(file) if !file.trashed => {}
                        Ok(_) | Err(DriveError::Gone) => {
                            let entry = self.entry(id)?;
                            *slot(entry, kind) = None;
                            entry.details_sent = None;
                            entry.picture_sent = None;
                        }
                        Err(e) => return Err(e),
                    }
                }
                self.folder_until = None;
                self.forget_video(id)?;
                Err(DriveError::Cancelled)
            }
            _ => {
                let entry = self.entry(id)?;
                entry.done = true;
                entry.removed = true;
                self.finished(id)
            }
        }
    }

    fn finished(&mut self, id: &str) -> Outcome {
        let entry = self.entry(id)?;
        entry.asked = false;
        entry.upload_address = None;
        self.checked.insert(id.to_string());
        self.save()?;
        let _ = std::fs::remove_file(self.copy_path(id));
        Ok(())
    }

    fn forget_video(&mut self, id: &str) -> Outcome {
        let entry = self.entry(id)?;
        entry.video_id = None;
        entry.upload_address = None;
        // The new ID has to be in the details before the video goes.
        self.sent.remove(id);
        self.save()
    }

    fn copies_dir(&self) -> PathBuf {
        self.state_path.with_file_name("uploading")
    }

    /// An ID comes from a file that anyone can write, so it isn't used as a name.
    fn copy_path(&self, id: &str) -> PathBuf {
        self.copies_dir().join(fingerprint(id.as_bytes())).with_extension("mp4")
    }

    /// Removes copies that aren't needed any more.
    fn clean_up(&self, needed: &HashSet<PathBuf>) {
        for file in std::fs::read_dir(self.copies_dir()).into_iter().flatten().flatten() {
            let path = file.path();
            let ours = path.extension().is_some_and(|e| e == "mp4" || e == "part");
            if ours && !needed.contains(&path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// The clip's own file and its size, or for one made of pieces a copy in the normal layout,
    /// which the phone can skip through.
    fn file_to_send(&mut self, clip: &ClipMetadata) -> Outcome<(PathBuf, u64)> {
        let video = &clip.file_path;
        let gone = |e: std::io::Error| unreadable(video, &e);
        let original = std::fs::metadata(video).map_err(gone)?;
        if !is_fragmented(video).map_err(gone)? {
            return Ok((video.clone(), original.len()));
        }
        let copy = self.copy_path(&clip.id);
        let changed = original.modified().map_err(gone)?;
        let made = |meta: &std::fs::Metadata| meta.modified().is_ok_and(|at| at >= changed);
        if let Some(meta) = std::fs::metadata(&copy).ok().filter(made) {
            return Ok((copy, meta.len()));
        }
        self.make_copy(video, original.len(), &copy)?;
        // An unfinished upload was of another copy.
        self.entry(&clip.id)?.upload_address = None;
        self.save()?;
        let size = std::fs::metadata(&copy).map_err(|e| unreadable(&copy, &e))?.len();
        Ok((copy, size))
    }

    fn make_copy(&mut self, video: &Path, size: u64, copy: &Path) -> Outcome {
        let failed = |what: &str| DriveError::Failed(format!("It couldn't be prepared: {what}."));
        let ffmpeg = self.ffmpeg.clone().ok_or_else(|| failed("ffmpeg.exe not found"))?;
        let dir = self.copies_dir();
        std::fs::create_dir_all(&dir).map_err(|e| failed(&e.to_string()))?;
        if free_space(&dir).is_some_and(|free| free < size.saturating_add(LOCAL_RESERVE)) {
            return Err(DriveError::Later("There's too little space on this PC to prepare a clip.".into()));
        }
        let part = copy.with_extension("part");
        // Opened here because FFmpeg wouldn't let the user rename or delete it meanwhile.
        let input = File::open(video).map_err(|e| unreadable(video, &e))?;
        let mut command = remux_command(&ffmpeg, Path::new("pipe:0"), &part);
        command.stdin(Stdio::from(input));
        let job = JobObject::new().map_err(|e| DriveError::Later(e.to_string()))?;
        let mut child = job.spawn_hidden(&mut command).map_err(|e| DriveError::Later(e.to_string()))?;
        unsafe {
            use std::os::windows::io::AsRawHandle;
            let _ = SetPriorityClass(HANDLE(child.as_raw_handle()), IDLE_PRIORITY_CLASS);
        }
        let done = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if !self.watch.keep_going() => {
                    job.stop();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(&part);
                    return Err(DriveError::Cancelled);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break false,
            }
        };
        if !done {
            let _ = std::fs::remove_file(&part);
            return Err(failed("the video may be damaged"));
        }
        std::fs::rename(&part, copy).map_err(|e| failed(&e.to_string()))
    }
}
