//! Settings for the webcam, and the small picture where it's placed.

use super::settings::{card, SettingsAction, SettingsUiState};
use crate::icons::{icon_button, paint_icon, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_CONTROL, STATUS_DANGER, STATUS_LIVE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::widgets::{
    combo, combo_width, form_row, hint, paint_image_cover, section_label, status_pill, toggle_row,
    CONTROL_H,
};
use egui::{
    pos2, vec2, Color32, CornerRadius, CursorIcon, EventFilter, Id, Key, Modifiers, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextureHandle, Ui, Vec2, WidgetInfo, WidgetType,
};
use metal_core::config::AppConfig;
use metal_core::models::{CaptureState, CaptureStatus, CaptureTargets, WebcamStatus};
use metal_core::webcam::{WebcamSpot, MAX_WIDTH, MIN_WIDTH};

pub const FIRST_WEBCAM_LABEL: &str = "First Camera Found";
/// The box that shows where the webcam goes.
pub const WEBCAM_BOX: &str = "webcam_box";

pub fn selected_webcam_label(config: &AppConfig, targets: &CaptureTargets) -> String {
    let Some(id) = config.webcam_device_id.as_deref() else {
        return FIRST_WEBCAM_LABEL.to_string();
    };
    if let Some(cam) = targets.webcams.iter().find(|c| c.id == id) {
        return cam.name.clone();
    }
    let name = config.webcam_device_name.as_deref().unwrap_or("Saved Camera");
    format!("{name} (Disconnected)")
}

/// What the webcam is doing right now. Why it isn't working is shown separately.
pub fn webcam_state_label(
    config: &AppConfig,
    status: &CaptureStatus,
    daemon_online: bool,
) -> (Color32, &'static str) {
    let capturing = matches!(status.state, CaptureState::Buffering | CaptureState::Recording);
    match &status.webcam {
        _ if !daemon_online => (TEXT_MUTED, "Recorder is offline"),
        WebcamStatus::Off if capturing => (ACCENT_AMBER, "Off until you save settings"),
        WebcamStatus::Off => (TEXT_MUTED, "Off: no replay or recording is running"),
        _ if !config.webcam_enabled => (ACCENT_AMBER, "In use until you save settings"),
        WebcamStatus::Paused => (ACCENT_AMBER, "Turned off with the hotkey"),
        WebcamStatus::Starting => (ACCENT_AMBER, "Starting the camera"),
        WebcamStatus::On => (STATUS_LIVE, "On, and part of your clips"),
        WebcamStatus::Problem(_) => (STATUS_DANGER, "Not working"),
    }
}

pub fn show_webcam_card(
    ui: &mut Ui,
    // A picture of the newest clip, to place the webcam on.
    scene: Option<&TextureHandle>,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    status: &CaptureStatus,
    daemon_online: bool,
    action: &mut SettingsAction,
) {
    card(ui, "WEBCAM", |ui| {
        let found = !state.targets.webcams.is_empty();
        ui.add_enabled_ui(found || config.webcam_enabled, |ui| {
            toggle_row(ui, "Record Webcam", &mut config.webcam_enabled);
        });
        if !daemon_online {
            hint(ui, "Cameras can't be listed while the recorder is offline.");
        } else if !found {
            hint(ui, "No camera found. Connect one, then refresh the list.");
        }

        form_row(ui, "Camera", |ui| {
            let selected = selected_webcam_label(config, &state.targets);
            let width = combo_width(ui, &selected, (ui.available_width() - CONTROL_H - 8.0).max(120.0));
            combo("webcam_combo", width, &selected).show_ui(ui, |ui| {
                webcam_menu(ui, config, &state.targets);
            });
            let tip = if state.refreshing_targets { "Refreshing..." } else { "Refresh cameras" };
            if icon_button(ui, VectorIcon::Refresh, CONTROL_H, state.refreshing_targets, tip)
                .clicked()
            {
                state.refreshing_targets = true;
                *action = SettingsAction::RefreshTargets;
            }
        });

        // It stays in use until turning it off is saved, so that keeps showing.
        if config.webcam_enabled || (daemon_online && status.webcam != WebcamStatus::Off) {
            form_row(ui, "Status", |ui| {
                let (color, text) = webcam_state_label(config, status, daemon_online);
                status_pill(ui, color, text, ui.available_width(), false);
            });
            if let (true, WebcamStatus::Problem(why)) = (daemon_online, &status.webcam) {
                let why = why.trim_end_matches('.');
                let text = format!("{why}. Clips are saved without it, and Metal TV keeps trying.");
                ui.label(RichText::new(text).size(12.0).color(STATUS_DANGER));
            }
        }
        if config.webcam_enabled {
            form_row(ui, "Position", |_| ());
            hint(ui, "Drag the box or use the arrow keys. Drag a corner to resize it.");
            ui.add_space(4.0);
            spot_picture(ui, &mut config.webcam_spot, scene);
            ui.add_space(4.0);
            toggle_row(ui, "Show in Screenshots", &mut config.webcam_in_screenshots);
        }
        hint(
            ui,
            "The camera and its light stay on the whole time the replay or a recording runs, not \
             only when you save a clip. When neither runs, the camera is off.",
        );
    });
}

fn webcam_menu(ui: &mut Ui, config: &mut AppConfig, targets: &CaptureTargets) {
    if ui.selectable_label(config.webcam_device_id.is_none(), FIRST_WEBCAM_LABEL).clicked() {
        config.webcam_device_id = None;
        config.webcam_device_name = None;
    }
    ui.separator();
    section_label(ui, "CAMERAS");
    if targets.webcams.is_empty() {
        hint(ui, "No cameras found.");
    }
    for cam in &targets.webcams {
        let selected = config.webcam_device_id.as_deref() == Some(cam.id.as_str());
        if ui.selectable_label(selected, &cam.name).clicked() {
            config.webcam_device_id = Some(cam.id.clone());
            config.webcam_device_name = Some(cam.name.clone());
        }
    }
}

/// Stand-ins for the recorded picture and the camera. Both are 16:9.
const FRAME: (u32, u32) = (1920, 1080);
const CAM: (u32, u32) = (1280, 720);
const FRAME_SIZE: Vec2 = vec2(FRAME.0 as f32, FRAME.1 as f32);
const SHAPE: f32 = CAM.1 as f32 / CAM.0 as f32;

/// Where the webcam is on `FRAME`.
fn placed(spot: WebcamSpot) -> Rect {
    let (x, y, w, h) = spot.place(FRAME, CAM);
    Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32))
}

