//! The strip above the video: favorite, title and tags. Every change is saved straight away.

use crate::icons::{ghost_icon_button, paint_icon, VectorIcon};
use crate::theme::{
    semibold, ACCENT_AMBER, BG_CONTROL, BG_HOVER, BORDER_ACTIVE, BORDER_SUBTLE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::viewer::ViewerState;
use crate::widgets::{fit_text, paint_text_left};
use egui::{
    vec2, Align, FontId, Key, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit,
    Ui, WidgetInfo, WidgetType,
};
use metal_core::models::ClipMetadata;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipEdit {
    Favorite(bool),
    AddTag(String),
    RemoveTag(String),
    Title(String),
}

const ROW_H: f32 = 30.0;
const MAX_TAG_CHARS: usize = 32;

/// Adds `text` as a tag: without a leading `#`, on one line, and never twice in another case.
pub fn add_tag(tags: &mut Vec<String>, text: &str) {
    let words: Vec<&str> = text.trim().trim_start_matches('#').split_whitespace().collect();
    let tag: String = words.join(" ").chars().take(MAX_TAG_CHARS).collect();
    let known = tags.iter().any(|t| t.to_lowercase() == tag.to_lowercase());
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
    edit
}
