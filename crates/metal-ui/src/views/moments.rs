//! The marked moments of the open clip: on the timeline, in the column, and the row above the
//! timeline that adds bookmarks and picks which kinds are shown.

use crate::icons::{ghost_icon_button, paint_icon, VectorIcon};
use crate::moment_icons::{paint_moment, MomentIcon};
use crate::player::ClipPlayer;
use crate::theme::{
    mono, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_HOVER, TEXT_FAINT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::details::ClipEdit;
use crate::views::editor::{paint_frames, zoom_buttons, Scale};
use crate::views::library::menu_item;
use crate::views::rename_modal::{show_rename_modal, RenameModalAction, Renaming};
use crate::views::viewer::{tool, ViewerAction, ViewerState};
use crate::widgets::{combo, combo_width, fit_text, hint, paint_focus, paint_text_left};
use egui::{
    vec2, Align, Context, FontId, Layout, PopupCloseBehavior, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder,
    WidgetInfo, WidgetType,
};
use metal_core::edit::Segment;
use metal_core::models::{ClipMetadata, SessionEvent};
use metal_core::moments::{is_bookmark, name, short_name, MomentKind};
use std::collections::BTreeMap;

pub const BAR_H: f32 = 30.0;
/// Of a badge on the timeline.
const RADIUS: f32 = 10.0;
/// Two bookmarks closer together than this can only be one added twice.
const SAME_MOMENT_MS: u64 = 100;
const ADD_TIP: &str = "Add a bookmark here (B)";

#[derive(Debug, Clone, Default)]
pub struct MomentsUi {
    /// Kinds that the filter leaves out.
    pub hidden: Vec<MomentKind>,
    /// The bookmark that's being named, by its time in the clip.
    naming: Option<(u64, Renaming)>,
    /// A change to the clip's bookmarks, for `MetalApp` to save.
    pub edit: Option<ClipEdit>,
}

/// A marked moment where it falls on the timeline.
#[derive(Debug, Clone, Copy)]
pub struct Marker<'a> {
    /// On the timeline.
    pub at: f64,
    /// In the clip.
    pub moment: f64,
    pub event: &'a SessionEvent,
}

fn clock(secs: f64) -> String {
    // Never later than the moment is.
    let secs = secs.max(0.0) as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn icon_of(kind: MomentKind) -> MomentIcon {
    match kind {
        MomentKind::Bookmark => MomentIcon::Bookmark,
        MomentKind::Kill => MomentIcon::Kill,
        MomentKind::Multi(n) => MomentIcon::Multi(n),
        MomentKind::Ace => MomentIcon::Ace,
        MomentKind::Steal => MomentIcon::Steal,
    }
}

impl ViewerState {
    /// The moments the filter lets through, in the order they're reached.
    pub fn shown_markers<'a>(&self, clip: &'a ClipMetadata) -> Vec<Marker<'a>> {
        let mut shown: Vec<_> = self
            .markers(clip)
            .into_iter()
            .map(|(at, moment, event)| Marker { at, moment, event })
            .filter(|m| !self.moments.hidden.contains(&MomentKind::of(m.event)))
            .collect();
        shown.sort_by(|a, b| a.at.total_cmp(&b.at));
        shown
    }

    /// Marks what's on screen. The app saves it after this frame.
    pub fn add_bookmark(&mut self, ctx: &Context, clip: &ClipMetadata) {
        let Some(moment) = self.moment_of(clip) else {
            self.say(ctx, "This part is from another clip.");
            return;
        };
        let at_ms = (moment * 1000.0).round() as u64;
        self.moments.hidden.retain(|kind| *kind != MomentKind::Bookmark);
        let there = |e: &&SessionEvent| is_bookmark(e) && e.at_ms.abs_diff(at_ms) < SAME_MOMENT_MS;
        if clip.events.iter().any(|e| there(&e)) {
            self.say(ctx, "There's a bookmark here already.");
            return;
        }
        self.moments.edit = Some(ClipEdit::AddBookmark(at_ms));
        self.say(ctx, format!("Bookmark added at {}", clock(self.playhead_secs)));
    }

    /// Goes to `at`, also if the timeline is zoomed in on something else.
    fn jump_to(&mut self, clip: &ClipMetadata, at: f64, action: &mut ViewerAction) {
        self.playhead_secs = at;
        self.bring_into_view(at, self.total(clip));
        *action = ViewerAction::Seek(at);
    }
}

