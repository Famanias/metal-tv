//! Exports and uploads, one at a time on their own thread, so closing the window to the tray
//! doesn't interrupt them.

use crate::share::http::SendError;
use crate::share::secrets::SecretStore;
use crate::share::{service_name, upload, Step};
use crate::views::viewer::events_between;
use crate::win_shell::{copy_file_to_clipboard_hdrop, copy_text_to_clipboard, show_toast};
use metal_core::config::ToastCorner;
use metal_core::library::FsLibraryStore;
use metal_core::models::{EncoderKind, AudioTrack, ClipMetadata, ExportRequest, TrackKind};
use metal_core::sanitize::resolve_unique_path;
use metal_core::share::ShareConfig;
use metal_core::traits::LibraryStore;
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::export::{run_export, ExportError};
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::pick_best_encoder;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a finished job stays listed when there's nothing left to do with it.
const LINGER: Duration = Duration::from_secs(6);

/// What happens to the exported file.
#[derive(Debug, Clone, PartialEq)]
pub enum Then {
    Keep,
    CopyFile,
    Share(ShareConfig),
}

#[derive(Debug, Clone)]
pub struct ExportJob {
    pub clip: ClipMetadata,
    /// `output_path` is chosen when the job starts, so waiting jobs can't pick the same name.
    pub request: ExportRequest,
    /// False without the recorder: nobody has checked yet which encoders work here.
    pub encoder_checked: bool,
    pub encoder_override: Option<EncoderKind>,
    pub library: PathBuf,
    pub then: Then,
    /// Where to announce an upload, or `None` to stay quiet.
    pub toast: Option<ToastCorner>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Waiting,
    Running { doing: String, fraction: f32 },
    Done { message: String, link: Option<String> },
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct JobView {
    pub id: u64,
    pub clip_id: String,
    pub title: String,
    pub state: JobState,
    /// The user asked for it to stop, and it's about to.
    pub cancelling: bool,
}

impl JobView {
    pub fn is_active(&self) -> bool {
        matches!(self.state, JobState::Waiting | JobState::Running { .. })
    }
}

struct Job {
    id: u64,
    work: Arc<ExportJob>,
    state: JobState,
    cancel: Arc<AtomicBool>,
    /// The finished export, so trying an upload again doesn't encode the clip again.
    exported: Option<PathBuf>,
    ended: Option<Instant>,
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    last_id: u64,
    working: bool,
    exports_made: u64,
}

/// What a finished job does outside the app. Replaced in tests, which must leave the clipboard
/// and screen alone.
#[derive(Clone, Copy)]
pub struct Desktop {
    pub copy_text: fn(&str) -> Result<(), String>,
    pub copy_file: fn(&Path) -> Result<(), String>,
    /// Corner, title, subtitle, key to press next, whether it failed.
    pub toast: fn(ToastCorner, &str, &str, &str, bool),
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            copy_text: copy_text_to_clipboard,
            copy_file: copy_file_to_clipboard_hdrop,
            toast: show_toast,
        }
    }
}

#[derive(Clone)]
pub struct JobQueue {
    queue: Arc<Mutex<Queue>>,
    secrets: SecretStore,
    desktop: Desktop,
}

