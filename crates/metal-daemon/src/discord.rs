//! Posts new clips to the user's Discord channel by themselves, on a thread of its own.
//!
//! What leaves this PC is always a new file, made from the clip as it's edited at that moment, so
//! hidden parts and muted sound stay here. A clip is posted at most once: when it isn't clear
//! whether a post arrived, it isn't sent again.

use crate::uploader::{walk, Busy};
use metal_cloud::http::SendError;
use metal_cloud::secrets::SecretStore;
use metal_cloud::share::{check_setup, upload, Step};
use metal_core::config::AppConfig;
use metal_core::edit::{write_whole, EditList, Segment};
use metal_core::games::GameDetector;
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, DriveActivity, EncoderKind, ExportRequest, ExportTarget, PostStatus};
use metal_core::sanitize::sanitize_filename_segment;
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::export::{run_export, ExportError};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::{pick_best_encoder, probe_media};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

const RETRY_FIRST: Duration = Duration::from_secs(60);
const RETRY_LONGEST: Duration = Duration::from_secs(30 * 60);
/// Failed posts before a clip is given up.
const MAX_TRIES: u32 = 10;
const A_LONG_TIME: Duration = Duration::from_secs(3600);
/// Tracks the exporter mixes: the full mix, or the game, voice chat and microphone.
const MAX_TRACKS: usize = 4;

/// Says that something went wrong: title and details.
pub type Announce = Box<dyn Fn(&AppConfig, &str, &str) + Send>;

pub struct Setup {
    /// The list of waiting clips and the files made for posting go beside it.
    pub config_path: PathBuf,
    pub config: AppConfig,
    pub ffmpeg: Option<FfmpegPaths>,
    pub secrets: SecretStore,
    pub busy: Busy,
    /// How often `busy` is asked, also while a clip is being posted.
    pub check_every: Duration,
    pub announce: Announce,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Waiting {
    /// `ClipMetadata::id`, which stays the same when the clip is renamed.
    id: String,
    path: PathBuf,
    #[serde(skip)]
    tries: u32,
    /// Being uploaded. Left out of the saved list, so a crash can't make it post twice.
    #[serde(skip)]
    sending: bool,
}

struct List {
    config: AppConfig,
    waiting: Vec<Waiting>,
}

struct Shared {
    list_path: PathBuf,
    list: Mutex<List>,
    status: Mutex<PostStatus>,
    /// The settings for posting changed, so whatever is under way starts over.
    changed: AtomicBool,
    stop: AtomicBool,
    thread: Mutex<Option<Thread>>,
}

impl Shared {
    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, list: &List) {
        let left: Vec<&Waiting> = list.waiting.iter().filter(|w| !w.sending).collect();
        let saved = if left.is_empty() {
            match std::fs::remove_file(&self.list_path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            let json = serde_json::to_string_pretty(&left).map_err(std::io::Error::other);
            json.and_then(|json| write_whole(&self.list_path, &json))
        };
        if let Err(e) = saved {
            tracing::warn!("The list of clips for Discord can't be saved: {e}");
        }
    }

    fn change_list(&self, change: impl FnOnce(&mut Vec<Waiting>)) {
        let mut list = self.list();
        change(&mut list.waiting);
        self.save(&list);
    }

    fn change_status(&self, change: impl FnOnce(&mut PostStatus)) {
        change(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner));
    }

    fn wake(&self) {
        if let Some(thread) = &*self.thread.lock().unwrap_or_else(PoisonError::into_inner) {
            thread.unpark();
        }
    }
}

/// Takes clips that were just saved. Also works after the poster stopped: they're posted the next
/// time the recorder runs.
#[derive(Clone)]
pub struct NewClips(Arc<Shared>);

impl NewClips {
    pub fn add(&self, clip: &ClipMetadata) {
        if clip.is_full_recording {
            return;
        }
        let mut list = self.0.list();
        if !list.config.share.posts_new_clips() {
            return;
        }
        let (id, path) = (clip.id.clone(), clip.file_path.clone());
        list.waiting.push(Waiting { id, path, tries: 0, sending: false });
        self.0.save(&list);
        drop(list);
        self.0.wake();
    }
}

/// The recorder's end. Nothing here waits, except `finish`.
pub struct Poster {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Poster {
    pub fn start(setup: Setup) -> Self {
        let (mut queue, mut poster) = Queue::new(setup);
        let thread = std::thread::Builder::new().name("discord".into()).spawn(move || queue.run());
        poster.thread = thread.ok();
        *poster.shared.thread.lock().unwrap_or_else(PoisonError::into_inner) =
            poster.thread.as_ref().map(|t| t.thread().clone());
        poster
    }