/// What was picked on a moment.
enum Pick {
    Go(f64),
    ClipAround(f64),
    Rename(u64, String),
    Delete(u64),
}

impl Pick {
    fn rename(event: &SessionEvent) -> Self {
        Self::Rename(event.at_ms, event.label.clone())
    }

    fn apply(self, clip: &ClipMetadata, state: &mut ViewerState, action: &mut ViewerAction) {
        match self {
            Self::Go(at) => state.jump_to(clip, at, action),
            Self::ClipAround(moment) => {
                state.clip_around(clip, moment);
                state.jump_to(clip, state.playhead_secs, action);
            }
            Self::Rename(at_ms, name) => {
                state.moments.naming = Some((at_ms, Renaming::bookmark(clip.id.clone(), name)));
            }
            Self::Delete(at_ms) => state.moments.edit = Some(ClipEdit::RemoveBookmark(at_ms)),
        }
    }
}

/// The right-click menu of a moment, on the timeline and in the list.
fn moment_menu(ui: &mut Ui, marker: &Marker) -> Option<Pick> {
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut picked = None;
    if menu_item(ui, VectorIcon::Scissors, "Make a clip around this", true) {
        picked = Some(Pick::ClipAround(marker.moment));
    }
    if is_bookmark(marker.event) {
        if menu_item(ui, VectorIcon::Pencil, "Rename", true) {
            picked = Some(Pick::rename(marker.event));
        }
        if menu_item(ui, VectorIcon::Trash, "Delete", true) {
            picked = Some(Pick::Delete(marker.event.at_ms));
        }
    }
    picked
}

/// Asks for a bookmark's name, if one is being named.
pub fn name_dialog(ctx: &Context, state: &mut ViewerState) {
    let Some((at_ms, naming)) = &mut state.moments.naming else { return };
    match show_rename_modal(ctx, naming) {
        RenameModalAction::None => return,
        RenameModalAction::Cancel => {}
        RenameModalAction::Confirm => {
            state.moments.edit = Some(ClipEdit::RenameBookmark(*at_ms, naming.title.clone()));
        }
    }
    state.moments.naming = None;
}

/// Puts what would overlap together. `xs` go up, and so do the groups: the middle of each, and
/// which of `xs` it starts with and ends before.
fn grouped(xs: &[f32], apart: f32) -> Vec<(f32, usize, usize)> {
    let mut groups: Vec<(f32, usize, usize)> = Vec::new();
    for (i, x) in xs.iter().enumerate() {
        let mut last = (*x, i, i + 1);
        // A group that grew may reach the one before it.
        while let Some(before) = groups.last().copied().filter(|g| last.0 - g.0 < apart) {
            groups.pop();
            let (a, b) = ((before.2 - before.1) as f32, (last.2 - last.1) as f32);
            last = ((before.0 * a + last.0 * b) / (a + b), before.1, last.2);
        }
        groups.push(last);
    }
    groups
}

