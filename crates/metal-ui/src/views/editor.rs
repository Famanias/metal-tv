//! The multi-part timeline, and the pieces it shares with the plain trim timeline.

use crate::icons::{ghost_icon_button, VectorIcon};
use crate::player::ClipPlayer;
use crate::theme::{
    mono, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_HOVER, BORDER_ACTIVE, STATUS_LIVE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::viewer::{format_timestamp_precise, ViewerAction, ViewerState};
use crate::widgets::{fit_text, keys_are_free, paint_image_cover, paint_text_left, Button, ButtonKind};
use egui::{
    vec2, Align, Color32, CornerRadius, Key, Layout, Modifiers, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder,
};
use metal_core::edit::{locate, BlurBox, Segment};
use metal_core::models::{ClipMetadata, TrackKind, SessionEvent};

#[derive(Debug, Clone, Default)]
pub struct EditorUi {
    pub selected: usize,
    /// First second shown and how many. `None` shows everything.
    pub view: Option<(f64, f64)>,
    /// Marked moment whose menu is open.
    pub marker: Option<usize>,
}

const TOOLBAR_H: f32 = 28.0;
const STRIP_H: f32 = 44.0;
const LANE_H: f32 = 16.0;
const SCROLL_H: f32 = 5.0;
const MARKER_H: f32 = 14.0;
const PAD: f32 = 8.0;
const CLOSEST_VIEW_SECS: f64 = 1.0;

pub fn editor_height(lanes: usize) -> f32 {
    PAD * 2.0 + TOOLBAR_H + 6.0 + MARKER_H + STRIP_H + lanes as f32 * LANE_H + 5.0 + SCROLL_H
}

pub fn track_color(kind: TrackKind) -> Color32 {
    match kind {
        TrackKind::Mix => TEXT_SECONDARY,
        TrackKind::Game => TEXT_PRIMARY,
        TrackKind::Voice => Color32::from_rgb(0x60, 0xA5, 0xFA),
        TrackKind::Mic => STATUS_LIVE,
    }
}

/// The stretch of time a timeline shows, and where it's drawn.
#[derive(Clone, Copy)]
pub struct Scale {
    pub area: Rect,
    pub start: f64,
    pub secs: f64,
}

impl Scale {
    pub fn x(&self, secs: f64) -> f32 {
        self.area.left() + ((secs - self.start) / self.secs) as f32 * self.area.width()
    }

    pub fn secs(&self, x: f32) -> f64 {
        let along = ((x - self.area.left()) / self.area.width().max(1.0)).clamp(0.0, 1.0);
        self.start + f64::from(along) * self.secs
    }
}

/// Frames along one part. Cells are counted from the part's start, so they stay put while the
/// timeline is scrolled.
pub fn paint_frames(ui: &mut Ui, player: &mut ClipPlayer, scale: Scale, from: f64, part: &Segment) {
    let area = scale.area;
    let (left, right) = (scale.x(from), scale.x(from + part.duration()));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(area));
    let shown = Rect::from_x_y_ranges(left..=right, area.y_range()).intersect(area);
    ui.set_clip_rect(shown.intersect(ui.clip_rect()));
    ui.painter().rect_filled(shown, 0.0, BG_CONTROL);
    let cell_w = area.height() * 16.0 / 9.0;
    let cell_secs = f64::from(cell_w) / f64::from(area.width().max(1.0)) * scale.secs;
    // The small pictures come straight from the video, so what's hidden is covered here.
    let boxes: Vec<Rect> = match player.timeline().sources.get(&part.source) {
        Some(source) => source.boxes.iter().map(|b| on_cell(b, source.size, vec2(cell_w, area.height()))).collect(),
        None => Vec::new(),
    };
    let first = ((shown.left() - left) / cell_w).floor().max(0.0) as usize;
    for i in first.. {
        let x = left + i as f32 * cell_w;
        if x >= shown.right() {
            break;
        }
        let cell = Rect::from_min_size(Pos2::new(x, area.top()), vec2(cell_w, area.height()));
        let secs = (part.start + (i as f64 + 0.5) * cell_secs).min(part.end);
        if let Some(tex) = player.thumbs.get(&part.source, secs) {
            paint_image_cover(&ui, tex, cell, CornerRadius::ZERO);
            for hidden in &boxes {
                let hidden = hidden.translate(cell.left_top().to_vec2()).intersect(cell);
                ui.painter().rect_filled(hidden, 0.0, BG_CONTROL);
            }
        }
    }
}