/// The place in settings for a webcam at `min`. Without room to move in, `old` stays.
fn spot_at(min: Pos2, width: f32, old: WebcamSpot) -> WebcamSpot {
    let room = FRAME_SIZE - vec2(width, width * SHAPE);
    let part = |at: f32, room: f32, old: f32| {
        if room < 1.0 { old } else { (at / room).clamp(0.0, 1.0) }
    };
    WebcamSpot {
        x: part(min.x, room.x, old.x),
        y: part(min.y, room.y, old.y),
        width: width / FRAME_SIZE.x,
    }
}

/// Whether something `gap` from an edge goes to it. One that started just beside the edge first
/// has to move a bit, or it would jump as soon as it's taken hold of.
fn snaps(gap: f32, gap_before: f32, moved: f32, reach: f32) -> bool {
    gap.abs() < reach && (gap_before.abs() < 1.0 || moved.abs() >= reach)
}

fn moved(start: WebcamSpot, by: Vec2, reach: f32) -> WebcamSpot {
    let webcam = placed(start);
    let along = |at: f32, room: f32, by: f32| {
        let to = (at + by).clamp(0.0, room);
        let edge = [0.0, room].into_iter().find(|e| snaps(to - e, at - e, by, reach));
        edge.unwrap_or(to)
    };
    let room = FRAME_SIZE - webcam.size();
    let min = pos2(along(webcam.min.x, room.x, by.x), along(webcam.min.y, room.y, by.y));
    WebcamSpot { width: start.width, ..spot_at(min, webcam.width(), start) }
}

