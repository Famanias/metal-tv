//! Exports and uploads, one at a time on their own thread, so closing the window to the tray
//! doesn't interrupt them.

use crate::share::http::SendError;
use crate::share::secrets::SecretStore;
use crate::share::{service_name, upload, Step};
use crate::drag_out::{drag_files, over_another_window};
use crate::editing::events_in;
use crate::recycle::recycle;
use crate::win_shell::{
    copy_files_to_clipboard, copy_text_to_clipboard, reveal_in_explorer, show_toast,
};
use metal_core::config::ToastCorner;
use metal_core::edit::{original_is_shareable, total_duration, BlurBox, EditList, MadeFrom, Private, Segment};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, EncoderKind, ExportRequest, TrackKind};
use metal_core::sanitize::resolve_unique_path;
use metal_core::share::ShareConfig;
use metal_core::sounds::{self, Sound, SoundSettings};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::animation::{render_edit_animation, AnimationFormat};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::export::{run_export, ExportError, UNFINISHED};
use metal_ffmpeg::import::import_video;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::{pick_best_encoder, probe_media};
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
    /// Not an export: a video from elsewhere is copied into the library. It's the only segment.
    Import,
}

#[derive(Debug, Clone)]
pub struct ExportJob {
    pub clip: ClipMetadata,
    /// `output_path` is chosen when the job starts, so waiting jobs can't pick the same name.
    pub request: ExportRequest,
    /// Make this instead of a video.
    pub animation: Option<AnimationFormat>,
    /// False without the recorder: nobody has checked yet which encoders work here.
    pub encoder_checked: bool,
    pub encoder_override: Option<EncoderKind>,
    pub library: PathBuf,
    pub then: Then,
    /// Where to announce an upload, or `None` to stay quiet.
    pub toast: Option<ToastCorner>,
    pub sounds: SoundSettings,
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
    exported: Option<Export>,
    ended: Option<Instant>,
}

/// A finished export, with what decides whether it may leave this PC.
#[derive(Debug, Clone, Default)]
pub struct Export {
    pub file: PathBuf,
    /// The clip it was made for, then every other video with a part in it.
    made_from: Vec<MadeFrom>,
}

impl Export {
    /// Whether it's still there and may leave this PC, now that the clip's volumes are `tracks`.
    pub fn is_shareable(&self, tracks: &[AudioTrack]) -> bool {
        let heard = |t: &AudioTrack| self.made_from.iter().any(|m| m.heard.contains(&t.kind));
        self.file.exists()
            && check_may_leave(self).is_ok()
            && !tracks.iter().any(|t| t.volume() == 0.0 && heard(t))
    }
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    last_id: u64,
    working: bool,
    exports_made: u64,
}

/// Moves a file to the Recycle Bin and says where it is now.
pub type Recycle = fn(&Path) -> std::io::Result<PathBuf>;

/// What the app does with files and links outside its window. Replaced in tests, which must leave
/// the clipboard and screen alone.
#[derive(Clone, Copy)]
pub struct Desktop {
    pub copy_text: fn(&str) -> Result<(), String>,
    pub copy_files: fn(&[PathBuf]) -> Result<(), String>,
    pub drag_files: fn(&[PathBuf]),
    pub over_another_window: fn() -> bool,
    pub recycle: Recycle,
    pub show_file: fn(&Path) -> Result<(), String>,
    /// Corner, title, subtitle, key to press next, whether it failed.
    pub toast: fn(ToastCorner, &str, &str, &str, bool),
    pub play: fn(&SoundSettings, Sound),
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            copy_text: copy_text_to_clipboard,
            copy_files: copy_files_to_clipboard,
            drag_files,
            over_another_window,
            recycle,
            show_file: reveal_in_explorer,
            toast: show_toast,
            play: sounds::play,
        }
    }
}

