use crate::edit::EditList;
use crate::models::{AudioTrack, ClipMetadata, TrackKind};
use crate::sanitize::sanitize_filename_segment;
use crate::traits::{LibraryStore, StoreError};
use chrono::{DateTime, Utc};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FsLibraryStore {
    root: PathBuf,
}

/// Reads a sidecar, including v1's, which only said whether there was a mic track.
fn parse_sidecar(json: &str) -> Option<ClipMetadata> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let v1_mic = value.get("has_mic_track").and_then(|v| v.as_bool());
    let mut clip: ClipMetadata = serde_json::from_value(value).ok()?;
    if let (true, Some(mic)) = (clip.tracks.is_empty(), v1_mic) {
        clip.tracks.push(AudioTrack::new(TrackKind::Game, 0));
        if mic {
            clip.tracks.push(AudioTrack::new(TrackKind::Mic, 1));
        }
    }
    Some(clip)
}

impl FsLibraryStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn sidecar_path_for(video_path: &Path) -> PathBuf {
        let mut s = video_path.as_os_str().to_os_string();
        s.push(".meta.json");
        PathBuf::from(s)
    }

    pub fn thumbnail_path_for(video_path: &Path) -> PathBuf {
        let mut s = video_path.as_os_str().to_os_string();
        s.push(".thumb.jpg");
        PathBuf::from(s)
    }

    /// Loudness of each track over time, drawn on the timeline. Only a cache.
    pub fn waveform_path_for(video_path: &Path) -> PathBuf {
        let mut s = video_path.as_os_str().to_os_string();
        s.push(".peaks");
        PathBuf::from(s)
    }

    /// Exported copies live in this folder inside the library.
    pub const EXPORTS_DIR: &'static str = "exports";

    pub fn is_export(video_path: &Path) -> bool {
        video_path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|dir| dir.eq_ignore_ascii_case(Self::EXPORTS_DIR))
    }

    /// Game an export came from, read from its `<Game>_YYYY-MM-DD_HH-MM-SS_export` file name.
    fn game_from_export_name(stem: &str) -> Option<&str> {
        let is_date = |s: &str| {
            s.len() == 10
                && s.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                })
        };
        stem.match_indices('_')
            .find(|(i, _)| stem.get(i + 1..i + 11).is_some_and(is_date))
            .map(|(i, _)| &stem[..i])
            .filter(|game| !game.is_empty())
    }

    fn collect_mp4s(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), StoreError> {
        if !dir.exists() {
            return Ok(());
        }
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                Self::collect_mp4s(&path, out)?;
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
            {
                out.push(path);
            }
        }
        Ok(())
    }

    fn infer_metadata(&self, video_path: &Path) -> Result<ClipMetadata, StoreError> {
        let fs_meta = std::fs::metadata(video_path)?;
        let modified: DateTime<Utc> = fs_meta
            .modified()
            .map(DateTime::<Utc>::from)
            .unwrap_or_else(|_| Utc::now());
        let stem = video_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Clip")
            .to_string();
        let game = video_path
            .parent()
            .and_then(|p| {
                if p == self.root {
                    None
                } else {
                    p.file_name().and_then(|n| n.to_str())
                }
            })
            .unwrap_or("Desktop")
            .to_string();
        let game = if Self::is_export(video_path) {
            Self::game_from_export_name(&stem).map_or(game, str::to_string)
        } else {
            game
        };
        let thumb = Self::thumbnail_path_for(video_path);
        Ok(ClipMetadata {
            id: uuid::Uuid::new_v4().to_string(),
            title: stem,
            game,
            created_at: modified,
            duration_secs: 0.0,
            width: 1920,
            height: 1080,
            fps: 60,
            size_bytes: fs_meta.len(),
            file_path: video_path.to_path_buf(),
            thumbnail_path: thumb.exists().then_some(thumb),
            is_full_recording: false,
            ..ClipMetadata::default()
        })
    }

    /// Reads one clip's details from its sidecar, or works them out from the file.
    fn load_clip(&self, video_path: &Path) -> Result<ClipMetadata, StoreError> {
        let saved = std::fs::read_to_string(Self::sidecar_path_for(video_path))
            .ok()
            .and_then(|s| parse_sidecar(&s));
        let Some(mut clip) = saved else {
            return self.infer_metadata(video_path);
        };
        clip.file_path = video_path.to_path_buf();
        clip.size_bytes = std::fs::metadata(video_path)?.len();
        if clip.thumbnail_path.is_none() {
            let thumb = Self::thumbnail_path_for(video_path);
            clip.thumbnail_path = thumb.exists().then_some(thumb);
        }
        if clip.title.trim().is_empty() {
            clip.title = video_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Clip")
                .to_string();
        }
        Ok(clip)
    }

    /// Deletes the oldest clips Metal TV made until they total at most `cap_bytes`. Other videos
    /// in the folder are neither counted nor touched, and the newest clip is always kept.
    /// Returns the number of deleted clips.
    pub fn enforce_storage_cap(&self, cap_bytes: u64) -> Result<usize, StoreError> {
        let mut clips = self.list_clips()?;
        clips.retain(|c| c.made_by_us);
        let mut total: u64 = clips.iter().map(|c| c.size_bytes).sum();
        // Oldest first
        clips.sort_by_key(|c| c.created_at);
        clips.pop();
        let mut removed = 0usize;
        for clip in clips {
            if total <= cap_bytes {
                break;
            }
            // A clip that's open somewhere can't be deleted; carry on with the next one.
            if self.delete_clip(&clip).is_ok() {
                total = total.saturating_sub(clip.size_bytes);
                removed += 1;
            }
        }
        Ok(removed)
    }
}