/// The badges along `scale`, with their middle at `y`. Returns whether the mouse is on one.
pub fn show_markers(
    ui: &mut Ui,
    scale: Scale,
    y: f32,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    action: &mut ViewerAction,
) -> bool {
    let markers = state.shown_markers(clip);
    let current = current_moment(&markers, state.playhead_secs);
    // Grouped before leaving out what's outside, so scrolling doesn't change the groups.
    let xs: Vec<f32> = markers.iter().map(|m| scale.x(m.at)).collect();
    let mut picked = None;
    let mut label = None;
    let mut on_one = false;
    for (x, from, to) in grouped(&xs, RADIUS * 2.0) {
        if x < scale.area.left() - 1.0 || x > scale.area.right() + 1.0 {
            continue;
        }
        let group = &markers[from..to];
        let (first, last) = (&group[0], &group[group.len() - 1]);
        let time = match (clock(first.at), clock(last.at)) {
            (a, b) if a == b => a,
            (a, b) => format!("{a} to {b}"),
        };
        let (icon, name, does) = match group {
            [one] => (icon_of(MomentKind::of(one.event)), short_name(one.event), "Go to "),
            _ => (MomentIcon::Group(group.len()), format!("{} moments", group.len()), "Show "),
        };
        let center = Pos2::new(x, y);
        let hit = Rect::from_center_size(center, vec2(RADIUS, RADIUS) * 2.0);
        // By its time, so a menu stays with its moment.
        let id = ui.id().with(("moment", from, first.event.at_ms));
        let resp = ui.interact(hit, id, Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{does}{name} at {time}")));

        let list = id.with("list");
        if let [one] = group {
            if resp.clicked() {
                picked = Some(Pick::Go(one.at));
            }
            resp.context_menu(|ui| picked = moment_menu(ui, one).or(picked.take()));
        } else {
            if resp.clicked() || resp.secondary_clicked() {
                ui.memory_mut(|m| m.toggle_popup(list));
            }
            let (above, close) = (egui::AboveOrBelow::Above, PopupCloseBehavior::CloseOnClick);
            egui::popup_above_or_below_widget(ui, list, &resp, above, close, |ui| {
                ui.set_min_width(190.0);
                ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for one in group {
                        if group_row(ui, one) {
                            picked = Some(Pick::Go(one.at));
                        }
                    }
                });
            });
        }

        let open = resp.context_menu_opened() || ui.memory(|m| m.is_popup_open(list));
        let lit = resp.hovered() || resp.has_focus() || open;
        let here = current.is_some_and(|i| (from..to).contains(&i));
        let radius = if lit { RADIUS + 1.5 } else { RADIUS };
        // Sets it apart from the picture behind it.
        ui.painter().circle_filled(center, radius + 1.5, BG_CANVAS);
        paint_moment(ui.painter(), center, radius, icon, here);
        on_one |= resp.hovered() || open;
        if (resp.hovered() || resp.has_focus()) && !open {
            label = Some((center, name, time));
        }
    }
    // After all badges, so none lies on it.
    if let Some((center, name, time)) = label {
        paint_label(ui, scale.area, center, &name, &time);
    }
    if let Some(pick) = picked {
        pick.apply(clip, state, action);
    }
    on_one
}

/// What a badge stands for, above it: `3K 0:53`.
fn paint_label(ui: &Ui, area: Rect, center: Pos2, name: &str, time: &str) {
    let name = fit_text(ui, name, FontId::proportional(12.5), TEXT_PRIMARY, 220.0);
    let time = fit_text(ui, time, mono(11.0), TEXT_SECONDARY, 120.0);
    let (gap, pad) = (7.0, 9.0);
    let size = vec2(name.size().x + gap + time.size().x + pad * 2.0, 22.0);
    let half = size.x * 0.5;
    let x = center.x.max(area.left() + half).min((area.right() - half).max(area.left() + half));
    let plate = Rect::from_center_size(Pos2::new(x, center.y - RADIUS - 16.0), size);
    ui.painter().rect_filled(plate, 4.0, BG_CONTROL);
    let after = plate.left() + pad + name.size().x + gap;
    paint_text_left(ui, name, plate.left() + pad, plate.center().y);
    paint_text_left(ui, time, after, plate.center().y);
}

/// One moment of a group.
fn group_row(ui: &mut Ui, marker: &Marker) -> bool {
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let (name, time) = (short_name(marker.event), clock(marker.at));
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Go to {name} at {time}")));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(row, 4.0, BG_HOVER);
    }
    let icon = icon_of(MomentKind::of(marker.event));
    paint_moment(ui.painter(), row.left_center() + vec2(14.0, 0.0), 9.0, icon, false);
    let text = fit_text(ui, &format!("{time}   {name}"), FontId::proportional(13.0), TEXT_PRIMARY, row.width() - 36.0);
    paint_text_left(ui, text, row.left() + 30.0, row.center().y);
    resp.clicked()
}

