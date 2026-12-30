//! What the viewer does to a clip's edit list, kept apart from how it's drawn.

use crate::audio_player::MAX_TRACKS;
use crate::playback::{Source, Timeline};
use crate::views::viewer::ViewerState;
use metal_core::edit::{
    locate, snap_to_frame, total_duration, EditList, FrameShape, Segment, TrackVolume,
};
use metal_core::models::{AudioTrack, ClipMetadata, SessionEvent};
use std::path::Path;

/// Kept around a marked moment. More before than after: the key is pressed once it's happened.
const BEFORE_EVENT_SECS: f64 = 20.0;
const AFTER_EVENT_SECS: f64 = 10.0;

const MAX_UNDO: usize = 100;

/// The clip's marked moments that `segments` keep, at their new times.
pub fn events_in(segments: &[Segment], clip: &ClipMetadata) -> Vec<SessionEvent> {
    let mut kept = Vec::new();
    let mut from = 0.0;
    for segment in segments {
        for event in clip.events.iter().filter(|_| segment.source == clip.file_path) {
            let secs = event.at_ms as f64 / 1000.0;
            if (segment.start..segment.end).contains(&secs) {
                let at_ms = ((from + secs - segment.start) * 1000.0).round() as u64;
                kept.push(SessionEvent { at_ms, ..event.clone() });
            }
        }
        from += segment.duration();
    }
    kept
}

impl ViewerState {
    /// Whether the clip has been cut into parts. Until then the viewer is a plain trimmer.
    pub fn is_editing(&self) -> bool {
        !self.edit.segments.is_empty()
    }

    /// What the timeline shows: the parts, or the whole clip.
    pub fn segments(&self, clip: &ClipMetadata) -> Vec<Segment> {
        if self.is_editing() {
            self.edit.segments.clone()
        } else {
            vec![Segment::new(&clip.file_path, 0.0, clip.duration_secs.max(0.2))]
        }
    }

    /// The stretch of the timeline that plays and gets exported.
    pub fn range(&self) -> (f64, f64) {
        if self.is_editing() {
            (0.0, total_duration(&self.edit.segments))
        } else {
            (self.trim_start_secs, self.trim_end_secs)
        }
    }

    /// The parts an export joins.
    pub fn output_segments(&self, clip: &Path) -> Vec<Segment> {
        if self.is_editing() {
            self.edit.segments.clone()
        } else {
            vec![Segment::new(clip, self.trim_start_secs, self.trim_end_secs)]
        }
    }

    /// The moment of the open clip that's on screen. None on a joined clip's part.
    pub fn moment_of(&self, clip: &ClipMetadata) -> Option<f64> {
        let segments = self.segments(clip);
        // The last picture stays on screen at the very end.
        let at = self.playhead_secs.min(total_duration(&segments) - 1.0 / 30.0).max(0.0);
        let (i, from) = locate(&segments, at)?;
        let part = &segments[i];
        (part.source == clip.file_path).then_some(part.start + at - from)
    }

    /// Makes a change that Undo can take back.
    pub fn change(&mut self, change: impl FnOnce(&mut EditList)) {
        let before = self.edit.clone();
        change(&mut self.edit);
        if self.edit != before {
            self.undo.push(before);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
            self.after_change();
        }
    }

    pub fn undo(&mut self) {
        if let Some(before) = self.undo.pop() {
            // The thumbnail isn't part of what Undo takes back.
            self.edit = EditList { thumbnail_at: self.edit.thumbnail_at, ..before };
            self.after_change();
        }
    }

    fn after_change(&mut self) {
        let last = self.edit.segments.len().saturating_sub(1);
        self.editor.selected = self.editor.selected.min(last);
        self.blur.selected = self.blur.selected.filter(|i| *i < self.edit.blur.len());
        // The box being dragged may be another one by now, or gone.
        self.blur.stop_dragging();
        let (start, end) = self.range();
        self.playhead_secs = self.playhead_secs.clamp(start, end);
        // An older export no longer matches what's on screen.
        self.exported = None;
    }

    /// Turns the trimmed clip into the first part of an edit.
    pub fn start_editing(&mut self, clip: &ClipMetadata) {
        if self.is_editing() {
            return;
        }
        let first = Segment::new(
            &clip.file_path,
            snap_to_frame(self.trim_start_secs, clip.fps),
            self.trim_end_secs,
        );
        for step in &mut self.undo {
            // Undoing something from before must not close the editor.
            if step.segments.is_empty() {
                step.segments = vec![first.clone()];
            }
        }
        self.playhead_secs = (self.playhead_secs - first.start).max(0.0);
        self.edit.segments = vec![first];
        self.editor.view = None;
        self.after_change();
    }