/// Drags `corner` (-1 is left or top, 1 is right or bottom). The opposite corner stays in place.
fn resized(start: WebcamSpot, corner: Vec2, by: Vec2, reach: f32) -> WebcamSpot {
    let webcam = placed(start);
    let fixed = webcam.center() - corner * webcam.size() * 0.5;
    let room = |side: f32, fixed: f32, full: f32| if side > 0.0 { full - fixed } else { fixed };
    let room = room(corner.x, fixed.x, FRAME_SIZE.x)
        .min(room(corner.y, fixed.y, FRAME_SIZE.y) / SHAPE);
    let (min, max) = (MIN_WIDTH * FRAME_SIZE.x, MAX_WIDTH * FRAME_SIZE.x);
    let grown = (by.x * corner.x + by.y * corner.y / SHAPE) * 0.5;
    let mut width = (webcam.width() + grown).clamp(min, max).min(room);
    if room <= max && snaps(room - width, room - webcam.width(), grown, reach) {
        width = room;
    }
    let size = vec2(width, width * SHAPE);
    spot_at(fixed + corner * size * 0.5 - size * 0.5, width, start)
}

/// What's being dragged. Everything is worked out from where it started, so nothing adds up.
#[derive(Clone, Copy, Default)]
struct Hold {
    start: WebcamSpot,
    from: Pos2,
    /// `None` moves the whole box.
    corner: Option<Vec2>,
}

