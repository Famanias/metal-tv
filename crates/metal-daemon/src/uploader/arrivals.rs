//! Videos that were added on the phone: they come from Drive into the library, once.
//!
//! The phone uploads the details first and then the video, both marked `by=phone`. Once the video is
//! in the library, the same files on Drive become the PC's, and it's a clip like any other.

use super::{at_normal_priority, fingerprint, free_space, unreadable, Outcome, Queue, LOCAL_RESERVE, RETRY_LONGEST};
use chrono::Utc;
use metal_cloud::details::{ClipDetails, DETAILS_VERSION};
use metal_cloud::drive::{md5_of, DriveError, PhoneFile};
use metal_cloud::state::CloudClip;
use metal_core::edit::{EditList, Segment};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipKind, ClipMetadata, DriveActivity};
use metal_core::sanitize::{resolve_unique_path, sanitize_filename_segment};
use metal_core::traits::LibraryStore;
use metal_ffmpeg::discovery::FfmpegPaths;
use metal_ffmpeg::export::ExportError;
use metal_ffmpeg::import::import_video;
use metal_ffmpeg::job_object::JobObject;
use metal_ffmpeg::probe::{pick_best_encoder, probe_media};
use metal_ffmpeg::thumbnail::generate_thumbnail;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How often to ask what the phone made.
const ASK_EVERY: Duration = Duration::from_secs(60);

/// Why a video isn't brought in now.
enum Trouble {
    /// Something that stops everything, such as no connection.
    Drive(DriveError),
    /// Only this video. It stays on Drive, and is tried again later.
    Video(String),
}

impl From<DriveError> for Trouble {
    fn from(e: DriveError) -> Self {
        match e {
            DriveError::Failed(why) => Self::Video(why),
            e => Self::Drive(e),
        }
    }
}