    /// Back to a plain trim. One remaining part of this clip becomes the trim.
    pub fn stop_editing(&mut self, clip: &ClipMetadata) {
        let (start, end) = match &self.edit.segments[..] {
            [only] if only.source == clip.file_path => (only.start, only.end),
            _ => (0.0, clip.duration_secs.max(0.2)),
        };
        (self.trim_start_secs, self.trim_end_secs) = (start, end);
        self.playhead_secs += start;
        self.editor.view = None;
        self.change(|edit| edit.segments.clear());
    }

    pub fn split(&mut self, clip: &ClipMetadata) {
        let at = self.playhead_secs;
        let mut done = false;
        self.change(|edit| done = edit.split(at, clip.fps));
        if done {
            if let Some((i, _)) = locate(&self.edit.segments, at + 0.001) {
                self.editor.selected = i;
            }
        }
    }

    pub fn delete_selected(&mut self) {
        let i = self.editor.selected;
        if self.edit.segments.len() > 1 {
            self.change(|edit| {
                edit.segments.remove(i);
            });
        }
    }

    /// Swaps the selected part with the one before (-1) or after it (1).
    pub fn move_selected(&mut self, by: isize) {
        let from = self.editor.selected;
        let Some(to) = from.checked_add_signed(by).filter(|i| *i < self.edit.segments.len())
        else {
            return;
        };
        self.change(|edit| edit.segments.swap(from, to));
        self.editor.selected = to;
    }

    /// Puts another clip after the selected part.
    pub fn add_clip(&mut self, clip: &ClipMetadata, added: &ClipMetadata) {
        self.start_editing(clip);
        let i = (self.editor.selected + 1).min(self.edit.segments.len());
        let part = Segment::new(&added.file_path, 0.0, added.duration_secs.max(0.2));
        self.change(|edit| edit.segments.insert(i, part));
        self.editor.selected = i;
        self.hear(added);
    }

    /// Gives a joined clip's sound a volume too, even if this clip has no such track.
    pub fn hear(&mut self, added: &ClipMetadata) {
        for track in &added.tracks {
            let known = self.tracks.iter().any(|t| t.kind == track.kind);
            if !known && self.tracks.len() < MAX_TRACKS {
                let new = AudioTrack::new(track.kind, track.stream);
                self.tracks.push(self.edit.with_volume(new));
            }
        }
    }

    /// Puts back a saved edit, with the volumes and the trim it was saved with.
    /// `clips` is the library: joined clips can have tracks this one doesn't.
    pub fn restore(&mut self, edit: EditList, clips: &[ClipMetadata]) {
        self.frame = edit.crop.map_or(FrameShape::Original, FrameShape::Cropped);
        self.edit = edit;
        for track in &mut self.tracks {
            *track = self.edit.with_volume(*track);
        }
        let joined: Vec<_> = self.edit.segments.iter().map(|s| s.source.clone()).collect();
        clips.iter().filter(|c| joined.contains(&c.file_path)).for_each(|other| self.hear(other));
        self.restore_trim();
    }

    /// Puts another edit in the place of the one that's open, as if the clip was opened again.
    pub fn take_over(&mut self, clip: &ClipMetadata, edit: EditList, clips: &[ClipMetadata]) {
        self.tracks = clip.tracks.clone();
        (self.trim_start_secs, self.trim_end_secs) = (0.0, clip.duration_secs.max(0.2));
        let at = self.playhead_secs;
        self.restore(edit.clone(), clips);
        self.playhead_secs = at;
        self.undo.clear();
        self.after_change();
        self.saved_edit = Some(edit);
        // Asks for a new one. What it shows may be hidden now.
        self.thumbnail_of = Some((Vec::new(), None));
    }

    fn restore_trim(&mut self) {
        let length = self.clip_secs;
        let Some((start, end)) = self.edit.trim.filter(|_| length > 0.0 && !self.is_editing())
        else {
            return;
        };
        let (start, end) = (start.max(0.0), end.min(length));
        if start < end {
            (self.trim_start_secs, self.trim_end_secs) = (start, end);
            self.playhead_secs = start;
        }
    }

    /// Catches up when the length of a clip is found out, or corrected, while it's open.
    pub fn follow_length(&mut self, clip: &ClipMetadata) {
        let (before, now) = (self.clip_secs, clip.duration_secs);
        if now <= 0.0 || now == before {
            return;
        }
        self.clip_secs = now;
        if before <= 0.0 {
            (self.trim_start_secs, self.trim_end_secs) = (0.0, now.max(0.2));
            self.restore_trim();
            // Its tracks weren't known either.
            self.hear(clip);
        } else if self.trim_end_secs >= before.min(now) {
            self.trim_end_secs = now.max(0.2);
            self.trim_start_secs = self.trim_start_secs.min(self.trim_end_secs - 0.2).max(0.0);
        }
    }