impl LibraryStore for FsLibraryStore {
    fn list_clips(&self) -> Result<Vec<ClipMetadata>, StoreError> {
        let mut mp4s = Vec::new();
        Self::collect_mp4s(&self.root, &mut mp4s)?;
        // Thousands of small reads: sharing them out keeps a big library quick to open. A file
        // that disappears meanwhile is left out rather than failing the whole list.
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        let mut clips: Vec<ClipMetadata> = std::thread::scope(|scope| {
            let handles: Vec<_> = mp4s
                .chunks(mp4s.len().div_ceil(workers).max(1))
                .map(|paths| {
                    scope.spawn(|| {
                        paths
                            .iter()
                            .filter_map(|p| self.load_clip(p).ok())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        });
        clips.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        Ok(clips)
    }

    fn save_sidecar(&self, clip: &ClipMetadata) -> Result<(), StoreError> {
        let sidecar = Self::sidecar_path_for(&clip.file_path);
        if let Some(parent) = sidecar.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(clip)?;
        let tmp = sidecar.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &sidecar)?;
        Ok(())
    }

    fn rename_clip(&self, clip: &ClipMetadata, new_title: &str) -> Result<ClipMetadata, StoreError> {
        if !clip.file_path.exists() {
            return Err(StoreError::NotFound(clip.file_path.display().to_string()));
        }
        let safe = sanitize_filename_segment(new_title);
        let parent = clip.file_path.parent().unwrap_or(&self.root);
        let new_video = parent.join(format!("{safe}.mp4"));

        let mut updated = clip.clone();
        updated.title = new_title.trim().to_string();
        if updated.title.is_empty() {
            updated.title = safe.clone();
        }

        if new_video != clip.file_path {
            let old_sidecar = Self::sidecar_path_for(&clip.file_path);
            let old_thumb = Self::thumbnail_path_for(&clip.file_path);

            // The saved edit goes first: a clip that lost it would forget what has to stay hidden.
            let old_edit = EditList::path_for(&clip.file_path);
            let new_edit = EditList::path_for(&new_video);
            let has_edit = old_edit.exists();
            if has_edit {
                std::fs::rename(&old_edit, &new_edit)?;
            }
            if let Err(e) = std::fs::rename(&clip.file_path, &new_video) {
                if has_edit {
                    let _ = std::fs::rename(&new_edit, &old_edit);
                }
                return Err(e.into());
            }
            let _ = std::fs::rename(
                Self::waveform_path_for(&clip.file_path),
                Self::waveform_path_for(&new_video),
            );
            if old_sidecar.exists() {
                let _ = std::fs::remove_file(&old_sidecar);
            }
            if old_thumb.exists() {
                let new_thumb = Self::thumbnail_path_for(&new_video);
                let _ = std::fs::rename(&old_thumb, &new_thumb);
                updated.thumbnail_path = Some(new_thumb);
            }
            updated.file_path = new_video;
        }
        self.save_sidecar(&updated)?;
        Ok(updated)
    }

    fn delete_clip(&self, clip: &ClipMetadata) -> Result<(), StoreError> {
        if clip.file_path.exists() {
            std::fs::remove_file(&clip.file_path)?;
        }
        let sidecar = Self::sidecar_path_for(&clip.file_path);
        if sidecar.exists() {
            let _ = std::fs::remove_file(sidecar);
        }
        let thumb = Self::thumbnail_path_for(&clip.file_path);
        if thumb.exists() {
            let _ = std::fs::remove_file(thumb);
        }
        let _ = std::fs::remove_file(EditList::path_for(&clip.file_path));
        let _ = std::fs::remove_file(Self::waveform_path_for(&clip.file_path));
        Ok(())
    }

    fn storage_usage_bytes(&self) -> Result<u64, StoreError> {
        let clips = self.list_clips()?;
        Ok(clips.iter().map(|c| c.size_bytes).sum())
    }

    fn root_dir(&self) -> &Path {
        &self.root
    }
}
