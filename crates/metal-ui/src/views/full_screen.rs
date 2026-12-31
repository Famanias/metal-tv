//! Only the video, over the whole screen. The controls come with the mouse and go again.

use crate::icons::{ghost_icon_button, VectorIcon};
use crate::theme::{mono, ACCENT_AMBER, BG_HOVER, TEXT_FAINT, TEXT_ON_PICTURE, TEXT_PRIMARY};
use crate::views::editor::Scale;
use crate::views::moments::show_markers;
use crate::views::viewer::{
    format_timestamp_precise, paint_said, video_clicks, TimelineDrag, ViewerAction, ViewerState,
};
use crate::widgets::{fit_text, paint_fade, paint_image_contain, paint_text_left};
use egui::{
    vec2, Align, Color32, Context, CornerRadius, CursorIcon, Layout, Pos2, Rect, Sense, TextureHandle, Ui,
    UiBuilder, ViewportCommand, WidgetInfo,
};
use metal_core::models::ClipMetadata;
use std::time::Duration;

const SHOWN_SECS: f64 = 2.0;
const BUTTON: f32 = 36.0;
const MARGIN: f32 = 24.0;
pub const SEEK_BAR: &str = "full_screen_seek";

#[derive(Default)]
pub struct FullScreen {
    on: bool,
    /// When something last brought the controls.
    woken_at: f64,
    from_maximized: bool,
    mouse: Option<Pos2>,
}

