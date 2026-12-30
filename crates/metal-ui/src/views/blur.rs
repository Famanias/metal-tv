//! Drawing the boxes that hide parts of the picture, and keeping sets of them for reuse.

use crate::icons::{ghost_icon_button, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_HOVER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::viewer::ViewerState;
use crate::widgets::{combo, combo_width, keys_are_free, primary_button, secondary_button, segmented};
use egui::{
    pos2, vec2, Color32, CursorIcon, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui,
};
use crate::window_resize::EDGE_CLEARANCE;
use metal_core::edit::{BlurBox, BlurPreset, BlurStyle};

#[derive(Debug, Clone, Default)]
pub struct BlurUi {
    /// Boxes are being drawn.
    pub open: bool,
    pub selected: Option<usize>,
    /// Style for the next box.
    pub style: BlurStyle,
    drag: Option<BoxDrag>,
    /// Name being typed for a new preset.
    naming: Option<String>,
    this_game_only: bool,
    pub preset: Option<String>,
}

impl BlurUi {
    pub fn stop_dragging(&mut self) {
        self.drag = None;
    }
}

#[derive(Debug, Clone, Copy)]
struct BoxDrag {
    /// `None` while drawing a new box.
    index: Option<usize>,
    grab: Grab,
    /// Corner that stays put, or the pointer's offset inside the box when moving.
    anchor: Pos2,
    now: BlurBox,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Grab {
    Corner,
    Middle,
}

/// Smaller than this was a click, not a box.
const MIN_SIDE: f32 = 0.01;

fn to_rect(b: &BlurBox) -> Rect {
    Rect::from_min_size(pos2(b.x, b.y), vec2(b.w, b.h))
}

fn from_rect(r: Rect, style: BlurStyle) -> BlurBox {
    BlurBox::new(r.min.x, r.min.y, r.width(), r.height(), style)
}

/// Handles the pointer over the picture and outlines the boxes. `picture` is where the video
/// itself is on screen, without any bars around it.
pub fn show_blur_overlay(ui: &mut Ui, picture: Rect, state: &mut ViewerState) {
    const HANDLE: f32 = 8.0;
    let to_screen = |b: &BlurBox| {
        let at = |p: Pos2| picture.min + p.to_vec2() * picture.size();
        Rect::from_min_max(at(to_rect(b).min), at(to_rect(b).max))
    };
    let to_picture = |p: Pos2| {
        let v = (p - picture.min) / picture.size();
        pos2(v.x.clamp(0.0, 1.0), v.y.clamp(0.0, 1.0))
    };
    // Not where the window is resized: the picture touches its right edge.
    let reach = picture.intersect(ui.ctx().screen_rect().shrink2(vec2(EDGE_CLEARANCE, 0.0)));
    let resp = ui.interact(reach, ui.id().with("blur_boxes"), Sense::click_and_drag());

    // What the pointer would take hold of: a corner of the selected box, or a whole box.
    let boxes = state.edit.blur.clone();
    let grab_at = |p: Pos2| -> Option<(usize, Grab, Pos2)> {
        if let Some(i) = state.blur.selected.filter(|i| *i < boxes.len()) {
            let r = to_screen(&boxes[i]);
            let corners = [
                (r.left_top(), r.right_bottom()),
                (r.right_top(), r.left_bottom()),
                (r.left_bottom(), r.right_top()),
                (r.right_bottom(), r.left_top()),
            ];
            let near = corners.iter().find(|(c, _)| c.distance(p) < HANDLE * 1.5);
            if let Some((_, opposite)) = near {
                return Some((i, Grab::Corner, to_picture(*opposite)));
            }
        }
        let i = boxes.iter().rposition(|b| to_screen(b).contains(p))?;
        Some((i, Grab::Middle, (to_picture(p) - to_rect(&boxes[i]).min).to_pos2()))
    };
    let hovered = resp.hover_pos().and_then(grab_at);
    if resp.hovered() || resp.dragged() {
        let grab = state.blur.drag.map(|d| (d.index.is_some(), d.grab));
        ui.ctx().set_cursor_icon(match grab.or(hovered.map(|(_, g, _)| (true, g))) {
            Some((true, Grab::Middle)) => CursorIcon::Move,
            Some((true, Grab::Corner)) => CursorIcon::ResizeNwSe,
            _ => CursorIcon::Crosshair,
        });
    }

    let press = ui.input(|i| i.pointer.press_origin());
    if resp.drag_started() {
        if let Some(p) = press {
            let style = state.blur.style;
            let drag = match grab_at(p) {
                Some((i, grab, anchor)) => BoxDrag { index: Some(i), grab, anchor, now: boxes[i] },
                None => BoxDrag {
                    index: None,
                    grab: Grab::Corner,
                    anchor: to_picture(p),
                    now: from_rect(Rect::from_min_size(to_picture(p), vec2(0.0, 0.0)), style),
                },
            };
            state.blur.selected = drag.index;
            state.blur.drag = Some(drag);
        }
    }
    if let (Some(drag), Some(p)) = (state.blur.drag.as_mut(), resp.interact_pointer_pos()) {
        let p = to_picture(p);
        let rect = match drag.grab {
            Grab::Corner => Rect::from_two_pos(drag.anchor, p),
            Grab::Middle => {
                let size = vec2(drag.now.w, drag.now.h);
                let min = p - drag.anchor.to_vec2();
                let min = pos2(min.x.clamp(0.0, 1.0 - size.x), min.y.clamp(0.0, 1.0 - size.y));
                Rect::from_min_size(min, size)
            }
        };
        let BlurBox { style, during, phone, .. } = drag.now;
        drag.now = BlurBox { during, phone, ..from_rect(rect, style) };
    }
    if resp.drag_stopped() {
        // Only the finished box is applied, so the picture isn't decoded again at every move.
        if let Some(drag) = state.blur.drag.take() {
            if drag.now.w >= MIN_SIDE && drag.now.h >= MIN_SIDE {
                let i = drag.index.unwrap_or(boxes.len());
                state.change(|edit| match drag.index {
                    Some(i) => edit.blur[i] = drag.now,
                    None => edit.blur.push(drag.now),
                });
                state.blur.selected = Some(i);
            }
        }
    }
    if resp.clicked() {
        state.blur.selected = hovered.map(|(i, ..)| i);
    }
    if keys_are_free(ui.ctx()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete)) {
        remove_selected(state);
    }

    let painter = ui.painter().with_clip_rect(picture);
    let drawing = state.blur.drag;
    let moving = drawing.and_then(|d| d.index);
    let fixed = state.edit.blur.iter().enumerate().filter(|(i, _)| moving != Some(*i));
    let live = drawing.iter().map(|d| (d.index.unwrap_or(usize::MAX), &d.now));
    for (i, b) in fixed.chain(live) {
        let r = to_screen(b);
        let picked = drawing.is_some_and(|d| d.index.unwrap_or(usize::MAX) == i)
            || (drawing.is_none() && state.blur.selected == Some(i));
        if picked && drawing.is_some() {
            painter.rect_filled(r, 0.0, Color32::from_black_alpha(150));
        }
        let color = if picked { ACCENT_AMBER } else { TEXT_PRIMARY };
        // A dark line around the bright one keeps the box visible on any picture.
        painter.rect_stroke(r, 0.0, Stroke::new(3.0_f32, BG_CANVAS), StrokeKind::Middle);
        painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, color), StrokeKind::Middle);
        if picked {
            for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                let knob = Rect::from_center_size(c, vec2(HANDLE, HANDLE));
                painter.rect(knob, 1.0, color, Stroke::new(1.0_f32, BG_CANVAS), StrokeKind::Middle);
            }
        }
    }
}