/// Whether this can be a clip's ID. It's used in requests and to compare, never as a file name.
fn is_id(text: &str) -> bool {
    (1..=100).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_mp4(path: &Path) -> bool {
    let mut head = [0; 8];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head[4..] == *b"ftyp"
}

/// What the phone's own edit says, for a clip that's now at `video`.
fn edit_of(details: &ClipDetails, video: &Path) -> Option<EditList> {
    let edit = details.edit.as_ref().filter(|_| !details.edit_unreadable)?;
    let own = |clip: &Option<String>| clip.as_ref() == Some(&details.id);
    if !edit.parts.iter().all(|part| own(&part.clip)) {
        return None;
    }
    Some(EditList {
        segments: edit.parts.iter().map(|part| Segment::new(video, part.start, part.end)).collect(),
        blur: edit.blur.clone(),
        volumes: edit.volumes.clone(),
        trim: edit.trim,
        thumbnail_at: edit.thumbnail_at,
        crop: edit.crop,
    })
}

impl Queue {
    /// Asks Drive now and then what the phone made, but not during a game.
    pub(super) fn look_at_phone(&mut self) -> Outcome {
        if self.now < self.phone_at || self.watch.busy().is_some() {
            return Ok(());
        }
        self.phone_at = self.now + ASK_EVERY;
        match self.drive()?.phone_files() {
            Ok(files) => self.phone_files = files,
            Err(DriveError::SignedOut) => return Err(DriveError::SignedOut),
            // Nothing the user is waiting for here.
            Err(_) => {}
        }
        Ok(())
    }

    /// Brings one of the phone's videos into the library. False if there's none to bring now.
    pub(super) fn bring_in(&mut self) -> Outcome<bool> {
        let now = self.now;
        let ready = |f: &&PhoneFile| {
            f.property("metal") == "clip" && f.size > 0 && self.phone_later.get(&f.id).is_none_or(|at| now >= *at)
        };
        let Some(video) = self.phone_files.iter().find(ready).cloned() else { return Ok(false) };
        if self.watch.busy().is_some() {
            return Ok(false);
        }
        match self.bring_in_video(&video) {
            Ok(()) => {
                self.phone_later.remove(&video.id);
                self.failures = 0;
                self.scan_at = self.now;
            }
            Err(Trouble::Drive(DriveError::Gone)) => {
                // Deleted meanwhile, on the phone or on Drive.
                self.phone_files.retain(|f| f.id != video.id);
                self.phone_at = self.now;
            }
            Err(Trouble::Drive(e)) => return Err(e),
            Err(Trouble::Video(why)) => {
                at_normal_priority(|| tracing::warn!("A video from the phone wasn't downloaded: {why}"));
                self.phone_later.insert(video.id.clone(), self.now + RETRY_LONGEST);
            }
        }
        Ok(true)
    }

    fn bring_in_video(&mut self, video: &PhoneFile) -> Result<(), Trouble> {
        let id = video.property("clip").to_string();
        if !is_id(&id) {
            return Err(Trouble::Video("it doesn't say which clip it is".into()));
        }
        // It may have come this far before a restart or a lost reply. One that the user has deleted
        // from the library since then doesn't come back.
        let ours = self.entry_of(&id).is_some_and(|c| c.done && c.video_id.as_ref() == Some(&video.id));
        if !ours && !self.clips.iter().any(|f| f.clip.id == id) {
            self.download_clip(&id, video)?;
        }
        if !ours {
            self.remember(&id, video)?;
        }
        let drive = self.drive()?;
        for file in self.phone_files.clone().iter().filter(|f| f.property("clip") == id && f.property("metal") != "change") {
            match drive.claim(&file.id) {
                Ok(()) | Err(DriveError::Gone) => self.phone_files.retain(|f| f.id != file.id),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// The newest of the phone's files of this kind.
    fn phone_file(&self, clip: &str, kind: &str) -> Option<&PhoneFile> {
        let files = self.phone_files.iter().filter(|f| f.property("clip") == clip && f.property("metal") == kind);
        files.max_by(|a, b| a.created.cmp(&b.created))
    }

    /// Notes that the clip is on Drive already, so it isn't uploaded again.
    fn remember(&mut self, id: &str, video: &PhoneFile) -> Outcome {
        let of = |kind: &str| self.phone_file(id, kind).map(|f| f.id.clone());
        let (details_id, picture_id) = (of("details"), of("picture"));
        *self.entry(id)? = CloudClip {
            video_id: Some(video.id.clone()),
            upload_size: video.size,
            done: true,
            details_id,
            picture_id,
            ..CloudClip::default()
        };
        self.checked.insert(id.to_string());
        self.save()
    }

    fn download_clip(&mut self, id: &str, video: &PhoneFile) -> Result<(), Trouble> {
        let missing = || Trouble::Video("its details aren't on Google Drive".into());
        let details = self.phone_file(id, "details").ok_or_else(missing)?.id.clone();
        let details = self.drive()?.read_small(&details)?;
        // It may say what has to stay hidden, so without it the video stays where it is.
        let details: ClipDetails = serde_json::from_slice(&details)
            .ok()
            .filter(|d: &ClipDetails| d.id == id && d.version <= DETAILS_VERSION)
            .ok_or_else(|| Trouble::Video("its details can't be read, or are from a newer version of Metal".into()))?;

        let library = self.watch.clips_dir.clone();
        std::fs::create_dir_all(&library).map_err(|e| DriveError::Later(format!("The clips folder can't be used: {e}.")))?;
        // In the library's folder, so that moving it there at the end takes no time.
        let part = library.join(fingerprint(video.id.as_bytes())).with_extension("part");
        let there = std::fs::metadata(&part).map_or(0, |m| m.len());
        if there > video.size {
            let _ = std::fs::remove_file(&part);
        }
        let needed = video.size.saturating_sub(there).saturating_add(LOCAL_RESERVE);
        if free_space(&library).is_some_and(|free| free < needed) {
            return Err(Trouble::Video("there's too little space on this PC".into()));
        }

        let title = details.title.clone();
        let show = |percent| DriveActivity::Downloading { title: title.clone(), percent };
        self.show(show((there.min(video.size) * 100 / video.size) as u8));
        let (drive, shared, watch) = (self.drive()?, Arc::clone(&self.shared), &mut self.watch);
        drive.download(&video.id, &part, &mut |got| {
            shared.change(|s| s.activity = show((got.min(video.size) * 100 / video.size) as u8));
            watch.keep_going()
        })?;
        let md5 = md5_of(&part, &mut || watch.keep_going()).map_err(|e| unreadable(&part, &e))?;
        if md5.ok_or(DriveError::Cancelled)? != video.md5 {
            let _ = std::fs::remove_file(&part);
            return Err(DriveError::Later("A download came out damaged.".into()).into());
        }
        self.add_to_library(&details, &part, &library)
    }

    /// Gives the video its name and details in one go: until the last step, the library doesn't see it.
    fn add_to_library(&mut self, details: &ClipDetails, part: &Path, library: &Path) -> Result<(), Trouble> {
        let failed = |e: std::io::Error| Trouble::Video(format!("it can't be saved: {e}"));
        let game = Some(details.game.trim()).filter(|g| !g.is_empty()).unwrap_or(FsLibraryStore::IMPORTS_DIR);
        let folder = match details.kind {
            Some(ClipKind::Export) => FsLibraryStore::EXPORTS_DIR.to_string(),
            _ => sanitize_filename_segment(game),
        };
        let folder = library.join(folder);
        std::fs::create_dir_all(&folder).map_err(failed)?;
        let path = resolve_unique_path(&folder, &details.title, "mp4");
        let edit = edit_of(details, &path).ok_or_else(|| Trouble::Video("its edit can't be read".into()))?;

        let ffmpeg = self.ffmpeg.clone();
        let mut clip = ClipMetadata {
            id: details.id.clone(),
            title: details.title.clone(),
            game: game.to_string(),
            created_at: details.created_at.min(Utc::now()),
            duration_secs: details.duration_secs,
            width: details.width,
            height: details.height,
            fps: details.fps,
            size_bytes: std::fs::metadata(part).map_err(failed)?.len(),
            file_path: path.clone(),
            tracks: details.tracks.clone(),
            tags: details.tags.clone(),
            note: details.note.clone(),
            favorite: details.favorite,
            events: if details.events.is_empty() { details.bookmarks.clone() } else { details.events.clone() },
            is_new: true,
            // The storage limit leaves it alone: it may be the only copy besides Drive's.
            made_by_us: false,
            ..ClipMetadata::default()
        };
        if let Some(probe) = ffmpeg.as_ref().and_then(|paths| probe_media(paths, part).ok()) {
            (clip.width, clip.height, clip.fps) = (probe.width, probe.height, probe.fps);
            clip.duration_secs = probe.duration_secs;
            clip.tracks.retain(|t| (t.stream as usize) < probe.audio_streams);
            if clip.tracks.is_empty() {
                clip.tracks = probe.tracks;
            }
        }

        let store = FsLibraryStore::new(library.to_path_buf());
        let mut save = || -> Result<(), Trouble> {
            edit.save(&path).map_err(failed)?;
            store.save_sidecar(&clip).map_err(|e| Trouble::Video(format!("its details can't be saved: {e}")))?;
            match is_mp4(part) {
                true => std::fs::rename(part, &path).map_err(failed),
                false => self.convert(ffmpeg.as_ref(), part, &path),
            }
        };
        if let Err(e) = save() {
            for file in [FsLibraryStore::sidecar_path_for(&path), EditList::path_for(&path)] {
                let _ = std::fs::remove_file(file);
            }
            return Err(e);
        }
        let _ = std::fs::remove_file(part);
        if let (Some(paths), Ok(job)) = (&ffmpeg, JobObject::new()) {
            let at = edit.thumbnail_at.unwrap_or((clip.duration_secs * 0.1).min(2.0));
            let _ = generate_thumbnail(paths, &job, &path, &FsLibraryStore::thumbnail_path_for(&path), at);
        }
        self.shared.change(|s| s.arrived += 1);
        at_normal_priority(|| tracing::info!("Clip {} came from the phone", clip.id));
        Ok(())
    }

    /// The library only has MP4 files, but a phone's gallery can have others.
    fn convert(&mut self, ffmpeg: Option<&FfmpegPaths>, from: &Path, to: &Path) -> Result<(), Trouble> {
        let paths = ffmpeg.ok_or_else(|| Trouble::Video("ffmpeg.exe not found".into()))?;
        let job = JobObject::new().map_err(|e| Trouble::Video(e.to_string()))?;
        let watch = &mut self.watch;
        match import_video(paths, &job, from, to, || pick_best_encoder(paths, None), &mut |_| watch.keep_going()) {
            Ok(()) => Ok(()),
            Err(ExportError::Cancelled) => Err(DriveError::Cancelled.into()),
            Err(e) => Err(Trouble::Video(format!("it can't be converted: {e}"))),
        }
    }
}