    pub fn new_clips(&self) -> NewClips {
        NewClips(Arc::clone(&self.shared))
    }

    pub fn configure(&self, config: &AppConfig) {
        let mut list = self.shared.list();
        let share_changed = list.config.share != config.share;
        list.config = config.clone();
        if !config.share.posts_new_clips() && !list.waiting.is_empty() {
            // Turning it on again another day mustn't post what the user has forgotten about.
            list.waiting.clear();
            self.shared.save(&list);
        }
        drop(list);
        if share_changed {
            self.shared.changed.store(true, Ordering::SeqCst);
        }
        self.shared.wake();
    }

    pub fn status(&self) -> PostStatus {
        self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn ask_to_stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake();
    }

    /// Stops, but doesn't wait long for a line that hangs.
    pub fn finish(self) {
        self.ask_to_stop();
        let until = Instant::now() + Duration::from_secs(2);
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Why a clip wasn't posted.
#[derive(Debug, PartialEq)]
enum Trouble {
    /// The recorder closes, a game opened, or the clip or a setting changed. It starts over.
    Interrupted,
    /// The clip was deleted.
    Gone,
    /// May work later.
    Later(String),
    /// Won't work with this clip.
    Never(String),
}

/// Posts one clip at a time. `step` does the next thing, so tests need no thread or clock.
pub struct Queue {
    shared: Arc<Shared>,
    ffmpeg: Option<FfmpegPaths>,
    secrets: SecretStore,
    busy: Busy,
    check_every: Duration,
    announce: Announce,
    /// Files made for posting. Nothing stays in there.
    folder: PathBuf,
    /// Failures in a row.
    failures: u32,
    /// Nothing is tried until then.
    pause: Option<Instant>,
}

impl Queue {
    pub fn new(setup: Setup) -> (Self, Poster) {
        let list_path = setup.config_path.with_file_name("discord.json");
        let folder = setup.config_path.with_file_name("discord-upload");
        // Left by a crash.
        let _ = std::fs::remove_dir_all(&folder);
        let waiting = match std::fs::read_to_string(&list_path) {
            Ok(json) => serde_json::from_str(&json).unwrap_or_else(|e| {
                tracing::warn!("The list of clips for Discord is damaged: {e}");
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        let shared = Arc::new(Shared {
            list_path,
            list: Mutex::new(List { config: setup.config.clone(), waiting }),
            status: Mutex::default(),
            changed: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            thread: Mutex::new(None),
        });
        let poster = Poster { shared: Arc::clone(&shared), thread: None };
        // Clears the list if it was turned off meanwhile.
        poster.configure(&setup.config);
        let queue = Self {
            shared,
            ffmpeg: setup.ffmpeg,
            secrets: setup.secrets,
            busy: setup.busy,
            check_every: setup.check_every,
            announce: setup.announce,
            folder,
            failures: 0,
            pause: None,
        };
        (queue, poster)
    }

    fn run(&mut self) {
        let shared = Arc::clone(&self.shared);
        while !shared.stop.load(Ordering::SeqCst) {
            let work = std::panic::AssertUnwindSafe(|| self.step(Instant::now()));
            let wait = std::panic::catch_unwind(work).unwrap_or_else(|_| {
                // Whatever it was, it mustn't happen for ever.
                shared.list().waiting.retain(|w| !w.sending);
                A_LONG_TIME
            });
            // Returns at once if something woke this thread meanwhile.
            std::thread::park_timeout(wait);
        }
    }

    /// Posts the next clip, if it's time. Returns how long to wait before the next step.
    pub fn step(&mut self, now: Instant) -> Duration {
        if self.shared.changed.swap(false, Ordering::SeqCst) {
            // The user may have fixed what was wrong.
            self.pause = None;
            self.failures = 0;
            self.shared.change_status(|s| s.problem = None);
        }
        let (config, next) = {
            let list = self.shared.list();
            (list.config.clone(), list.waiting.first().cloned())
        };
        if !config.share.posts_new_clips() {
            self.shared.change_status(|s| *s = PostStatus::default());
            return A_LONG_TIME;
        }
        let Some(next) = next else {
            self.show(DriveActivity::Idle);
            return A_LONG_TIME;
        };
        if let Some(until) = self.pause.filter(|until| now < *until) {
            self.show(DriveActivity::Waiting { why: "to try again".into() });
            return until - now;
        }
        self.pause = None;
        let detector = GameDetector::from_embedded(&config.custom_game_exes);
        if let Some(why) = (self.busy)(&detector) {
            self.show(DriveActivity::Waiting { why });
            return self.check_every;
        }

        let result = self.post(&config, &detector, &next);
        let _ = std::fs::remove_dir_all(&self.folder);
        match result {
            Ok(title) => {
                tracing::info!("Posted to Discord: {title}");
                self.failures = 0;
                self.forget(&next.id);
                self.shared.change_status(|s| s.problem = None);
            }
            Err(Trouble::Gone) => self.forget(&next.id),
            Err(Trouble::Interrupted) => self.put_back(&next.id, false),
            Err(Trouble::Never(why)) => {
                self.forget(&next.id);
                self.failed(&config, why);
            }
            Err(Trouble::Later(why)) => {
                let wait = RETRY_FIRST * 2u32.pow(self.failures.min(5));
                self.failures += 1;
                self.pause = Some(now + wait.min(RETRY_LONGEST));
                if next.tries + 1 >= MAX_TRIES {
                    self.forget(&next.id);
                } else {
                    self.put_back(&next.id, true);
                }
                self.failed(&config, why);
            }
        }
        Duration::ZERO
    }

    /// Remembers what went wrong, and says so unless it did already.
    fn failed(&self, config: &AppConfig, why: String) {
        tracing::warn!("Not posted to Discord: {why}");
        let mut news = false;
        self.shared.change_status(|s| {
            news = s.problem.as_ref() != Some(&why);
            s.problem = Some(why.clone());
        });
        if news {
            (self.announce)(config, "Not Posted to Discord", &why);
        }
    }

    fn show(&self, activity: DriveActivity) {
        let left = self.shared.list().waiting.len() as u32;
        self.shared.change_status(|s| (s.activity, s.left) = (activity, left));
    }

    fn forget(&self, id: &str) {
        self.shared.change_list(|waiting| waiting.retain(|w| w.id != id));
    }

    /// It wasn't posted, so it's still waiting. After a failure the others go first.
    fn put_back(&self, id: &str, failed: bool) {
        self.shared.change_list(|waiting| {
            let Some(i) = waiting.iter().position(|w| w.id == id) else { return };
            waiting[i].sending = false;
            if failed {
                waiting[i].tries += 1;
                waiting[i..].rotate_left(1);
            }
        });
    }

    fn post(&mut self, config: &AppConfig, detector: &GameDetector, next: &Waiting) -> Result<String, Trouble> {
        let load = || self.secrets.load(config.share.service).map(Option::unwrap_or_default);
        let secret = load().map_err(Trouble::Later)?;
        check_setup(&config.share, &secret).map_err(Trouble::Later)?;
        let ffmpeg = self.ffmpeg.clone().ok_or_else(|| Trouble::Never("ffmpeg.exe not found.".into()))?;
        let clip = find(next, &config.clips_dir)?;

        let (shared, title) = (Arc::clone(&self.shared), clip.title.clone());
        let left = shared.list().waiting.len() as u32;
        let (busy, check_every) = (&mut self.busy, self.check_every);
        let mut busy_at = Instant::now() + check_every;
        let mut keep_going = |fraction: f32| {
            let activity = DriveActivity::Uploading {
                title: title.clone(),
                percent: (fraction * 100.0) as u8,
                clip: clip.id.clone(),
            };
            shared.change_status(|s| (s.activity, s.left) = (activity, left));
            if shared.stop.load(Ordering::SeqCst) || shared.changed.load(Ordering::SeqCst) {
                return false;
            }
            if Instant::now() < busy_at {
                return true;
            }
            let free = busy(detector).is_none();
            busy_at = Instant::now() + check_every;
            free
        };

        let name = sanitize_filename_segment(&clip.title);
        let file = self.folder.join(format!("{name}.mp4"));
        let (request, edits) = export_of(&clip, &ffmpeg, &file)?;
        let job = JobObject::in_background().map_err(|e| Trouble::Later(e.to_string()))?;
        let encoder = || pick_best_encoder(&ffmpeg, config.encoder_override);
        // Making the file is the first half.
        let made = run_export(&ffmpeg, &job, &request, encoder, |p| keep_going(p.fraction * 0.5));
        made.map_err(|e| match e {
            ExportError::Cancelled => Trouble::Interrupted,
            // It may have been deleted or renamed meanwhile.
            _ if !clip.file_path.exists() => Trouble::Interrupted,
            ExportError::Io(e) => Trouble::Later(format!("The clip couldn't be prepared: {e}.")),
            e => Trouble::Never(format!("{title} couldn't be prepared: {e}.")),
        })?;

        // From here on, a crash leaves it unposted rather than posting it twice.
        shared.change_list(|waiting| {
            waiting.iter_mut().filter(|w| w.id == next.id).for_each(|w| w.sending = true);
        });
        // Something may have been hidden or muted while the file was being made.
        if !edits.iter().all(|(video, edit)| video.exists() && EditList::load(video).is_ok_and(|now| now == *edit)) {
            return Err(Trouble::Interrupted);
        }
        let sent = upload(&config.share, &secret, &file, &title, &mut |step| match step {
            Step::Uploading(sent) => keep_going(0.5 + sent * 0.5),
            Step::Waiting => keep_going(0.5),
        });
        match sent {
            Ok(_) => Ok(title),
            Err(SendError::Cancelled) => Err(Trouble::Interrupted),
            Err(SendError::Failed(why)) => Err(Trouble::Later(why)),
            Err(SendError::Unconfirmed(why)) => {
                Err(Trouble::Never(format!("{title} may not have arrived, so check the channel. {why}")))
            }
        }
    }
}

/// The clip as it is now, also if it was renamed since.
fn find(waiting: &Waiting, library: &Path) -> Result<ClipMetadata, Trouble> {
    let is_it = |path: &Path| {
        let clip = FsLibraryStore::saved_details(path).filter(|clip| clip.id == waiting.id)?;
        // The details can still have an old path in them.
        Some(ClipMetadata { file_path: path.to_path_buf(), ..clip })
    };
    if waiting.path.exists() {
        if let Some(clip) = is_it(&waiting.path) {
            return Ok(clip);
        }
    }
    // The library may be on a drive that's unplugged, which doesn't mean the clip is gone.
    let files = walk(library).map_err(|e| Trouble::Later(format!("The clips folder can't be read: {e}.")))?;
    files.keys().find_map(|path| is_it(path)).ok_or(Trouble::Gone)
}

type Edits = Vec<(PathBuf, EditList)>;

/// What to make: the clip as it's trimmed, cut and turned down in the editor. `run_export` hides and
/// mutes what the saved edits of the clip and of every joined one say. Also returns those edits.
fn export_of(clip: &ClipMetadata, ffmpeg: &FfmpegPaths, file: &Path) -> Result<(ExportRequest, Edits), Trouble> {
    let video = &clip.file_path;
    let load = |video: &Path| {
        EditList::load(video).map_err(|_| {
            Trouble::Never(format!("What's hidden in {} can't be read. Hide the parts again.", clip.title))
        })
    };
    let edit = load(video)?;
    let (mut secs, mut tracks) = (clip.duration_secs, clip.tracks.clone());
    if secs <= 0.0 || tracks.is_empty() {
        let probe = probe_media(ffmpeg, video)
            .map_err(|_| Trouble::Never(format!("{} can't be read.", clip.title)))?;
        (secs, tracks) = (probe.duration_secs, probe.tracks);
    }
    let segments = match edit.trim {
        _ if !edit.segments.is_empty() => edit.segments.clone(),
        Some((start, end)) if start.max(0.0) < end.min(secs) => {
            vec![Segment::new(video, start.max(0.0), end.min(secs))]
        }
        _ => vec![Segment::new(video, 0.0, secs)],
    };

    let mut edits = vec![(video.clone(), edit)];
    for segment in &segments {
        if !edits.iter().any(|(source, _)| *source == segment.source) {
            edits.push((segment.source.clone(), load(&segment.source)?));
            // A joined clip can have a kind of sound that this one doesn't.
            for track in FsLibraryStore::listed_tracks(&segment.source) {
                if tracks.len() < MAX_TRACKS && !tracks.iter().any(|t| t.kind == track.kind) {
                    tracks.push(track);
                }
            }
        }
    }
    if edits.iter().any(|(source, _)| FsLibraryStore::private_since(source).is_some()) {
        let why = "has a part from an older export, and something in that was hidden or muted since";
        return Err(Trouble::Never(format!("{} {why}.", clip.title)));
    }
    let own = &edits[0].1;
    let tracks = tracks.into_iter().map(|t| own.with_volume(AudioTrack::new(t.kind, t.stream))).collect();
    let request = ExportRequest {
        segments,
        output_path: file.to_path_buf(),
        target: ExportTarget::Discord20Mb,
        tracks,
        frame: Default::default(),
        // Goes for joined parts too, as in the app.
        blur: own.blur.clone(),
        encoder: EncoderKind::CpuX264, // Not used: `run_export` asks for one.,
    };
    Ok((request, edits))
}
