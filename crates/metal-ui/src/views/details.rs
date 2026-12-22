//! The strip above the video: favorite, title, tags and notes. Every change is saved straight away,
//! notes once the box is left.

use crate::icons::{ghost_icon_button, paint_icon, VectorIcon};
use crate::theme::{
    semibold, ACCENT_AMBER, BG_CONTROL, BG_HOVER, BORDER_ACTIVE, BORDER_SUBTLE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::viewer::{video_room, ViewerState};
use crate::widgets::{fit_text, paint_text_left};
use egui::{
    vec2, Align, FontId, Key, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit,
    Ui, WidgetInfo, WidgetType,
};
use metal_core::models::ClipMetadata;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipEdit {
    Favorite(bool),
    AddTag(String),
    RemoveTag(String),
    Title(String),
    Note(String),
}

const ROW_H: f32 = 30.0;
pub const MAX_TAG_CHARS: usize = 32;
/// Every clip's details are read whenever the library opens, so a note can't be a whole book.
const MAX_NOTE_CHARS: usize = 10_000;
const MAX_NOTE_LINES: f32 = 4.0;
/// A long note never makes the video lower than this. It scrolls instead.
const VIDEO_H_BESIDE_NOTE: f32 = 180.0;

/// Tags and collections are the same thing, and capitals never matter in them.
pub fn same_tag(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `text` as a tag: without a leading `#`, on one line, and not too long.
fn tidy_tag(text: &str) -> String {
    let words: Vec<&str> = text.trim().trim_start_matches('#').split_whitespace().collect();
    words.join(" ").chars().take(MAX_TAG_CHARS).collect()
}

/// Every tag in the library once, by name. The oldest clip decides how it's spelled.
pub fn collections(clips: &[ClipMetadata]) -> Vec<String> {
    let mut found = BTreeMap::new();
    // The library lists the newest clip first.
    for tag in clips.iter().rev().flat_map(|c| &c.tags) {
        found.entry(tag.to_lowercase()).or_insert_with(|| tag.clone());
    }
    found.into_values().collect()
}

/// `text` the way the library already spells it, if it does.
pub fn known_spelling(clips: &[ClipMetadata], text: &str) -> String {
    let tag = tidy_tag(text);
    collections(clips).into_iter().find(|c| same_tag(c, &tag)).unwrap_or(tag)
}

/// Adds `text` as a tag, never twice in another case.
pub fn add_tag(tags: &mut Vec<String>, text: &str) {
    let tag = tidy_tag(text);
    let known = tags.iter().any(|t| same_tag(t, &tag));
    if !tag.is_empty() && !known {
        tags.push(tag);
    }
}

pub fn favorite_look(favorite: bool) -> (VectorIcon, &'static str) {
    if favorite {
        (VectorIcon::StarFilled, "Remove from favorites")
    } else {
        (VectorIcon::Star, "Add to favorites")
    }
}

/// A one-line text field. Returns true when the user finishes with Enter or by leaving it.
fn finished_editing(
    ui: &mut Ui,
    text: &mut String,
    size: egui::Vec2,
    boxed: bool,
    edit: impl FnOnce(TextEdit) -> TextEdit,
) -> bool {
    let field = edit(TextEdit::singleline(text))
        .margin(Margin::symmetric(8, 4))
        .vertical_align(Align::Center);
    let resp = ui
        .scope(|ui| {
            // Unboxed text still gets an outline on hover, which shows that it can be edited.
            if boxed {
                ui.visuals_mut().extreme_bg_color = BG_CONTROL;
            } else {
                ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
            }
            ui.add_sized(size, field)
        })
        .inner;
    resp.lost_focus() && !ui.input(|i| i.key_pressed(Key::Escape))
}

fn tag_chip(ui: &mut Ui, tag: &str) -> bool {
    let text = fit_text(ui, tag, FontId::proportional(12.0), TEXT_PRIMARY, 180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(text.size().x + 32.0, 24.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Remove tag {tag}")));
    let lit = resp.hovered() || resp.has_focus();
    ui.painter().rect(
        rect,
        12.0,
        if lit { BG_HOVER } else { BG_CONTROL },
        Stroke::new(1.0_f32, if lit { BORDER_ACTIVE } else { BORDER_SUBTLE }),
        StrokeKind::Inside,
    );
    paint_text_left(ui, text, rect.left() + 10.0, rect.center().y);
    let cross = Rect::from_center_size(rect.right_center() - vec2(13.0, 0.0), vec2(9.0, 9.0));
    let color = if lit { TEXT_PRIMARY } else { TEXT_MUTED };
    paint_icon(ui.painter(), cross, VectorIcon::Close, color);
    resp.on_hover_text("Remove tag").clicked()
}

pub fn show_details(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState) -> Option<ClipEdit> {
    let mut edit = None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), ROW_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (icon, tip) = favorite_look(clip.favorite);
            let color = if clip.favorite { ACCENT_AMBER } else { TEXT_SECONDARY };
            if ghost_icon_button(ui, icon, 28.0, color, BG_HOVER, tip).clicked() {
                edit = Some(ClipEdit::Favorite(!clip.favorite));
            }

            let title_w = (ui.available_width() * 0.45).min(420.0);
            let id = ui.make_persistent_id("clip_title");
            if !ui.memory(|m| m.has_focus(id)) {
                state.title_draft.clone_from(&clip.title);
            }
            let done = finished_editing(ui, &mut state.title_draft, vec2(title_w, ROW_H), false, |field| {
                field
                    .id(id)
                    .font(semibold(14.0))
                    .hint_text(RichText::new("Title").color(TEXT_MUTED))
            });
            let title = state.title_draft.trim();
            if done && !title.is_empty() && title != clip.title {
                edit = Some(ClipEdit::Title(title.to_owned()));
            }

            egui::ScrollArea::horizontal().id_salt("clip_tags").show(ui, |ui| {
                for tag in &clip.tags {
                    if tag_chip(ui, tag) {
                        edit = Some(ClipEdit::RemoveTag(tag.clone()));
                    }
                }
                let done = finished_editing(ui, &mut state.tag_draft, vec2(100.0, 26.0), true, |field| {
                    field
                        .id_salt("add_tag")
                        .char_limit(MAX_TAG_CHARS + 1)
                        .hint_text(RichText::new("Add tag").color(TEXT_MUTED))
                });
                if done && !state.tag_draft.trim().is_empty() {
                    edit = Some(ClipEdit::AddTag(std::mem::take(&mut state.tag_draft)));
                }
            });
        },
    );
    note_box(ui, clip, state);
    edit
}

/// The notes box. Known by its clip, so Ctrl+Z never brings back another clip's note.
pub fn note_id(clip_id: &str) -> egui::Id {
    egui::Id::new(("clip_note", clip_id))
}

/// As high as the note, as long as the video keeps enough room. `MetalApp::keep_note` saves it.
fn note_box(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState) {
    let id = note_id(&clip.id);
    let focused = ui.memory(|m| m.has_focus(id));
    if !focused && state.note_draft == state.note_saved {
        state.note_draft.clone_from(&clip.note);
        state.note_saved.clone_from(&clip.note);
    }
    let margin = Margin::symmetric(8, 6);
    let line = ui.text_style_height(&egui::TextStyle::Body);
    let spare = video_room(state, ui.available_height()) - VIDEO_H_BESIDE_NOTE;
    let lines = ((spare - margin.sum().y - ui.spacing().item_spacing.y) / line).floor();
    egui::Frame::new()
        .fill(BG_CONTROL)
        .stroke(Stroke::new(1.0_f32, if focused { ACCENT_AMBER } else { BORDER_SUBTLE }))
        .corner_radius(6.0)
        .inner_margin(margin)
        .show(ui, |ui| {
            // Lines scrolled out of the box would peek into its margin.
            ui.visuals_mut().clip_rect_margin = 0.0;
            egui::ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink([false, true])
                .min_scrolled_height(line)
                .max_height(line * lines.clamp(1.0, MAX_NOTE_LINES))
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut state.note_draft)
                            .id(id)
                            .frame(false)
                            .margin(Margin::ZERO)
                            .desired_rows(1)
                            .desired_width(f32::INFINITY)
                            .char_limit(MAX_NOTE_CHARS)
                            .hint_text(RichText::new("Add a note").color(TEXT_MUTED)),
                    );
                });
        });
}