impl FullScreen {
    /// How it looks, but in a window. For QA screens.
    pub fn in_window() -> Self {
        Self { on: true, ..Self::default() }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Leaving puts the window back where it was.
    pub fn set(&mut self, ctx: &Context, on: bool) {
        if self.on == on {
            return;
        }
        self.on = on;
        self.wake(ctx);
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
        if on {
            self.from_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        } else if self.from_maximized {
            // Windows counts it as maximized all along, so it would stay as large as the screen and
            // cover the taskbar.
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
    }

    pub fn wake(&mut self, ctx: &Context) {
        self.woken_at = ctx.input(|i| i.time);
    }

    /// Call in every frame. Windows also reports the mouse when it hasn't moved.
    pub fn follow_mouse(&mut self, ctx: &Context) {
        let mouse = ctx.input(|i| i.pointer.latest_pos());
        if std::mem::replace(&mut self.mouse, mouse) != mouse {
            self.wake(ctx);
        }
    }

    /// Seconds until the controls go, or `None` if they're gone.
    fn shown_for(&self, ctx: &Context) -> Option<f64> {
        let in_use = ctx.input(|i| i.pointer.any_down())
            || ctx.is_context_menu_open()
            || ctx.memory(|m| m.focused().is_some() || m.any_popup_open() || m.top_modal_layer().is_some());
        let idle = ctx.input(|i| i.time) - self.woken_at;
        let left = if in_use { SHOWN_SECS } else { SHOWN_SECS - idle };
        (left > 0.0).then_some(left)
    }
}

/// `ends`: whether there's a clip before and after this one.
#[allow(clippy::too_many_arguments)]
pub fn show_full_screen(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    picture: Option<&TextureHandle>,
    full: &FullScreen,
    ends: (bool, bool),
    action: &mut ViewerAction,
) {
    let ctx = ui.ctx().clone();
    let area = ui.max_rect();
    ui.allocate_rect(area, Sense::hover());
    ui.painter().rect_filled(area, 0.0, Color32::BLACK);
    if let Some(picture) = picture {
        paint_image_contain(ui, picture, area, CornerRadius::ZERO);
    }
    video_clicks(ui, area, state, action);
    paint_said(ui, area.with_min_y(area.top() + 16.0), state);

    let left = full.shown_for(&ctx);
    match left {
        Some(left) => ctx.request_repaint_after(Duration::from_secs_f64(left)),
        None => ctx.set_cursor_icon(CursorIcon::None),
    }
    let shown = ctx.animate_bool_with_time(egui::Id::new("full_screen_controls"), left.is_some(), 0.2);
    if shown == 0.0 {
        return;
    }
    let ui = &mut ui.new_child(UiBuilder::new().max_rect(area));
    ui.set_opacity(shown);
    let shade = area.with_min_y(area.bottom() - 150.0);
    paint_fade(ui.painter(), shade, Color32::TRANSPARENT, Color32::from_black_alpha(225), false);

    let row = Rect::from_min_max(
        Pos2::new(area.left() + MARGIN, area.bottom() - 14.0 - BUTTON),
        Pos2::new(area.right() - MARGIN, area.bottom() - 14.0),
    );
    let bar = Rect::from_min_max(Pos2::new(row.left(), row.top() - 18.0), Pos2::new(row.right(), row.top() - 14.0));
    seek_bar(ui, bar, clip, state, action);

    // The first icon lines up with the bar, not the space around it.
    let row = row.expand2(vec2(8.0, 0.0));
    let place = |layout| UiBuilder::new().max_rect(row).layout(layout);
    let mut left = ui.new_child(place(Layout::left_to_right(Align::Center)));
    left.spacing_mut().item_spacing.x = 4.0;
    let button = |ui: &mut Ui, icon, tip: &str| {
        ghost_icon_button(ui, icon, BUTTON, TEXT_PRIMARY, BG_HOVER, tip).clicked()
    };
    let (icon, tip) = play_look(state.playing);
    if button(&mut left, icon, tip) {
        state.playing = !state.playing;
        *action = ViewerAction::TogglePlay;
    }
    if let Some(by) = other_clip_buttons(&mut left, BUTTON, ends) {
        *action = ViewerAction::OtherClip(by);
    }
    left.add_space(8.0);
    let total = if state.is_editing() { state.trimmed_duration() } else { state.total(clip) };
    let time = format!("{} / {}", format_timestamp_precise(state.playhead_secs), format_timestamp_precise(total));
    let time = fit_text(&left, &time, mono(13.0), TEXT_PRIMARY, 260.0);
    paint_text_left(&left, time, left.cursor().left(), row.center().y);

    let mut right = ui.new_child(place(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 4.0;
    if button(&mut right, VectorIcon::LeaveFullScreen, "Leave full screen (F)") {
        *action = ViewerAction::FullScreen;
    }
    if button(&mut right, VectorIcon::Camera, SAVE_PICTURE) {
        *action = ViewerAction::SavePicture;
    }
}

pub const SAVE_PICTURE: &str = "Save this moment as a picture (P)";

pub fn play_look(playing: bool) -> (VectorIcon, &'static str) {
    if playing { (VectorIcon::Pause, "Pause (Space)") } else { (VectorIcon::Play, "Play (Space)") }
}

/// The clips before and after this one in the library. Returns which way was clicked.
pub fn other_clip_buttons(ui: &mut Ui, size: f32, ends: (bool, bool)) -> Option<isize> {
    let mut clicked = None;
    for (there, icon, tip, none, by) in [
        (ends.0, VectorIcon::ChevronLeft, "Previous clip (Page Up)", FIRST_CLIP, -1),
        (ends.1, VectorIcon::ChevronRight, "Next clip (Page Down)", LAST_CLIP, 1),
    ] {
        ui.add_enabled_ui(there, |ui| {
            let color = if there { TEXT_PRIMARY } else { TEXT_FAINT };
            if ghost_icon_button(ui, icon, size, color, BG_HOVER, tip).on_disabled_hover_text(none).clicked() {
                clicked = Some(by);
            }
        });
    }
    clicked
}

pub const FIRST_CLIP: &str = "This is the first clip";
pub const LAST_CLIP: &str = "This is the last clip";

fn seek_bar(ui: &mut Ui, bar: Rect, clip: &ClipMetadata, state: &mut ViewerState, action: &mut ViewerAction) {
    let total = state.total(clip).max(0.1);
    let resp = ui.interact(bar.expand2(vec2(0.0, 9.0)), egui::Id::new(SEEK_BAR), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::slider(true, state.playhead_secs, "Position in the clip"));
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
        let along = ((at.x - bar.left()) / bar.width().max(1.0)).clamp(0.0, 1.0);
        state.playhead_secs = f64::from(along) * total;
        state.drag = resp.dragged().then_some(TimelineDrag::Playhead);
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    if resp.drag_stopped() {
        state.drag = None;
        *action = ViewerAction::Seek(state.playhead_secs);
    }
    let x = |secs: f64| bar.left() + (secs / total).clamp(0.0, 1.0) as f32 * bar.width();
    let p = ui.painter();
    p.rect_filled(bar, 0.0, Color32::from_white_alpha(45));
    // What a trim keeps is brighter.
    let (start, end) = state.range();
    p.rect_filled(Rect::from_x_y_ranges(x(start)..=x(end), bar.y_range()), 0.0, TEXT_ON_PICTURE.gamma_multiply(0.45));
    let at = x(state.playhead_secs);
    p.rect_filled(bar.with_max_x(at), 0.0, ACCENT_AMBER);
    let scale = Scale { area: bar, start: 0.0, secs: total };
    show_markers(ui, scale, bar.center().y, clip, state, action);
    let p = ui.painter();
    let knob = if resp.hovered() || resp.dragged() || resp.has_focus() { 8.0 } else { 6.0 };
    p.circle_filled(Pos2::new(at, bar.center().y), knob, ACCENT_AMBER);
}
