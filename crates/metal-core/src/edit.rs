//! What the editor saves beside a clip: which parts to keep, and what to hide. The clip itself is
//! never changed; everything here is applied when a new file is made from it.

use crate::models::{AudioTrack, TrackKind, MIN_GAIN};
use serde::{Deserialize, Serialize};
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// A stretch of one video, in seconds from its start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub source: PathBuf,
    #[serde(rename = "in")]
    pub start: f64,
    #[serde(rename = "out")]
    pub end: f64,
}

impl Segment {
    pub fn new(source: impl Into<PathBuf>, start: f64, end: f64) -> Self {
        Self {
            source: source.into(),
            start,
            end,
        }
    }

    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// Part playing at `at` seconds into the joined result, and where that part starts.
pub fn locate(segments: &[Segment], at: f64) -> Option<(usize, f64)> {
    let mut from = 0.0;
    for (i, segment) in segments.iter().enumerate() {
        let to = from + segment.duration();
        if at < to || i + 1 == segments.len() {
            return Some((i, from));
        }
        from = to;
    }
    None
}

pub fn total_duration(segments: &[Segment]) -> f64 {
    segments.iter().map(Segment::duration).sum()
}

/// Shape of the exported picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameShape {
    #[default]
    Original,
    /// 1080x1920, the picture centred over a blurred copy of itself.
    Vertical,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlurStyle {
    #[default]
    Heavy,
    /// A plain black box, for text: nothing of what's under it is left.
    Solid,
}

/// Part of the picture to hide, as fractions of its width and height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BlurBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub style: BlurStyle,
}

/// How loud one kind of sound is, in this clip and in what's made from it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackVolume {
    pub kind: TrackKind,
    pub gain: f32,
    pub muted: bool,
}

/// Shortest part the editor makes.
pub const MIN_SEGMENT_SECS: f64 = 0.1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EditList {
    /// Parts to join, in order. Empty while the clip hasn't been cut.
    #[serde(default)]
    pub segments: Vec<Segment>,
    #[serde(default)]
    pub blur: Vec<BlurBox>,
    /// Only the kinds that aren't at their normal volume.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<TrackVolume>,
    /// Start and end of a plain trim, in seconds. Not used once the clip is cut into parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<(f64, f64)>,
    /// The moment of the clip chosen as its thumbnail, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_at: Option<f64>,
}

impl EditList {
    pub fn path_for(video: &Path) -> PathBuf {
        let mut s = video.as_os_str().to_os_string();
        s.push(".edit.json");
        PathBuf::from(s)
    }