fn remove_selected(state: &mut ViewerState) {
    if let Some(i) = state.blur.selected.take().filter(|i| *i < state.edit.blur.len()) {
        state.change(|edit| {
            edit.blur.remove(i);
        });
    }
}

/// Style, presets and Done. Returns whether `presets` changed and should be saved.
pub fn blur_card(
    ui: &mut Ui,
    game: &str,
    state: &mut ViewerState,
    presets: &mut Vec<BlurPreset>,
) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = 6.0;

    ui.horizontal(|ui| {
        let picked = state.blur.selected.and_then(|i| state.edit.blur.get(i)).map(|b| b.style);
        let style = picked.unwrap_or(state.blur.style);
        let options = [(BlurStyle::Heavy, "Heavy blur"), (BlurStyle::Solid, "Solid box")];
        if let Some(new) = segmented(ui, &options, Some(style)) {
            state.blur.style = new;
            if let Some(i) = state.blur.selected {
                state.change(|edit| edit.blur[i].style = new);
            }
        }
        if state.edit.blur.is_empty() {
            let text = "Drag on the picture to draw a box. Use Solid for text.";
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(TEXT_MUTED)).truncate());
        } else if state.blur.selected.is_some() {
            if secondary_button(ui, "Remove box").clicked() {
                remove_selected(state);
            }
        } else if secondary_button(ui, "Remove all").clicked() {
            state.change(|edit| edit.blur.clear());
        }
    });

    ui.horizontal(|ui| {
        if let Some(mut name) = state.blur.naming.take() {
            let field_w = (ui.available_width() - 210.0).clamp(90.0, 150.0);
            let field = egui::TextEdit::singleline(&mut name)
                .desired_width(field_w)
                .margin(egui::Margin::symmetric(8, 7))
                .char_limit(40)
                .hint_text(RichText::new("Preset name").color(TEXT_MUTED));
            let field = ui.add(field);
            if name.is_empty() && !field.has_focus() && !field.lost_focus() {
                field.request_focus();
            }
            ui.checkbox(&mut state.blur.this_game_only, format!("Only for {game}"));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let save = ui.add_enabled_ui(!name.trim().is_empty(), |ui| primary_button(ui, "Save").clicked());
            let cancel = secondary_button(ui, "Cancel").clicked()
                || ui.input(|i| i.key_pressed(Key::Escape));
            if (save.inner || entered) && !name.trim().is_empty() {
                let preset = BlurPreset {
                    name: name.trim().to_owned(),
                    game: state.blur.this_game_only.then(|| game.to_owned()),
                    boxes: state.edit.blur.iter().map(|b| b.anywhere()).collect(),
                };
                presets.retain(|p| p.name != preset.name || p.game != preset.game);
                state.blur.preset = Some(preset.name.clone());
                presets.push(preset);
                changed = true;
            } else if !cancel {
                state.blur.naming = Some(name);
            }
            return;
        }

        let offered: Vec<BlurPreset> = presets
            .iter()
            .filter(|p| p.game.as_deref().is_none_or(|g| g.eq_ignore_ascii_case(game)))
            .cloned()
            .collect();
        let shown = match &state.blur.preset {
            Some(name) if offered.iter().any(|p| p.name == *name) => name.clone(),
            _ if offered.is_empty() => "No presets yet".to_owned(),
            _ => "Use a preset".to_owned(),
        };
        let combo_w = combo_width(ui, &shown, 170.0);
        ui.add_enabled_ui(!offered.is_empty(), |ui| {
            combo("blur_preset", combo_w, &shown).show_ui(ui, |ui| {
                for preset in &offered {
                    let current = state.blur.preset.as_ref() == Some(&preset.name);
                    if ui.selectable_label(current, &preset.name).clicked() {
                        state.blur.preset = Some(preset.name.clone());
                        state.blur.selected = None;
                        state.change(|edit| edit.blur.clone_from(&preset.boxes));
                    }
                }
            });
        });
        if let Some(preset) = offered.iter().find(|p| Some(&p.name) == state.blur.preset.as_ref()) {
            let tip = "Delete this preset";
            if ghost_icon_button(ui, VectorIcon::Trash, 28.0, TEXT_SECONDARY, BG_HOVER, tip).clicked() {
                presets.retain(|p| p != preset);
                state.blur.preset = None;
                changed = true;
            }
        }
        ui.add_enabled_ui(!state.edit.blur.is_empty(), |ui| {
            if secondary_button(ui, "Save as preset").clicked() {
                state.blur.naming = Some(String::new());
                state.blur.this_game_only = true;
            }
        });
        if primary_button(ui, "Done").clicked() {
            state.blur.open = false;
        }
    });
    changed
}