/// Above the timeline: adding a bookmark at the left, and what's shown at the right.
pub fn moment_bar(ui: &mut Ui, bar: Rect, clip: &ClipMetadata, state: &mut ViewerState) {
    let place = |layout| UiBuilder::new().max_rect(bar).layout(layout);
    // Its icon lines up with the timeline, not the space around it.
    let from = bar.with_min_x(bar.left() - 9.0);
    let mut left = ui.new_child(UiBuilder::new().max_rect(from).layout(Layout::left_to_right(Align::Center)));
    let ours = state.moment_of(clip).is_some();
    left.add_enabled_ui(ours, |ui| {
        let add = tool(ui, VectorIcon::Bookmark, "Add bookmark", ADD_TIP, TEXT_PRIMARY, true);
        if add.on_disabled_hover_text("This part is from another clip").clicked() {
            state.add_bookmark(ui.ctx(), clip);
        }
    });

    let mut right = ui.new_child(place(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 4.0;
    kind_filter(&mut right, clip, state);
    // A split clip has these in its own toolbar.
    if !state.is_editing() {
        zoom_buttons(&mut right, state, state.total(clip));
    }
}

/// Picks which kinds of moments are shown. Not there for a clip that has only one.
fn kind_filter(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState) {
    let mut kinds: BTreeMap<MomentKind, usize> = BTreeMap::new();
    for (_, _, event) in state.markers(clip) {
        *kinds.entry(MomentKind::of(event)).or_default() += 1;
    }
    let hidden = &mut state.moments.hidden;
    if kinds.len() < 2 && !kinds.keys().any(|kind| hidden.contains(kind)) {
        return;
    }
    let shown = kinds.keys().filter(|kind| !hidden.contains(kind)).count();
    let now = if shown == kinds.len() { "All moments".into() } else { format!("{shown} of {} kinds", kinds.len()) };
    combo("moment_filter", combo_width(ui, &now, 150.0), &now)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(170.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (kind, count) in &kinds {
                let on = !hidden.contains(kind);
                if kind_row(ui, *kind, *count, on) {
                    if on { hidden.push(*kind) } else { hidden.retain(|k| k != kind) }
                }
            }
        })
        .response
        .on_hover_text("Choose which moments are shown");
}

fn kind_row(ui: &mut Ui, kind: MomentKind, count: usize, on: bool) -> bool {
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(170.0), 28.0), Sense::click());
    let name = kind.plural();
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, format!("Show {name}")));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(row, 4.0, BG_HOVER);
    }
    paint_focus(ui, &resp, row);
    let color = if on { TEXT_PRIMARY } else { TEXT_MUTED };
    paint_moment(ui.painter(), row.left_center() + vec2(15.0, 0.0), 9.0, icon_of(kind), false);
    let text = fit_text(ui, &format!("{name}  ({count})"), FontId::proportional(13.0), color, row.width() - 60.0);
    paint_text_left(ui, text, row.left() + 32.0, row.center().y);
    if on {
        let check = Rect::from_center_size(row.right_center() - vec2(15.0, 0.0), vec2(14.0, 14.0));
        paint_icon(ui.painter(), check, VectorIcon::Check, ACCENT_AMBER);
    }
    resp.clicked()
}