    /// A clip with no saved edit gives an empty list. A saved one that can't be read is an error,
    /// because it may say what has to be hidden.
    pub fn load(video: &Path) -> std::io::Result<Self> {
        let json = match std::fs::read_to_string(Self::path_for(video)) {
            Ok(json) => json,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut edit: Self = serde_json::from_str(&json).map_err(Error::other)?;
        for segment in &mut edit.segments {
            if segment.source.as_os_str().is_empty() {
                segment.source = video.to_path_buf();
            }
        }
        edit.segments.retain(|s| s.duration() > 0.0);
        Ok(edit)
    }

    /// Saves beside the clip, or removes the file when there's nothing to remember.
    pub fn save(&self, video: &Path) -> std::io::Result<()> {
        let path = Self::path_for(video);
        if *self == Self::default() {
            return match std::fs::remove_file(path) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let mut stored = self.clone();
        for segment in &mut stored.segments {
            // The clip's own parts are stored without a path, so they survive a rename.
            if segment.source == video {
                segment.source = PathBuf::new();
            }
        }
        write_json(&path, &stored)
    }

    /// The kinds of sound that can't be heard, muted or turned all the way down. Like a hidden part
    /// of the picture, they must not leave this PC.
    pub fn silent(&self) -> Vec<TrackKind> {
        let silent = self.volumes.iter().filter(|v| v.muted || v.gain < MIN_GAIN);
        silent.map(|v| v.kind).collect()
    }

    /// The track at the volume saved for its kind, if there is one.
    pub fn with_volume(&self, track: AudioTrack) -> AudioTrack {
        match self.volumes.iter().find(|v| v.kind == track.kind) {
            Some(saved) => AudioTrack { gain: saved.gain, muted: saved.muted, ..track },
            None => track,
        }
    }

    /// Follows a video that was renamed. True if this edit uses it.
    pub fn replace_source(&mut self, old: &Path, new: &Path) -> bool {
        let mut found = false;
        for segment in self.segments.iter_mut().filter(|s| s.source == old) {
            segment.source = new.to_path_buf();
            found = true;
        }
        found
    }

    /// Cuts the part at `at` in two. False when that would leave a sliver.
    pub fn split(&mut self, at: f64, fps: u32) -> bool {
        let Some((i, from)) = locate(&self.segments, at) else {
            return false;
        };
        let segment = self.segments[i].clone();
        let cut = snap_to_frame(segment.start + at - from, fps);
        if cut - segment.start < MIN_SEGMENT_SECS || segment.end - cut < MIN_SEGMENT_SECS {
            return false;
        }
        self.segments[i].end = cut;
        self.segments.insert(i + 1, Segment { start: cut, ..segment });
        true
    }
}

pub fn snap_to_frame(secs: f64, fps: u32) -> f64 {
    let fps = f64::from(fps.max(1));
    (secs * fps).round() / fps
}

/// Whether the clip's own file may leave this PC. False while the clip has blur on or sound muted,
/// or if that can't be told: then only an export may be shared, copied or uploaded. Any muted sound
/// counts, because the file's full mix holds all of it.
pub fn original_is_shareable(video: &Path) -> bool {
    EditList::load(video).is_ok_and(|edit| edit.blur.is_empty() && edit.silent().is_empty())
}

/// A clip that's in an export, saved in the export's details with what it gave away then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MadeFrom {
    pub video: PathBuf,
    /// Hidden in the export.
    pub hidden: Vec<BlurBox>,
    /// Can be heard in the export.
    pub heard: Vec<TrackKind>,
}

/// Why an export may not leave this PC any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Private {
    Hidden,
    Muted,
    /// The clip's edit can't be read, so there's no telling.
    Unreadable,
}

impl MadeFrom {
    /// What the clip hides or mutes by now that the export still shows or plays. A deleted clip
    /// that hid something left its edit file behind, so that still counts.
    pub fn private_now(&self) -> Option<Private> {
        let Ok(edit) = EditList::load(&self.video) else {
            return Some(Private::Unreadable);
        };
        if edit.blur.iter().any(|b| !self.hidden.contains(b)) {
            return Some(Private::Hidden);
        }
        let muted = edit.silent().iter().any(|kind| self.heard.contains(kind));
        muted.then_some(Private::Muted)
    }
}

/// A named set of boxes, kept for reuse on other clips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlurPreset {
    pub name: String,
    /// Offered only for this game's clips, or for every clip when not set.
    #[serde(default)]
    pub game: Option<String>,
    pub boxes: Vec<BlurBox>,
}

/// Presets are kept in their own file next to the settings.
pub fn blur_presets_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name("blur-presets.json")
}

pub fn load_blur_presets(path: &Path) -> std::io::Result<Vec<BlurPreset>> {
    match std::fs::read_to_string(path) {
        Ok(json) => serde_json::from_str(&json).map_err(Error::other),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn save_blur_presets(path: &Path, presets: &[BlurPreset]) -> std::io::Result<()> {
    write_json(path, &presets)
}

fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(value).map_err(Error::other)?;
    write_whole(path, &json)
}

/// Replaces a file so that a power cut leaves either the old one or the new one.
pub fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let tmp = path.with_extension(format!("{ending}.tmp"));
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}