/// Where a hidden part is on a small picture, which is cropped to fill its cell.
fn on_cell(b: &BlurBox, size: (u32, u32), cell: egui::Vec2) -> Rect {
    let size = vec2(size.0.max(1) as f32, size.1.max(1) as f32);
    let shown = size * (cell.x / size.x).max(cell.y / size.y);
    let from = (cell - shown) * 0.5 + vec2(b.x, b.y) * shown;
    Rect::from_min_size(from.to_pos2(), vec2(b.w, b.h) * shown)
}

/// Loudness of `kinds` along one part, louder upwards from the bottom of `lane`.
#[allow(clippy::too_many_arguments)]
pub fn paint_waveform(
    ui: &Ui,
    player: &mut ClipPlayer,
    scale: Scale,
    from: f64,
    part: &Segment,
    lane: Rect,
    kinds: &[TrackKind],
    color: Color32,
) {
    const COLUMN: f32 = 2.0;
    let wave = player.waveform(&part.source);
    let wave = wave.lock().unwrap();
    let left = scale.x(from).max(lane.left());
    let right = scale.x(from + part.duration()).min(lane.right());
    let into = |x: f32| part.start + scale.secs(x) - from;
    let mut x = left;
    while x < right {
        let (t0, t1) = (into(x), into((x + COLUMN).min(right)));
        let peak = kinds.iter().filter_map(|k| wave.peak(*k, t0, t1)).reduce(f32::max);
        if let Some(peak) = peak {
            // The square root brings quiet sound up to where it can be seen.
            let h = (peak.sqrt() * lane.height()).max(1.0);
            let bar = Rect::from_min_max(
                Pos2::new(x, lane.bottom() - h),
                Pos2::new(x + COLUMN - 0.5, lane.bottom()),
            );
            ui.painter().rect_filled(bar, 0.0, color);
        }
        x += COLUMN;
    }
}

pub fn paint_playhead(ui: &Ui, x: f32, top: f32, bottom: f32) {
    let p = ui.painter();
    p.vline(x, (top - 2.0)..=(bottom + 2.0), Stroke::new(2.0_f32, TEXT_PRIMARY));
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(x - 5.0, top - 6.0),
            Pos2::new(x + 5.0, top - 6.0),
            Pos2::new(x, top + 1.0),
        ],
        TEXT_PRIMARY,
        Stroke::NONE,
    ));
}

/// Marked moments, each a diamond with a menu. It stands on `top`.
pub fn marker_name(event: &SessionEvent) -> &str {
    match event.label.as_str() {
        "" if event.kind == "bookmark" => "Bookmark",
        "" => &event.kind,
        label => label,
    }
}

pub fn show_markers(
    ui: &mut Ui,
    scale: Scale,
    top: f32,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    action: &mut ViewerAction,
) {
    let mut chosen = None;
    for (i, (at, moment, event)) in state.markers(clip).into_iter().enumerate() {
        let x = scale.x(at);
        if x < scale.area.left() - 1.0 || x > scale.area.right() + 1.0 {
            continue;
        }
        let hit = Rect::from_center_size(Pos2::new(x, top - 6.0), vec2(14.0, 14.0));
        let resp = ui.interact(hit, ui.id().with(("marker", i)), Sense::click());
        let name = marker_name(event);
        let title = format!("{name} at {}", format_timestamp_precise(moment));
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title.as_str())
        });
        let open = state.editor.marker == Some(i);
        let r = if resp.hovered() || resp.has_focus() || open { 6.0 } else { 4.5 };
        let c = hit.center();
        let diamond = [vec2(0.0, -r), vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0)];
        ui.painter().add(egui::Shape::convex_polygon(
            diamond.map(|d| c + d).to_vec(),
            TEXT_PRIMARY,
            Stroke::new(1.5_f32, BG_CANVAS),
        ));
        let popup = ui.id().with(("marker_menu", i));
        if resp.clicked() {
            state.editor.marker = Some(i);
            ui.memory_mut(|m| m.toggle_popup(popup));
        }
        let above = egui::AboveOrBelow::Above;
        let close = egui::PopupCloseBehavior::CloseOnClick;
        egui::popup_above_or_below_widget(ui, popup, &resp, above, close, |ui| {
            ui.set_min_width(190.0);
            ui.label(egui::RichText::new(&title).font(mono(11.0)).color(TEXT_SECONDARY));
            if ui.button("Make a clip around this").clicked() {
                chosen = Some((moment, true));
            }
            if ui.button("Go to this moment").clicked() {
                chosen = Some((at, false));
            }
        });
        if !ui.memory(|m| m.is_popup_open(popup)) {
            if open {
                state.editor.marker = None;
            }
            resp.on_hover_text(&title);
        }
    }
    match chosen {
        Some((moment, true)) => state.clip_around(clip, moment),
        Some((at, false)) => state.playhead_secs = at,
        None => return,
    }
    *action = ViewerAction::Seek(state.playhead_secs);
}