/// A small picture of the screen with the webcam's box in it.
fn spot_picture(ui: &mut Ui, spot: &mut WebcamSpot, scene: Option<&TextureHandle>) {
    const KNOB: f32 = 7.0;
    const SNAP: f32 = 7.0;
    let width = ui.available_width().min(480.0);
    let (picture, _) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::hover());
    let scale = picture.width() / FRAME_SIZE.x;
    let on_screen = |spot: WebcamSpot| {
        let r = placed(spot);
        Rect::from_min_size(picture.min + r.min.to_vec2() * scale, r.size() * scale)
    };

    let shown = on_screen(*spot);
    let id = Id::new(WEBCAM_BOX);
    // Not for clicks too: then egui would wait for a few pixels before calling it a drag.
    let mut resp = ui.interact(shown.expand(KNOB * 0.5), id, Sense::drag());
    let corner_at = |p: Pos2| {
        let reach = (shown.height() * 0.5).min(10.0);
        [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(1.0, 1.0)]
            .into_iter()
            .find(|c| (shown.center() + *c * shown.size() * 0.5).distance(p) < reach)
    };
    if resp.drag_started() {
        resp.request_focus();
        if let Some(from) = ui.input(|i| i.pointer.press_origin()) {
            let hold = Hold { start: *spot, from, corner: corner_at(from) };
            ui.data_mut(|d| d.insert_temp(id, hold));
        }
    }
    let hold = ui.data(|d| d.get_temp::<Hold>(id));
    if let (Some(hold), Some(p)) = (hold, resp.interact_pointer_pos()) {
        let by = (p - hold.from) / scale;
        let new = match hold.corner {
            _ if by == Vec2::ZERO => hold.start,
            Some(corner) => resized(hold.start, corner, by, SNAP / scale),
            None => moved(hold.start, by, SNAP / scale),
        };
        if new != *spot {
            *spot = new;
            resp.mark_changed();
        }
    }
    if resp.hovered() || resp.dragged() {
        let corner = match hold {
            Some(hold) => hold.corner,
            None => resp.hover_pos().and_then(corner_at),
        };
        ui.ctx().set_cursor_icon(match corner {
            Some(c) if c.x == c.y => CursorIcon::ResizeNwSe,
            Some(_) => CursorIcon::ResizeNeSw,
            None => CursorIcon::Move,
        });
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove_temp::<Hold>(id));
    }

    if resp.has_focus() {
        // Without this the arrow keys go to the next control.
        let arrows =
            EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
        let by = ui.input_mut(|i| {
            let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as f32;
            vec2(
                count(Key::ArrowRight) - count(Key::ArrowLeft),
                count(Key::ArrowDown) - count(Key::ArrowUp),
            )
        });
        if by != Vec2::ZERO {
            *spot = moved(*spot, by * FRAME_SIZE.x * 0.01, 0.0);
            resp.mark_changed();
        }
    }

    let now = placed(*spot);
    resp.widget_info(|| {
        let percent = |at: f32, full: f32| (at / full * 100.0).round();
        let label = format!(
            "Webcam position: {}% from the left, {}% from the top, {}% wide. Arrow keys move it.",
            percent(now.min.x, FRAME_SIZE.x),
            percent(now.min.y, FRAME_SIZE.y),
            percent(now.width(), FRAME_SIZE.x),
        );
        WidgetInfo::labeled(WidgetType::Slider, true, label)
    });

    let webcam = on_screen(*spot);
    let lit = resp.hovered() || resp.dragged();
    let outline = if resp.has_focus() { TEXT_PRIMARY } else { ACCENT_AMBER };
    let p = ui.painter();
    p.rect_filled(picture, 0.0, BG_CONTROL);
    if let Some(scene) = scene {
        paint_image_cover(ui, scene, picture, CornerRadius::ZERO);
        p.rect_filled(picture, 0.0, Color32::from_black_alpha(120));
    }
    p.rect(webcam, 0.0, BG_CANVAS, Stroke::new(1.5_f32, outline), StrokeKind::Inside);
    let side = (webcam.height() * 0.5).min(24.0);
    let icon = Rect::from_center_size(webcam.center(), vec2(side, side));
    paint_icon(p, icon, VectorIcon::Webcam, if lit { TEXT_PRIMARY } else { TEXT_SECONDARY });
    for c in [webcam.left_top(), webcam.right_top(), webcam.left_bottom(), webcam.right_bottom()] {
        let knob = Rect::from_center_size(c, vec2(KNOB, KNOB));
        p.rect(knob, 1.0, outline, Stroke::new(1.0_f32, BG_CANVAS), StrokeKind::Middle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(x: f32, y: f32, width: f32) -> WebcamSpot {
        WebcamSpot { x, y, width }
    }

    #[test]
    fn moving_follows_the_pointer_and_snaps_only_on_arrival() {
        let start = spot(0.5, 0.5, 0.25);
        let before = placed(start);
        let after = placed(moved(start, vec2(-200.0, 100.0), 40.0));
        assert_eq!(after, before.translate(vec2(-200.0, 100.0)));
        // Near the corner it goes all the way, and past it no further.
        for by in [690.0, 5000.0] {
            let there = moved(start, vec2(by, by), 40.0);
            assert_eq!((there.x, there.y), (1.0, 1.0));
        }
        // Taken hold of just beside an edge, it doesn't jump there.
        let beside = spot(20.0 / 1440.0, 0.5, 0.25);
        assert_eq!(placed(moved(beside, vec2(2.0, 0.0), 40.0)).min.x, 22.0);
    }

    #[test]
    fn resizing_keeps_the_opposite_corner_and_the_limits() {
        for corner in [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(1.0, 1.0)] {
            let start = spot(0.4, 0.6, 0.3);
            let fixed = |s| {
                let r = placed(s);
                r.center() - corner * r.size() * 0.5
            };
            for by in [-5000.0, -100.0, 1.0, 100.0, 5000.0] {
                let new = resized(start, corner, corner * vec2(by, by * SHAPE), 40.0);
                assert!(fixed(new).distance(fixed(start)) < 2.0, "{corner:?} {by} {new:?}");
                assert!((MIN_WIDTH..=MAX_WIDTH).contains(&new.width));
            }
        }
        // A pixel of dragging is a pixel of difference, not a jump.
        let new = resized(spot(1.0, 1.0, 0.25), vec2(-1.0, -1.0), vec2(-2.0, -1.125), 40.0);
        assert_eq!((new.x, new.y), (1.0, 1.0));
        assert!((new.width * 1920.0 - 482.0).abs() < 0.01);
    }

    #[test]
    fn without_room_to_move_the_place_stays() {
        let old = spot(0.3, 0.7, 0.6);
        assert_eq!(spot_at(Pos2::ZERO, 1920.0, old), spot(0.3, 0.7, 1.0));
    }
}