#[derive(Clone)]
pub struct JobQueue {
    queue: Arc<Mutex<Queue>>,
    secrets: SecretStore,
    pub desktop: Desktop,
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
        queue.jobs.iter().any(|j| {
            let uses = j.work.request.segments.iter().any(|s| s.source == video);
            j.ended.is_none() && (uses || j.work.clip.file_path == video)
        })
    }

    /// A finished video of exactly these parts of a clip, with these boxes hidden and at these
    /// volumes, that may still leave this PC.
    pub fn export_of(
        &self,
        clip_id: &str,
        parts: &[Segment],
        blur: &[BlurBox],
        tracks: &[AudioTrack],
    ) -> Option<Export> {
        let queue = self.lock();
        let same = |j: &&Job| {
            let made = &j.work.request;
            j.work.clip.id == clip_id
                && j.work.animation.is_none()
                && made.segments == parts
                && made.blur == blur
                && made.tracks == tracks
        };
        let mut made = queue.jobs.iter().rev().filter(same).filter_map(|j| j.exported.as_ref());
        made.find(|e| e.is_shareable(tracks)).cloned()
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
                SendError::Failed(why) | SendError::Unconfirmed(why) => JobState::Failed(why),
            });
        if let (Then::Share(_), Some(corner)) = (&work.then, work.toast) {
            let title = work.clip.title.as_str();
            match &state {
                JobState::Done { .. } => (self.desktop.toast)(corner, "Link copied", title, "Ctrl+V", false),
                JobState::Failed(why) => (self.desktop.toast)(corner, "Upload failed", why, "", true),
                _ => {}
            }
        }
        // Several in a row only say once that they're done.
        let more = self.lock().jobs.iter().any(|j| j.state == JobState::Waiting);
        let sound = match (&state, &work.then) {
            (JobState::Failed(_), _) => Some(Sound::Failed),
            (JobState::Done { .. }, _) if more => None,
            (JobState::Done { .. }, Then::Share(_)) => Some(Sound::Uploaded),
            (JobState::Done { .. }, Then::Import) => Some(Sound::Imported),
            (JobState::Done { .. }, _) => Some(Sound::Finished),
            _ => None,
        };
        if let Some(sound) = sound {
            (self.desktop.play)(&work.sounds, sound);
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
        exported: Option<Export>,
    ) -> Result<JobState, SendError> {
        let failed = SendError::Failed;
        let progress = |doing: String, fraction: f32| {
            self.with_job(id, |job| job.state = JobState::Running { doing, fraction });
            !cancel.load(Ordering::Relaxed)
        };
        if work.then == Then::Import {
            import(work, |fraction| progress("Importing".into(), fraction))?;
            self.lock().exports_made += 1;
            return Ok(JobState::Done { message: "Added to your library".into(), link: None });
        }
        let reusable = |e: &Export| e.file.is_file() && check_may_leave(e).is_ok();
        let export = match exported.filter(reusable) {
            Some(export) => export,
            None => {
                let export = export(work, |fraction| progress("Exporting".into(), fraction))?;
                let mut queue = self.lock();
                queue.exports_made += 1;
                if let Some(job) = queue.jobs.iter_mut().find(|j| j.id == id) {
                    job.exported = Some(export.clone());
                }
                export
            }
        };
        let done = |message: String, link| Ok(JobState::Done { message, link });
        if work.then == Then::Keep {
            return done("Saved to your exports folder".into(), None);
        }
        check_may_leave(&export).map_err(failed)?;
        let file = export.file;
        let Then::Share(share) = &work.then else {
            (self.desktop.copy_files)(std::slice::from_ref(&file)).map_err(failed)?;
            let what = match work.animation {
                Some(AnimationFormat::Gif) => "GIF",
                Some(AnimationFormat::Webp) => "WebP",
                None => "Video",
            };
            return done(format!("{what} copied. Paste it with Ctrl+V."), None);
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

/// Copies the video into the library and lists it there. The original stays where it is.
fn import(work: &ExportJob, on_progress: impl Fn(f32) -> bool) -> Result<(), SendError> {
    let failed = SendError::Failed;
    let source = &work.clip.file_path;
    if !original_is_shareable(source) || FsLibraryStore::private_since(source).is_some() {
        // The note of what's hidden doesn't come along, so the copy would show it.
        let why = "Parts of this clip are hidden or muted. Export it first, then import the export.";
        return Err(failed(why.into()));
    }
    let paths = discover_ffmpeg().map_err(|e| failed(e.to_string()))?;
    let job = JobObject::new().map_err(|e| failed(e.to_string()))?;
    let folder = work.library.join(FsLibraryStore::IMPORTS_DIR);
    let file = resolve_unique_path(&folder, &work.clip.title, "mp4");
    let encoder = || match work.encoder_checked {
        true => work.request.encoder,
        false => pick_best_encoder(&paths, work.encoder_override),
    };
    import_video(&paths, &job, source, &file, encoder, &mut |p| on_progress(p.fraction)).map_err(|e| match e {
        ExportError::Cancelled => SendError::Cancelled,
        ExportError::Failed(_) => failed("This video can't be converted.".into()),
        ExportError::Probe(_) => failed("This file isn't a video that can be read.".into()),
        e => failed(format!("Import failed: {e}")),
    })?;
    let mut listed = ClipMetadata { created_at: chrono::Utc::now(), file_path: file.clone(), ..work.clip.clone() };
    if let Ok(probe) = probe_media(&paths, &file) {
        (listed.width, listed.height, listed.fps) = (probe.width, probe.height, probe.fps);
        listed.duration_secs = probe.duration_secs;
        listed.tracks = probe.tracks;
    }
    let _ = FsLibraryStore::new(work.library.clone()).save_sidecar(&listed);
    Ok(())
}

/// The saved edit of each of these videos. An error if one can't be read, because there's no
/// telling what it hides. The same goes for a video that's gone: its edit may have moved with it.
fn saved_edits(videos: &[PathBuf]) -> Result<Vec<EditList>, String> {
    let read = |video: &PathBuf| {
        still_there(video)?;
        EditList::load(video).map_err(|_| UNREADABLE.into())
    };
    videos.iter().map(read).collect()
}

const UNREADABLE: &str = "What's hidden in this clip can't be read. Hide the parts again.";

fn still_there(video: &Path) -> Result<(), String> {
    match video.exists() {
        true => Ok(()),
        false => Err("A clip in this video was renamed or deleted. Share it again.".into()),
    }
}

/// Everything that's copied, uploaded or shown for sharing passes through here first, with the
/// exact file that will leave the app. Exports leave out what the saved edits hid and muted at the
/// time; if one now hides or mutes something else, the file may give away what it shouldn't.
fn check_may_leave(export: &Export) -> Result<(), String> {
    if !FsLibraryStore::is_export(&export.file) {
        return Err("Only exported videos can be shared.".into());
    }
    for made in &export.made_from {
        still_there(&made.video)?;
        match made.private_now() {
            None => {}
            Some(Private::Unreadable) => return Err(UNREADABLE.into()),
            Some(Private::Hidden) => {
                return Err("The hidden parts were changed. Try again to export it with them.".into());
            }
            Some(Private::Muted) => {
                return Err("Sound was muted since. Try again to export it without.".into());
            }
        }
        // It may be an older export itself. Exporting that again can't take anything out.
        match FsLibraryStore::private_since(&made.video) {
            None => {}
            Some(Private::Muted) if made.heard.is_empty() => {}
            Some(_) => {
                return Err("This was made from an older export, and something in that was hidden or \
                            muted since. Share the clip it came from instead."
                    .into());
            }
        }
    }
    Ok(())
}

/// Removes what an export left when the app or the PC went down in the middle of it.
fn remove_unfinished(exports: &Path) {
    for entry in std::fs::read_dir(exports).into_iter().flatten().flatten() {
        // One that's still being written is locked, so it stays.
        if entry.path().extension().is_some_and(|e| e == UNFINISHED) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The clips in an export, with those in the exports it was made from.
fn every_clip_in(export: &Export) -> Vec<MadeFrom> {
    let mut all = export.made_from.clone();
    for made in &export.made_from {
        let earlier = FsLibraryStore::made_from(&made.video).into_iter();
        let silent = made.heard.is_empty();
        all.extend(earlier.map(|m| MadeFrom { heard: if silent { vec![] } else { m.heard }, ..m }));
    }
    all
}

/// Makes the export and lists it in the library. Nothing is left behind if it doesn't finish.
fn export(work: &ExportJob, mut on_progress: impl FnMut(f32) -> bool) -> Result<Export, SendError> {
    let failed = |e: String| SendError::Failed(e);
    let paths = discover_ffmpeg().map_err(|_| failed("ffmpeg.exe not found".into()))?;
    let job = JobObject::new().map_err(|e| failed(format!("Export failed: {e}")))?;
    let clip = &work.clip;
    let dir = work.library.join(FsLibraryStore::EXPORTS_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| failed(format!("Couldn't make the exports folder: {e}")))?;
    remove_unfinished(&dir);
    let ending = work.animation.map_or("mp4", AnimationFormat::extension);
    let file = resolve_unique_path(&dir, &format!("{}_export", clip.title), ending);

    let mut sources = vec![clip.file_path.clone()];
    for segment in &work.request.segments {
        if !sources.contains(&segment.source) {
            sources.push(segment.source.clone());
        }
    }
    let edits = saved_edits(&sources).map_err(failed)?;
    let mut request = ExportRequest { output_path: file.clone(), ..work.request.clone() };
    // What the clip's edit hides and mutes goes for every part, joined ones too. It may have been
    // changed after this was queued.
    let silent = edits[0].silent();
    request.tracks.iter_mut().for_each(|t| t.muted |= silent.contains(&t.kind));
    let added = edits[0].blur.iter().filter(|b| !work.request.blur.contains(b));
    request.blur.extend(added);
    let made_from = sources.into_iter().zip(edits).map(|(video, edit)| {
        let silent = edit.silent();
        // Animations have no sound.
        let tracks = request.tracks.iter().filter(|t| work.animation.is_none() && t.volume() > 0.0);
        let heard = tracks.map(|t| t.kind).filter(|kind| !silent.contains(kind)).collect();
        MadeFrom { video, hidden: [&request.blur[..], &edit.blur].concat(), heard }
    });
    let made = Export { file: file.clone(), made_from: made_from.collect() };
    if work.then != Then::Keep {
        check_may_leave(&made).map_err(failed)?;
    }

    if !on_progress(0.0) {
        return Err(SendError::Cancelled);
    }
    let result = if let Some(format) = work.animation {
        let (parts, blur) = (&request.segments, &request.blur);
        render_edit_animation(&paths, &job, parts, blur, request.frame, &file, format, &mut |p| {
            on_progress(p.fraction)
        })
    } else {
        let encoder = || match work.encoder_checked {
            true => request.encoder,
            false => pick_best_encoder(&paths, work.encoder_override),
        };
        run_export(&paths, &job, &request, encoder, |p| on_progress(p.fraction))
    };
    if let Err(e) = result {
        return Err(match e {
            ExportError::Cancelled => SendError::Cancelled,
            ExportError::Failed(_) => failed("FFmpeg couldn't export this clip.".into()),
            e => failed(format!("Export failed: {e}")),
        });
    }
    if work.animation.is_some() {
        return Ok(made);
    }
    let mut listed = ClipMetadata {
        id: uuid::Uuid::new_v4().to_string(),
        title: format!("{} (export)", clip.title),
        created_at: chrono::Utc::now(),
        duration_secs: total_duration(&request.segments),
        file_path: file.clone(),
        thumbnail_path: None,
        // Exports mix every track into one.
        tracks: vec![AudioTrack::new(TrackKind::Mix, 0)],
        is_full_recording: false,
        favorite: false,
        is_new: false,
        // Notes stay with the clip: this copy is made to be given away.
        note: String::new(),
        events: events_in(&request.segments, clip),
        // The other clips in it may be from somewhere else.
        map: if request.segments.iter().all(|s| s.source == clip.file_path) { clip.map.clone() } else { String::new() },
        made_by_us: true,
        made_from: every_clip_in(&made),
        ..clip.clone()
    };
    // A joined, vertical or smaller export no longer has the clip's own size.
    if let Ok(probe) = probe_media(&paths, &file) {
        (listed.width, listed.height, listed.fps) = (probe.width, probe.height, probe.fps);
        listed.duration_secs = probe.duration_secs;
    }
    let _ = FsLibraryStore::new(work.library.clone()).save_sidecar(&listed);
    Ok(made)
}