impl JobQueue {
    pub fn new(secrets: SecretStore, desktop: Desktop) -> Self {
        Self { queue: Arc::default(), secrets, desktop }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_job(&self, id: u64, change: impl FnOnce(&mut Job)) {
        if let Some(job) = self.lock().jobs.iter_mut().find(|j| j.id == id) {
            change(job);
        }
    }

    pub fn add(&self, work: ExportJob) -> u64 {
        let mut queue = self.lock();
        queue.jobs.retain(|j| !matches!(j.state, JobState::Done { .. } | JobState::Cancelled));
        queue.last_id += 1;
        let id = queue.last_id;
        queue.jobs.push(Job {
            id,
            work: Arc::new(work),
            state: JobState::Waiting,
            cancel: Arc::default(),
            exported: None,
            ended: None,
        });
        self.start_worker(queue);
        id
    }

    /// Runs a job that failed or was cancelled again. An upload uses the sharing settings as they
    /// are now, since fixing them is often why it's tried again.
    pub fn retry(&self, id: u64, share: &ShareConfig) {
        let mut queue = self.lock();
        let ended = |j: &&mut Job| matches!(j.state, JobState::Failed(_) | JobState::Cancelled);
        if let Some(job) = queue.jobs.iter_mut().find(|j| j.id == id).filter(ended) {
            job.state = JobState::Waiting;
            job.cancel = Arc::default();
            job.ended = None;
            if let Then::Share(old) = &mut Arc::make_mut(&mut job.work).then {
                old.clone_from(share);
            }
            self.start_worker(queue);
        }
    }

    pub fn cancel(&self, id: u64) {
        self.with_job(id, |job| {
            job.cancel.store(true, Ordering::Relaxed);
            if job.state == JobState::Waiting {
                job.state = JobState::Cancelled;
                job.ended = Some(Instant::now());
            }
        });
    }

    pub fn cancel_all(&self) {
        let ids: Vec<u64> = self.lock().jobs.iter().map(|j| j.id).collect();
        for id in ids {
            self.cancel(id);
        }
    }

    /// Takes an ended job off the list.
    pub fn dismiss(&self, id: u64) {
        self.lock().jobs.retain(|j| j.id != id || j.ended.is_none());
    }

    pub fn list(&self) -> Vec<JobView> {
        let mut queue = self.lock();
        queue.jobs.retain(|j| {
            let nothing_left_to_do = matches!(
                j.state,
                JobState::Done { link: None, .. } | JobState::Cancelled
            );
            !(nothing_left_to_do && j.ended.is_some_and(|at| at.elapsed() > LINGER))
        });
        let view = |j: &Job| JobView {
            id: j.id,
            clip_id: j.work.clip.id.clone(),
            title: j.work.clip.title.clone(),
            state: j.state.clone(),
            cancelling: j.ended.is_none() && j.cancel.load(Ordering::Relaxed),
        };
        queue.jobs.iter().map(view).collect()
    }

    pub fn busy(&self) -> bool {
        self.lock().jobs.iter().any(|j| j.ended.is_none())
    }

    /// Whether a job still needs this video file where it is.
    pub fn needs(&self, video: &Path) -> bool {
        let queue = self.lock();
        queue.jobs.iter().any(|j| j.ended.is_none() && j.work.request.input_path == video)
    }

    /// Goes up with every finished export, so the library knows to reload.
    pub fn exports_made(&self) -> u64 {
        self.lock().exports_made
    }

    fn start_worker(&self, mut queue: MutexGuard<Queue>) {
        if !std::mem::replace(&mut queue.working, true) {
            let this = self.clone();
            std::thread::spawn(move || while this.run_next() {});
        }
    }

    /// Runs the first waiting job. Returns false, ending the worker, when there isn't one.
    fn run_next(&self) -> bool {
        let mut queue = self.lock();
        let Some(job) = queue.jobs.iter_mut().find(|j| j.state == JobState::Waiting) else {
            queue.working = false;
            return false;
        };
        job.state = JobState::Running { doing: "Starting".into(), fraction: 0.0 };
        let (id, work, cancel) = (job.id, Arc::clone(&job.work), Arc::clone(&job.cancel));
        let exported = job.exported.clone();
        drop(queue);

        let run = || self.run(id, &work, &cancel, exported);
        // One job that goes badly wrong mustn't leave the others waiting for ever.
        let state = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
            .unwrap_or_else(|_| Err(SendError::Failed("Something went wrong.".into())))
            .unwrap_or_else(|e| match e {
                SendError::Cancelled => JobState::Cancelled,
                SendError::Failed(why) => JobState::Failed(why),
            });
        if let (Then::Share(_), Some(corner)) = (&work.then, work.toast) {
            let title = work.clip.title.as_str();
            match &state {
                JobState::Done { .. } => (self.desktop.toast)(corner, "Link copied", title, "Ctrl+V", false),
                JobState::Failed(why) => (self.desktop.toast)(corner, "Upload failed", why, "", true),
                _ => {}
            }
        }
        self.with_job(id, |job| {
            job.state = state;
            job.ended = Some(Instant::now());
        });
        true
    }

    fn run(
        &self,
        id: u64,
        work: &ExportJob,
        cancel: &AtomicBool,
        exported: Option<PathBuf>,
    ) -> Result<JobState, SendError> {
        let failed = SendError::Failed;
        let progress = |doing: String, fraction: f32| {
            self.with_job(id, |job| job.state = JobState::Running { doing, fraction });
            !cancel.load(Ordering::Relaxed)
        };
        let file = match exported.filter(|f| f.is_file()) {
            Some(file) => file,
            None => {
                let file = export(work, |fraction| progress("Exporting".into(), fraction))?;
                let mut queue = self.lock();
                queue.exports_made += 1;
                if let Some(job) = queue.jobs.iter_mut().find(|j| j.id == id) {
                    job.exported = Some(file.clone());
                }
                file
            }
        };
        let done = |message: String, link| Ok(JobState::Done { message, link });
        if work.then == Then::Keep {
            return done("Saved to your exports folder".into(), None);
        }
        check_may_leave(work, &file).map_err(failed)?;
        let Then::Share(share) = &work.then else {
            (self.desktop.copy_file)(&file).map_err(failed)?;
            return done("Video copied. Paste it with Ctrl+V.".into(), None);
        };

        let secret = self.secrets.load(share.service).map_err(failed)?.unwrap_or_default();
        let service = service_name(share.service);
        let shared = upload(share, &secret, &file, &work.clip.title, &mut |step| match step {
            Step::Uploading(sent) => progress(format!("Uploading to {service}"), sent),
            Step::Waiting => progress(format!("Waiting for {service}"), 0.0),
        })?;
        let message = match (self.desktop.copy_text)(&shared.link) {
            Ok(()) => format!("Link copied. {}", shared.note),
            Err(_) => format!("Uploaded. {}", shared.note),
        };
        done(message, Some(shared.link))
    }
}

/// Every video that's copied or uploaded passes through here first, with the exact file that will
/// leave the app. This is the one place to refuse, for example when the clip needs blur and this
/// export was made without it.
fn check_may_leave(_work: &ExportJob, file: &Path) -> Result<(), String> {
    if FsLibraryStore::is_export(file) {
        Ok(())
    } else {
        Err("Only exported videos can be shared.".into())
    }
}

/// Makes the export and lists it in the library. Nothing is left behind if it doesn't finish.
fn export(work: &ExportJob, mut on_progress: impl FnMut(f32) -> bool) -> Result<PathBuf, SendError> {
    let failed = |e: String| SendError::Failed(e);
    let paths = discover_ffmpeg().map_err(|_| failed("ffmpeg.exe not found".into()))?;
    let job = JobObject::new().map_err(|e| failed(format!("Export failed: {e}")))?;
    let clip = &work.clip;
    let dir = work.library.join(FsLibraryStore::EXPORTS_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| failed(format!("Couldn't make the exports folder: {e}")))?;
    let file = resolve_unique_path(&dir, &format!("{}_export", clip.title), "mp4");
    let mut request = ExportRequest { output_path: file.clone(), ..work.request.clone() };
    if !work.encoder_checked {
        request.encoder = pick_best_encoder(&paths, work.encoder_override);
    }

    if !on_progress(0.0) {
        return Err(SendError::Cancelled);
    }
    if let Err(e) = run_export(&paths, &job, &request, |p| on_progress(p.fraction)) {
        let _ = std::fs::remove_file(&file);
        return Err(match e {
            ExportError::Cancelled => SendError::Cancelled,
            ExportError::Failed(_) => failed("FFmpeg couldn't export this clip.".into()),
            e => failed(format!("Export failed: {e}")),
        });
    }
    let listed = ClipMetadata {
        id: uuid::Uuid::new_v4().to_string(),
        title: format!("{} (export)", clip.title),
        created_at: chrono::Utc::now(),
        duration_secs: request.trim_end_secs - request.trim_start_secs,
        file_path: file.clone(),
        thumbnail_path: None,
        // Exports mix every track into one.
        tracks: vec![AudioTrack::new(TrackKind::Mix, 0)],
        is_full_recording: false,
        favorite: false,
        events: events_between(&clip.events, request.trim_start_secs, request.trim_end_secs),
        made_by_us: true,
        ..clip.clone()
    };
    let _ = FsLibraryStore::new(work.library.clone()).save_sidecar(&listed);
    Ok(file)
}