/// The moments as a list, to jump to.
pub fn show_moments(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    player: &mut ClipPlayer,
    picture_h: f32,
    action: &mut ViewerAction,
) {
    let markers = state.shown_markers(clip);
    if markers.is_empty() {
        hint(ui, match state.markers(clip).is_empty() {
            true => "Press your bookmark key while you play, or click Add bookmark, and the moment is listed here.",
            false => "The filter above the timeline hides every moment in this clip.",
        });
        return;
    }
    let current = current_moment(&markers, state.playhead_secs);
    let mut picked = None;
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, marker) in markers.iter().enumerate() {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), picture_h), Sense::click());
        let (name, time) = (name(marker.event), clock(marker.at));
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Go to {name} at {time}")));
        if resp.clicked() {
            picked = Some(Pick::Go(marker.at));
        }
        resp.context_menu(|ui| picked = moment_menu(ui, marker).or(picked.take()));
        if !ui.is_rect_visible(row) {
            // Its picture would have to be read from the video.
            continue;
        }
        let lit = resp.hovered() || resp.context_menu_opened();
        if lit {
            ui.painter().rect_filled(row, 0.0, BG_HOVER);
        }
        paint_focus(ui, &resp, row);
        let picture = Rect::from_min_size(row.min, vec2((picture_h * 16.0 / 9.0).round(), picture_h));
        let part = Segment::new(&clip.file_path, marker.moment, marker.moment + 0.2);
        paint_frames(ui, player, Scale { area: picture, start: 0.0, secs: 0.2 }, 0.0, &part);
        let badge = Pos2::new(picture.right() + 20.0, row.center().y);
        paint_moment(ui.painter(), badge, 10.0, icon_of(MomentKind::of(marker.event)), current == Some(i));

        let mut right = row.right();
        if is_bookmark(marker.event) {
            let color = if lit { TEXT_SECONDARY } else { TEXT_FAINT };
            let place = UiBuilder::new().id_salt(("bookmark", marker.event.at_ms, i)).max_rect(row);
            let mut tools = ui.new_child(place.layout(Layout::right_to_left(Align::Center)));
            tools.spacing_mut().item_spacing.x = 0.0;
            let mut button = |icon, tip| ghost_icon_button(&mut tools, icon, 24.0, color, BG_HOVER, tip).clicked();
            if button(VectorIcon::Trash, "Delete this bookmark") {
                picked = Some(Pick::Delete(marker.event.at_ms));
            }
            if button(VectorIcon::Pencil, "Rename this bookmark") {
                picked = Some(Pick::rename(marker.event));
            }
            right -= 52.0;
        }
        let color = if current == Some(i) { ACCENT_AMBER } else { TEXT_SECONDARY };
        let left = badge.x + 18.0;
        let text = fit_text(ui, &format!("{time}   {name}"), FontId::proportional(13.0), color, right - left);
        paint_text_left(ui, text, left, row.center().y);
    }
    if let Some(pick) = picked {
        pick.apply(clip, state, action);
    }
}

/// The last of these moments that has been reached.
fn current_moment(markers: &[Marker], playhead: f64) -> Option<usize> {
    markers.iter().rposition(|m| m.at <= playhead + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_moment_is_the_last_one_reached() {
        let event = SessionEvent { at_ms: 0, kind: "kill".into(), source: String::new(), label: String::new() };
        let markers = [12.0, 42.0, 65.0].map(|at| Marker { at, moment: at, event: &event });
        assert_eq!(current_moment(&markers, 3.0), None);
        assert_eq!(current_moment(&markers, 12.0), Some(0));
        assert_eq!(current_moment(&markers, 50.0), Some(1));
        assert_eq!(current_moment(&markers, 80.0), Some(2));
    }

    #[test]
    fn badges_that_would_overlap_become_one() {
        assert_eq!(grouped(&[], 20.0), []);
        assert_eq!(grouped(&[10.0, 30.0, 60.0], 20.0), [(10.0, 0, 1), (30.0, 1, 2), (60.0, 2, 3)]);
        assert_eq!(grouped(&[10.0, 20.0, 60.0], 20.0), [(15.0, 0, 2), (60.0, 2, 3)]);
        // Zoomed in twice as far, they're apart.
        assert_eq!(grouped(&[20.0, 40.0, 120.0], 20.0).len(), 3);
        // However many there are, no two of the badges overlap, and none is lost.
        let xs: Vec<f32> = (0..200).map(|i| (i * i % 97) as f32 * 0.4 + i as f32 * 4.0).collect();
        let mut xs = xs;
        xs.sort_by(f32::total_cmp);
        let groups = grouped(&xs, 20.0);
        assert!(groups.windows(2).all(|g| g[1].0 - g[0].0 >= 20.0 && g[0].2 == g[1].1));
        assert_eq!((groups[0].1, groups.last().unwrap().2), (0, 200));
    }
}