/// Keeps a view inside the timeline.
fn fit_view((start, secs): (f64, f64), total: f64) -> Option<(f64, f64)> {
    let secs = secs.max(CLOSEST_VIEW_SECS);
    (secs < total - 0.001).then(|| (start.clamp(0.0, total - secs), secs))
}

/// Changes how much is shown, keeping the moment `around` where it is.
fn zoom(view: (f64, f64), total: f64, factor: f64, around: f64) -> Option<(f64, f64)> {
    let secs = (view.1 / factor).max(CLOSEST_VIEW_SECS);
    let along = ((around - view.0) / view.1).clamp(0.0, 1.0);
    fit_view((around - along * secs, secs), total)
}

pub fn show_editor(
    ui: &mut Ui,
    panel: Rect,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    player: &mut ClipPlayer,
    action: &mut ViewerAction,
) {
    let inner = panel.shrink2(vec2(0.0, PAD));
    let bar = Rect::from_min_size(inner.min, vec2(inner.width(), TOOLBAR_H));
    let layout = Layout::left_to_right(Align::Center);
    let mut bar_ui = ui.new_child(UiBuilder::new().max_rect(bar).layout(layout));
    toolbar(&mut bar_ui, clip, state, action);
    if !state.is_editing() {
        return;
    }

    let total = state.range().1.max(0.1);
    let strip = Rect::from_min_size(
        Pos2::new(inner.left(), bar.bottom() + 6.0 + MARKER_H),
        vec2(inner.width(), STRIP_H),
    );
    let lanes = Rect::from_min_max(
        strip.left_bottom(),
        Pos2::new(strip.right(), strip.bottom() + state.tracks.len() as f32 * LANE_H),
    );
    let everything = strip.union(lanes);

    // Follow the playhead when it runs out of view, a page at a time.
    let mut view = state.editor.view.and_then(|v| fit_view(v, total)).unwrap_or((0.0, total));
    if state.playing && state.drag.is_none() {
        let at = state.playhead_secs;
        if at < view.0 || at > view.0 + view.1 {
            view = fit_view((at, view.1), total).unwrap_or((0.0, total));
        }
    }

    let resp = ui.interact(everything, ui.id().with("edit_timeline"), Sense::click_and_drag());
    if let Some(pos) = resp.hover_pos() {
        let (factor, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
        let scale = Scale { area: strip, start: view.0, secs: view.1 };
        if factor != 1.0 {
            view = zoom(view, total, f64::from(factor), scale.secs(pos.x)).unwrap_or((0.0, total));
        } else if scroll != egui::Vec2::ZERO {
            let by = f64::from(scroll.x + scroll.y) / f64::from(strip.width()) * view.1;
            view = fit_view((view.0 - by, view.1), total).unwrap_or((0.0, total));
        }
    }
    state.editor.view = fit_view(view, total);
    let scale = Scale { area: strip, start: view.0, secs: view.1 };

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            state.playhead_secs = scale.secs(pos.x).min(total);
            state.drag = resp.dragged().then_some(super::viewer::TimelineDrag::Playhead);
            if let Some((i, _)) = locate(&state.edit.segments, state.playhead_secs) {
                state.editor.selected = i;
            }
            *action = ViewerAction::Seek(state.playhead_secs);
        }
    }
    if resp.drag_stopped() {
        state.drag = None;
        *action = ViewerAction::Seek(state.playhead_secs);
    }

    // Parts
    let timeline = player.timeline();
    let mut from = 0.0;
    for (i, part) in state.edit.segments.clone().iter().enumerate() {
        let to = from + part.duration();
        let (x0, x1) = (scale.x(from), scale.x(to));
        if x1 < strip.left() || x0 > strip.right() {
            from = to;
            continue;
        }
        paint_frames(ui, player, scale, from, part);
        for (n, track) in state.tracks.iter().enumerate() {
            let top = lanes.top() + n as f32 * LANE_H;
            let lane = Rect::from_min_size(
                Pos2::new(lanes.left(), top + 2.0),
                vec2(lanes.width(), LANE_H - 2.0),
            );
            let muted = track.volume() == 0.0;
            let color = if muted { BORDER_ACTIVE } else { track_color(track.kind) };
            paint_waveform(ui, player, scale, from, part, lane, &[track.kind], color);
        }
        let shown = Rect::from_x_y_ranges(x0..=x1, everything.y_range()).intersect(everything);
        let p = ui.painter();
        if i > 0 && x0 >= strip.left() {
            p.vline(x0, everything.y_range(), Stroke::new(3.0_f32, BG_CANVAS));
        }
        let title = match timeline.sources.get(&part.source) {
            _ if part.source == clip.file_path => None,
            Some(source) => Some(source.title.as_str()),
            None => Some("Missing clip"),
        };
        if let Some(title) = title.filter(|_| shown.width() > 40.0) {
            let g = fit_text(ui, title, egui::FontId::proportional(12.0), TEXT_PRIMARY, shown.width() - 20.0);
            let tag = Rect::from_min_size(shown.min + vec2(4.0, 4.0), g.size() + vec2(8.0, 4.0));
            p.rect_filled(tag, 3.0, Color32::from_black_alpha(170));
            paint_text_left(ui, g, tag.left() + 4.0, tag.center().y);
        }
        if i == state.editor.selected && state.edit.segments.len() > 1 {
            let outline = Rect::from_x_y_ranges(shown.x_range(), strip.y_range());
            let stroke = Stroke::new(2.0_f32, ACCENT_AMBER);
            ui.painter().rect_stroke(outline, 2.0, stroke, StrokeKind::Inside);
        }
        from = to;
    }

    show_markers(ui, scale, strip.top(), clip, state, action);
    let x = scale.x(state.playhead_secs);
    if x >= strip.left() - 1.0 && x <= strip.right() + 1.0 {
        paint_playhead(ui, x, strip.top(), everything.bottom());
    }
    scrollbar(ui, inner, state, total);
}

