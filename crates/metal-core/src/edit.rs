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
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameShape {
    #[default]
    Original,
    /// 1080x1920, the picture centred over a blurred copy of itself.
    Vertical,
    /// Only a part of the picture.
    Cropped(Crop),
}

/// The part of the picture that stays, as chosen on the phone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub shape: CropShape,
    /// Where it is in the room it has: 0 is at the left or top, 1 at the other side.
    pub at: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CropShape {
    /// 9:16
    Tall,
    /// 1:1
    Square,
}

impl Crop {
    pub fn label(self) -> &'static str {
        match self.shape {
            CropShape::Tall => "Crop 9:16",
            CropShape::Square => "Crop 1:1",
        }
    }

    /// Left, top, width and height of what stays of a picture, as fractions of it.
    pub fn area(self, (w, h): (u32, u32)) -> (f32, f32, f32, f32) {
        let picture = w.max(1) as f32 / h.max(1) as f32;
        let wanted = match self.shape {
            CropShape::Tall => 9.0 / 16.0,
            CropShape::Square => 1.0,
        };
        let (cw, ch) = if wanted < picture { (wanted / picture, 1.0) } else { (1.0, picture / wanted) };
        let at = if self.at.is_finite() { self.at.clamp(0.0, 1.0) } else { 0.5 };
        ((1.0 - cw) * at, (1.0 - ch) * at, cw, ch)
    }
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
    /// From when to when in its own clip it's hidden, in seconds. Always if not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub during: Option<(f64, f64)>,
    /// Made on the phone, which can change it. What was hidden here can't be shown again from there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone: bool,
}

impl BlurBox {
    pub const fn new(x: f32, y: f32, w: f32, h: f32, style: BlurStyle) -> Self {
        Self { x, y, w, h, style, during: None, phone: false }
    }

    /// The same place in the picture, for any clip.
    pub const fn anywhere(self) -> Self {
        Self { during: None, phone: false, ..self }
    }
}

/// How loud one kind of sound is, in this clip and in what's made from it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackVolume {
    pub kind: TrackKind,
    pub gain: f32,
    pub muted: bool,
    /// As in `BlurBox`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone: bool,
}

impl TrackVolume {
    pub const fn new(kind: TrackKind, gain: f32, muted: bool) -> Self {
        Self { kind, gain, muted, phone: false }
    }

    pub fn is_silent(&self) -> bool {
        self.muted || self.gain < MIN_GAIN
    }
}

/// `volumes` from the phone, except for what's silent on this PC and stays that way.
pub fn keep_silent(old: &[TrackVolume], volumes: &[TrackVolume]) -> Vec<TrackVolume> {
    let locked = |v: &&TrackVolume| v.is_silent() && !v.phone;
    let mut kept: Vec<_> = old.iter().filter(locked).copied().collect();
    let new = volumes.iter().filter(|v| v.muted || v.gain != 1.0).filter(|v| !old.iter().filter(locked).any(|o| o.kind == v.kind));
    // The phone muted these, or this PC let go of them meanwhile. Either way the phone can undo it.
    kept.extend(new.map(|v| TrackVolume { phone: v.is_silent(), ..*v }));
    kept.sort_by_key(|v| v.kind as u8);
    kept
}

/// `boxes` made on the phone, and everything that `old` hides from this PC.
pub fn keep_hidden(old: &[BlurBox], boxes: &[BlurBox]) -> Vec<BlurBox> {
    let here = old.iter().filter(|b| !b.phone);
    here.chain(boxes.iter().filter(|b| b.phone)).copied().collect()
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
    /// How the phone cropped it. Exports start out with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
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
        let silent = self.volumes.iter().filter(|v| v.is_silent());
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
