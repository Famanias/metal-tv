//! The keys for watching and trimming a clip. `shortcuts.rs` lists them for the user.

use crate::views::viewer::{format_timestamp_precise, ViewerAction, ViewerState};
use crate::widgets::keys_are_free;
use egui::{Context, Event, InputState, Key};
use metal_core::edit::snap_to_frame;
use metal_core::models::ClipMetadata;

const SKIP_SECS: f64 = 5.0;
/// While an arrow key is held. The keyboard repeats much faster, and each skip starts FFmpeg.
const HELD_EVERY_SECS: f64 = 0.2;

/// Takes a key that was pressed by itself. `Some(true)` if it's only being held.
fn take(i: &mut InputState, wanted: Key) -> Option<bool> {
    let mut held = None;
    i.events.retain(|event| match event {
        Event::Key { key, pressed: true, repeat, modifiers, .. } if *key == wanted && modifiers.is_none() => {
            held = Some(held.unwrap_or(true) && *repeat);
            false
        }
        _ => true,
    });
    held
}

/// Does what was pressed. In full screen Esc leaves it.
pub fn viewer_keys(
    ctx: &Context,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    full_screen: bool,
    action: &mut ViewerAction,
) {
    if !keys_are_free(ctx) {
        return;
    }
    let now = ctx.input(|i| i.time);
    let pressed = |key| ctx.input_mut(|i| take(i, key));
    let once = |key| pressed(key) == Some(false);
    if once(Key::Space) {
        state.playing = !state.playing;
        *action = ViewerAction::TogglePlay;
    }
    for (key, by) in [(Key::ArrowLeft, -SKIP_SECS), (Key::ArrowRight, SKIP_SECS)] {
        let Some(held) = pressed(key) else { continue };
        if !held || now - state.skipped_at >= HELD_EVERY_SECS {
            state.skipped_at = now;
            state.skip(clip, by, action);
        }
    }
    for (key, by) in [(Key::Comma, -1.0), (Key::Period, 1.0)] {
        if pressed(key).is_some() {
            state.step_frame(clip, by, action);
        }
    }
    for (key, by) in [(Key::PageUp, -1), (Key::PageDown, 1)] {
        if once(key) {
            *action = ViewerAction::OtherClip(by);
        }
    }
    for (key, start) in [(Key::I, true), (Key::O, false)] {
        if once(key) {
            state.trim_here(ctx, clip, start, action);
        }
    }
    if once(Key::B) {
        state.add_bookmark(ctx, clip);
    }
    if once(Key::P) {
        *action = ViewerAction::SavePicture;
    }
    if once(Key::F) || (full_screen && once(Key::Escape)) {
        *action = ViewerAction::FullScreen;
    }
}

impl ViewerState {
    /// The whole timeline, also what a trim leaves out.
    pub fn total(&self, clip: &ClipMetadata) -> f64 {
        if self.is_editing() { self.range().1 } else { clip.duration_secs.max(0.2) }
    }

    fn go_to(&mut self, at: f64, action: &mut ViewerAction) {
        self.playhead_secs = at;
        *action = ViewerAction::Seek(at);
    }

    fn skip(&mut self, clip: &ClipMetadata, by: f64, action: &mut ViewerAction) {
        let (start, end) = match self.playing {
            // Playing from the very end would start over.
            true => (self.range().0, self.range().1 - 0.1),
            false => (0.0, self.total(clip)),
        };
        self.go_to((self.playhead_secs + by).min(end).max(start), action);
    }

    /// Pauses, and shows the frame before (-1) or after (1).
    pub fn step_frame(&mut self, clip: &ClipMetadata, by: f64, action: &mut ViewerAction) {
        self.playing = false;
        let step = by / f64::from(clip.fps.max(30));
        let at = snap_to_frame(self.playhead_secs + step, clip.fps);
        self.go_to(at.clamp(0.0, self.total(clip)), action);
    }

    /// Moves the start of the trim, as far as the end lets it. The playhead stays inside.
    pub fn trim_from(&mut self, secs: f64, action: &mut ViewerAction) {
        self.trim_start_secs = secs.min(self.trim_end_secs - 0.2).max(0.0);
        if self.playhead_secs < self.trim_start_secs {
            self.go_to(self.trim_start_secs, action);
        }
    }

    pub fn trim_to(&mut self, secs: f64, total: f64, action: &mut ViewerAction) {
        self.trim_end_secs = secs.max(self.trim_start_secs + 0.2).min(total);
        if self.playhead_secs > self.trim_end_secs {
            self.go_to(self.trim_end_secs, action);
        }
    }

    fn trim_here(&mut self, ctx: &Context, clip: &ClipMetadata, start: bool, action: &mut ViewerAction) {
        if self.is_editing() {
            self.say(ctx, "This clip is split. Press S to cut here.");
            return;
        }
        let at = self.playhead_secs;
        let (what, at) = if start {
            self.trim_from(at, action);
            ("Starts", self.trim_start_secs)
        } else {
            self.trim_to(at, self.total(clip), action);
            ("Ends", self.trim_end_secs)
        };
        self.say(ctx, format!("{what} at {}", format_timestamp_precise(at)));
    }

    /// Shows a few words over the video for a moment.
    pub fn say(&mut self, ctx: &Context, text: impl Into<String>) {
        self.said = Some((text.into(), ctx.input(|i| i.time)));
    }
}