/// Shows which stretch is in view, and moves it.
fn scrollbar(ui: &mut Ui, inner: Rect, state: &mut ViewerState, total: f64) {
    let Some((start, secs)) = state.editor.view else {
        return;
    };
    let rail = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - SCROLL_H), inner.max);
    let x = |t: f64| rail.left() + (t / total) as f32 * rail.width();
    let thumb = Rect::from_x_y_ranges(x(start)..=x(start + secs).max(x(start) + 12.0), rail.y_range());
    let id = ui.id().with("edit_scroll");
    let resp = ui.interact(rail.expand2(vec2(0.0, 3.0)), id, Sense::drag());
    if resp.dragged() {
        let by = f64::from(resp.drag_delta().x / rail.width()) * total;
        state.editor.view = fit_view((start + by, secs), total);
    }
    let lit = resp.hovered() || resp.dragged();
    ui.painter().rect_filled(rail, 2.5, BG_CONTROL);
    ui.painter()
        .rect_filled(thumb, 2.5, if lit { TEXT_SECONDARY } else { BORDER_ACTIVE });
}

fn toolbar(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, action: &mut ViewerAction) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let roomy = ui.available_width() > 620.0;
    // Without room for its words, a button is only its icon.
    let button = |ui: &mut Ui, text, icon, tip: &str| {
        if roomy {
            let button = Button::new(ButtonKind::Secondary, text).icon(icon).height(TOOLBAR_H);
            return ui.add(button).on_hover_text(tip);
        }
        let color = if ui.is_enabled() { TEXT_PRIMARY } else { BORDER_ACTIVE };
        ghost_icon_button(ui, icon, TOOLBAR_H, color, BG_HOVER, tip)
    };
    let free = keys_are_free(ui.ctx());
    let pressed = |ui: &Ui, key| free && ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let several = state.edit.segments.len() > 1;

    if button(ui, "Split", VectorIcon::Scissors, "Cut at the playhead (S)").clicked()
        || pressed(ui, Key::S)
    {
        state.split(clip);
    }
    let delete = ui
        .add_enabled_ui(several, |ui| button(ui, "Delete part", VectorIcon::Trash, "Delete the selected part (Del)"))
        .inner
        .on_disabled_hover_text("Split the clip first");
    if delete.clicked() || pressed(ui, Key::Delete) {
        state.delete_selected();
    }
    if button(ui, "Add clip", VectorIcon::Plus, "Join another clip on").clicked() {
        *action = ViewerAction::AddClip;
    }
    ui.add_space(4.0);
    let icon = |ui: &mut Ui, enabled: bool, icon, tip: &str| {
        let color = if enabled { TEXT_SECONDARY } else { BORDER_ACTIVE };
        ui.add_enabled_ui(enabled, |ui| {
            ghost_icon_button(ui, icon, TOOLBAR_H, color, BG_HOVER, tip).clicked()
        })
        .inner
    };
    let (i, last) = (state.editor.selected, state.edit.segments.len().saturating_sub(1));
    if icon(ui, i > 0, VectorIcon::MoveLeft, "Move this part earlier") {
        state.move_selected(-1);
    }
    if icon(ui, i < last, VectorIcon::MoveRight, "Move this part later") {
        state.move_selected(1);
    }
    if icon(ui, !state.undo.is_empty(), VectorIcon::Undo, "Undo (Ctrl+Z)") {
        state.undo();
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let done = Button::new(ButtonKind::Secondary, "Simple trim").height(TOOLBAR_H);
        let tip = if several {
            "Go back to one clip. Undo brings the parts back."
        } else {
            "Go back to dragging the two ends"
        };
        if ui.add(done).on_hover_text(tip).clicked() {
            state.stop_editing(clip);
        }
        ui.add_space(6.0);
        let total = state.range().1.max(0.1);
        let view = state.editor.view.unwrap_or((0.0, total));
        let at = state.playhead_secs;
        if icon(ui, view.1 > CLOSEST_VIEW_SECS, VectorIcon::Plus, "Zoom in (Ctrl + wheel)") {
            state.editor.view = zoom(view, total, 2.0, at);
        }
        if icon(ui, state.editor.view.is_some(), VectorIcon::Minimize, "Zoom out (Ctrl + wheel)") {
            state.editor.view = zoom(view, total, 0.5, at);
        }
        let parts = state.edit.segments.len();
        let text = format!("{parts} part{}", if parts == 1 { "" } else { "s" });
        let g = fit_text(ui, &text, mono(11.0), TEXT_MUTED, ui.available_width());
        let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 8.0, TOOLBAR_H), Sense::hover());
        paint_text_left(ui, g, r.left(), r.center().y);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_part_is_where_the_cropped_picture_shows_it() {
        let middle = BlurBox { x: 0.25, y: 0.5, w: 0.5, h: 0.25, style: Default::default() };
        let cell = vec2(160.0, 90.0);
        let wide = on_cell(&middle, (1920, 1080), cell);
        assert_eq!(wide, Rect::from_min_size(Pos2::new(40.0, 45.0), vec2(80.0, 22.5)));
        // A tall video loses its top and bottom.
        let tall = on_cell(&middle, (1080, 1920), cell);
        assert_eq!((tall.left(), tall.width()), (40.0, 80.0));
        assert!((tall.top() - 45.0).abs() < 0.1 && (tall.height() - 71.1).abs() < 0.1);
    }

    #[test]
    fn zooming_keeps_the_moment_in_place_and_stays_inside() {
        let total = 2400.0;
        let near = zoom((0.0, total), total, 4.0, 1200.0).unwrap();
        assert_eq!(near, (900.0, 600.0), "the middle stays in the middle");
        assert_eq!(zoom((0.0, total), total, 4.0, 0.0), Some((0.0, 600.0)));
        assert_eq!(zoom(near, total, 0.1, 1200.0), None, "zoomed all the way out");
        assert_eq!(fit_view((2300.0, 600.0), total), Some((1800.0, 600.0)));
    }
}
