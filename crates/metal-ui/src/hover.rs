//! Plays the clip under the mouse in its card in the library. Only one at a time, and nothing is
//! kept of it afterwards.

use crate::playback::SilentLoop;
use crate::theme::BG_CANVAS;
use crate::views::viewer::ViewerState;
use crate::widgets::paint_image_contain;
use egui::{Context, CornerRadius, Rect, Response, TextureHandle, TextureOptions, Ui};
use metal_core::edit::EditList;
use metal_core::models::ClipMetadata;
use metal_ffmpeg::discovery::discover_ffmpeg;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

const REST_SECS: f64 = 0.5;
/// Larger than any card needs, but a very large screen may have larger ones.
const LARGEST: (u32, u32) = (640, 360);

/// The card the mouse is on. If it's somewhere else in the next frame, the library is scrolling.
#[derive(Clone, PartialEq)]
struct Card {
    clip: String,
    place: Rect,
}

#[derive(Default)]
pub struct HoverPreview {
    /// The one in the frame being drawn.
    under_mouse: Option<Card>,
    /// Where the mouse rests, and since when.
    resting: Option<(Card, f64)>,
    /// Whether this rest had its preview, also if that couldn't be played.
    started: bool,
    playing: Option<SilentLoop>,
    picture: Option<TextureHandle>,
}

impl HoverPreview {
    /// Call for every card, once its usual picture is painted. `place` is where the card is, and
    /// `rect` where its picture is.
    pub fn show(&mut self, ui: &Ui, clip: &ClipMetadata, card: &Response, place: Rect, rect: Rect) {
        if !card.contains_pointer() {
            return;
        }
        let card = Card { clip: clip.id.clone(), place };
        if let Some(picture) = self.picture.as_ref().filter(|_| self.resting.as_ref().is_some_and(|(c, _)| *c == card)) {
            ui.painter().rect_filled(rect, 0.0, BG_CANVAS);
            paint_image_contain(ui, picture, rect, CornerRadius::ZERO);
        }
        self.under_mouse = Some(card);
    }

    /// Call after all cards. Starts, goes on with or ends the preview. `start` gets the clip's ID.
    pub fn follow(&mut self, ctx: &Context, start: impl FnOnce(&str, (u32, u32)) -> Option<SilentLoop>) {
        let card = self.under_mouse.take().filter(|_| only_looking(ctx));
        let Some(card) = card else {
            self.stop();
            return;
        };
        let now = ctx.input(|i| i.time);
        let since = match &self.resting {
            Some((resting, since)) if *resting == card => *since,
            _ => {
                self.stop();
                self.resting = Some((card.clone(), now));
                now
            }
        };
        if !self.started {
            let left = since + REST_SECS - now;
            if left > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
                return;
            }
            let size = card.place.size() * ctx.pixels_per_point();
            let size = ((size.x as u32).min(LARGEST.0), (size.y as u32).min(LARGEST.1));
            self.started = true;
            self.playing = start(&card.clip, size);
        }
        match self.playing.as_ref().map(SilentLoop::poll) {
            Some(Ok(image)) => match &mut self.picture {
                Some(picture) => picture.set(image, TextureOptions::LINEAR),
                None => self.picture = Some(ctx.load_texture("hover_preview", image, TextureOptions::LINEAR)),
            },
            Some(Err(TryRecvError::Disconnected)) => (self.playing, self.picture) = (None, None),
            _ => {}
        }
    }

    /// Ends FFmpeg, which has the video open, and lets go of the picture.
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    pub fn is_playing(&self) -> bool {
        self.picture.is_some()
    }
}

/// Whether the window is in use, and nothing in it but the mouse.
fn only_looking(ctx: &Context) -> bool {
    ctx.input(|i| i.focused && !i.pointer.any_down() && i.raw.hovered_files.is_empty())
        && !ctx.is_context_menu_open()
        && ctx.memory(|m| !m.any_popup_open() && m.top_modal_layer().is_none())
}

/// Plays a clip as the viewer would: what's kept of it, with the hidden parts covered. `open` is
/// what the viewer last had open. If the saved edit can't be read, nothing is shown.
pub fn play_clip(
    ctx: &Context,
    clip: &ClipMetadata,
    clips: &[ClipMetadata],
    open: Option<&ViewerState>,
    size: (u32, u32),
) -> Option<SilentLoop> {
    if clip.duration_secs <= 0.0 || clip.width == 0 || clip.height == 0 {
        return None;
    }
    let mut state = ViewerState::for_clip(clip);
    state.restore(EditList::load(&clip.file_path).ok()?, clips);
    if let Some(open) = open.filter(|vs| vs.clip_id == clip.id) {
        // In case it couldn't be saved.
        state.edit.blur.clone_from(&open.edit.blur);
    }
    state.room = size;
    let ctx = ctx.clone();
    let timeline = state.timeline(clip, clips);
    SilentLoop::start(discover_ffmpeg().ok()?, timeline, state.range(), move || ctx.request_repaint())
}