    /// Keeps only what's around a marked moment.
    pub fn clip_around(&mut self, clip: &ClipMetadata, moment: f64) {
        let start = snap_to_frame((moment - BEFORE_EVENT_SECS).max(0.0), clip.fps);
        let end = (moment + AFTER_EVENT_SECS).min(clip.duration_secs);
        if self.is_editing() {
            let part = Segment::new(&clip.file_path, start, end);
            self.change(|edit| edit.segments = vec![part]);
            self.playhead_secs = 0.0;
        } else {
            (self.trim_start_secs, self.trim_end_secs) = (start, end);
            self.playhead_secs = start;
        }
    }

    /// The edit as it should be saved. Opening the editor without cutting anything isn't an edit.
    pub fn edit_to_save(&self, clip: &ClipMetadata) -> EditList {
        let mut edit = self.edit.clone();
        // A kind that isn't shown now, from a joined clip taken out again, keeps what was saved.
        edit.volumes.retain(|v| self.tracks.iter().all(|t| t.kind != v.kind));
        let changed = self.tracks.iter().filter(|t| t.muted || t.gain != 1.0);
        edit.volumes.extend(changed.map(|t| {
            let new = TrackVolume::new(t.kind, t.gain, t.muted);
            // One that wasn't changed since it came from the phone can still be changed there.
            let phone = TrackVolume { phone: true, ..new };
            if self.edit.volumes.contains(&phone) { phone } else { new }
        }));
        edit.volumes.sort_by_key(|v| v.kind as u8);
        if self.is_editing() {
            edit.trim = None;
        } else if self.clip_secs > 0.0 {
            let trimmed = self.trim_start_secs > 0.0 || self.trim_end_secs < self.clip_secs;
            edit.trim = trimmed.then_some((self.trim_start_secs, self.trim_end_secs));
        }
        if let [only] = &edit.segments[..] {
            let whole = only.start <= 0.0 && only.end >= self.clip_secs;
            if only.source == clip.file_path && whole {
                edit.segments.clear();
            }
        }
        edit
    }

    /// The marked moments as they fall on the timeline: where, and the moment in the clip.
    pub fn markers<'a>(
        &self,
        clip: &'a ClipMetadata,
    ) -> Vec<(f64, f64, &'a metal_core::models::SessionEvent)> {
        let mut found = Vec::new();
        let mut from = 0.0;
        for segment in self.segments(clip) {
            if segment.source == clip.file_path {
                for event in &clip.events {
                    let secs = event.at_ms as f64 / 1000.0;
                    if (segment.start..=segment.end).contains(&secs) {
                        found.push((from + secs - segment.start, secs, event));
                    }
                }
            }
            from += segment.duration();
        }
        found
    }

    /// Shape of the preview. Boxes are drawn on the whole picture, never on the 9:16 one.
    pub fn preview_frame(&self) -> FrameShape {
        if self.blur.open {
            FrameShape::Original
        } else {
            self.frame
        }
    }

    /// Everything the player needs to show this edit.
    pub fn timeline(&self, clip: &ClipMetadata, clips: &[ClipMetadata]) -> Timeline {
        let mut timeline = Timeline {
            segments: self.segments(clip),
            frame: self.preview_frame(),
            blur: self.edit.blur.clone(),
            room: self.room,
            ..Timeline::default()
        };
        for segment in &timeline.segments {
            let Some(from) = clips.iter().find(|c| c.file_path == segment.source) else {
                continue;
            };
            let mut boxes = self.edit.blur.clone();
            let mut silent = Vec::new();
            if segment.source != clip.file_path {
                // The times go by the open clip's own clock.
                boxes.retain(|b| b.during.is_none());
                let own = EditList::load(&segment.source).unwrap_or_default();
                silent = own.silent();
                boxes.extend(own.blur);
            }
            // The player only plays the streams it's given, so these are silent, as in an export.
            let heard = from.tracks.iter().filter(|t| !silent.contains(&t.kind));
            let slot = |t: &AudioTrack| self.tracks.iter().position(|own| own.kind == t.kind);
            let source = Source {
                title: from.title.clone(),
                size: (from.width, from.height),
                fps: from.fps,
                tracks: heard.filter_map(|t| Some((slot(t)?, *t))).collect(),
                boxes,
            };
            timeline.sources.insert(segment.source.clone(), source);
        }
        timeline
    }

    /// Whether `timeline` still shows this edit.
    pub fn matches(&self, timeline: &Timeline, clip: &ClipMetadata) -> bool {
        timeline.segments == self.segments(clip)
            && timeline.frame == self.preview_frame()
            && timeline.blur == self.edit.blur
            && timeline.room == self.room
    }
}
