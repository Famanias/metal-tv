//! Beside the video: title, tags, notes and favorite. Every change is saved straight away,
//! notes once the box is left.

use crate::icons::{ghost_icon_button, paint_icon, VectorIcon};
use crate::theme::{
    format_bytes, format_when, ACCENT_AMBER, BG_HOVER, TEXT_FAINT, TEXT_MUTED, TEXT_ON_PICTURE,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::viewer::ViewerState;
use crate::widgets::{fit_text, flush_left, paint_focus, paint_text_left, poster_job, poster_size, POSTER_LINE};
use egui::{
    vec2, Align, FontId, Galley, Key, Layout, Margin, Rect, RichText, Sense, TextEdit, Ui, UiBuilder,
    WidgetInfo, WidgetType,
};
use metal_core::library::FsLibraryStore;
use metal_core::models::ClipMetadata;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipEdit {
    Favorite(bool),
    AddTag(String),
    RemoveTag(String),
    Title(String),
    Note(String),
}

pub const MAX_TAG_CHARS: usize = 32;
/// Every clip's details are read whenever the library opens, so a note can't be a whole book.
const MAX_NOTE_CHARS: usize = 10_000;
const MAX_NOTE_LINES: f32 = 4.0;
const MOST_TAGS_SHOWN: usize = 6;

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

/// The title of the open clip, as large as its place allows. Returns the new one once the user has
/// finished with Enter or by leaving the field.
fn title_field(ui: &mut Ui, clip: &ClipMetadata, draft: &mut String, room: f32) -> Option<String> {
    let id = egui::Id::new(CLIP_TITLE);
    let focused = ui.memory(|m| m.has_focus(id));
    let unnamed = FsLibraryStore::is_auto_title(&clip.title);
    if !focused {
        // A clip without a name of its own goes by its game until someone writes one.
        draft.clone_from(if unnamed { &clip.game } else { &clip.title });
    }
    let width = ui.available_width();
    // Two lines and everything below them fit without scrolling.
    let largest = ((room - 150.0) / (2.0 * POSTER_LINE)).max(25.0);
    let sizes = [62.0, 52.0, 43.0, 36.0, 30.0, 25.0];
    let from = sizes.iter().position(|size| *size <= largest).unwrap_or(0);
    let size = poster_size(ui, draft, &sizes[from..], width, 3);
    let rows = if focused { usize::MAX } else { 4 };
    let mut lay = |ui: &Ui, text: &str, width: f32| {
        let job = poster_job(text, size, TEXT_PRIMARY, width, rows);
        raised(&ui.fonts(|f| f.layout_job(job)))
    };
    // One line high at first, or it would be four.
    let field = TextEdit::multiline(draft)
        .id(id)
        .frame(false)
        .margin(Margin::ZERO)
        .desired_rows(1)
        .desired_width(width)
        .return_key(None)
        .layouter(&mut lay)
        .show(ui)
        .response;
    if field.hovered() && !focused {
        let line = field.rect.with_min_y(field.rect.bottom() + 5.0).with_max_y(field.rect.bottom() + 6.0);
        ui.painter().rect_filled(line, 0.0, TEXT_MUTED);
    }
    if field.gained_focus() && unnamed {
        draft.clone_from(&clip.title);
    }
    if focused && ui.input(|i| i.key_pressed(Key::Enter)) {
        field.surrender_focus();
    }
    // A pasted title can have line breaks.
    if draft.contains(['\n', '\r']) {
        *draft = draft.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let title = draft.trim();
    let done = field.lost_focus() && !ui.input(|i| i.key_pressed(Key::Escape));
    (done && !title.is_empty() && title != clip.title).then(|| title.to_owned())
}

/// Moves the letters up into their lines, which are lower than the font asks for. A text field cuts
/// off what's below the last one. The places for the cursor stay.
fn raised(galley: &Galley) -> Arc<Galley> {
    let mut galley = galley.clone();
    for row in &mut galley.rows {
        let Some(baseline) = row.glyphs.first().map(|g| g.pos.y) else { continue };
        let by = (baseline - row.rect.bottom() + row.rect.height() * 0.07).max(0.0).round();
        for vertex in &mut row.visuals.mesh.vertices {
            vertex.pos.y -= by;
        }
        row.visuals.mesh_bounds = row.visuals.mesh_bounds.translate(vec2(0.0, -by));
    }
    Arc::new(galley)
}

fn tag_chip(ui: &mut Ui, tag: &str) -> bool {
    let text = fit_text(ui, &format!("#{tag}"), FontId::proportional(13.0), TEXT_ON_PICTURE, 180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(text.size().x + 16.0, 22.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Remove tag {tag}")));
    let lit = resp.hovered() || resp.has_focus();
    paint_text_left(ui, text, rect.left(), rect.center().y);
    let cross = Rect::from_center_size(rect.right_center() - vec2(7.0, 0.0), vec2(9.0, 9.0));
    let color = if lit { TEXT_PRIMARY } else { TEXT_FAINT };
    paint_icon(ui.painter(), cross, VectorIcon::Close, color);
    paint_focus(ui, &resp, rect.expand2(vec2(3.0, 0.0)));
    resp.on_hover_text("Remove tag").clicked()
}

pub const CLIP_TITLE: &str = "clip_title";
pub const ADD_TAG: &str = "add_tag";

pub enum DetailsAction {
    Edit(ClipEdit),
    Delete,
}

/// Everything about the clip that isn't its picture or sound, in the lower left of `area`.
pub fn show_details(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    area: Rect,
) -> Option<DetailsAction> {
    let id = egui::Id::new("clip_details");
    // It stands on the bottom, so where it begins depends on how high it was.
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(area.height()).min(area.height());
    let place = area.with_min_y(area.bottom() - known);
    let layout = Layout::top_down(Align::Min);
    let mut inner = ui.new_child(UiBuilder::new().id_salt(id).max_rect(place).layout(layout));
    inner.set_clip_rect(area.expand(4.0).intersect(ui.clip_rect()));
    // A long note and many tags can be too much for a small window.
    let shown = egui::ScrollArea::vertical()
        .id_salt("clip_details")
        .auto_shrink([false, true])
        .show(&mut inner, |ui| details(ui, clip, state, area.height()));
    let (action, height) = (shown.inner, shown.content_size.y);
    if (height.min(area.height()) - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, height));
        ui.ctx().request_discard("the clip's details changed their height");
    }
    action
}

fn details(
    ui: &mut Ui,
    clip: &ClipMetadata,
    state: &mut ViewerState,
    height: f32,
) -> Option<DetailsAction> {
    let mut action = None;
    ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
    ui.spacing_mut().interact_size.y = 18.0;
    if let Some(title) = title_field(ui, clip, &mut state.title_draft, height) {
        action = Some(DetailsAction::Edit(ClipEdit::Title(title)));
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let game = if FsLibraryStore::is_auto_title(&clip.title) { "" } else { &clip.game };
        for text in [
            game.to_owned(),
            format_when(clip.created_at, chrono::Local::now()),
            format!("{}p, {} fps", clip.height, clip.fps),
            format_bytes(clip.size_bytes),
        ] {
            if !text.is_empty() {
                ui.add(egui::Label::new(RichText::new(text).color(TEXT_SECONDARY)).extend());
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 2.0);
        // Many tags mustn't push the title out of the window.
        for tag in clip.tags.iter().take(MOST_TAGS_SHOWN) {
            if tag_chip(ui, tag) {
                action = Some(DetailsAction::Edit(ClipEdit::RemoveTag(tag.clone())));
            }
        }
        if clip.tags.len() > MOST_TAGS_SHOWN {
            let more = format!("{} more", clip.tags.len() - MOST_TAGS_SHOWN);
            ui.label(RichText::new(more).color(TEXT_MUTED)).on_hover_text(clip.tags.join("\n"));
        }
        let field = TextEdit::singleline(&mut state.tag_draft)
            .id(egui::Id::new(ADD_TAG))
            .frame(false)
            .margin(Margin::symmetric(0, 3))
            .desired_width(90.0)
            .char_limit(MAX_TAG_CHARS + 1)
            .hint_text(RichText::new("Add tag").color(TEXT_MUTED));
        let field = ui.add(field);
        underline(ui, &field);
        let done = field.lost_focus() && !ui.input(|i| i.key_pressed(Key::Escape));
        if done && !state.tag_draft.trim().is_empty() {
            let tag = std::mem::take(&mut state.tag_draft);
            action = Some(DetailsAction::Edit(ClipEdit::AddTag(tag)));
        }
    });
    note_box(ui, clip, state, height);

    if let Some(message) = &state.status_message {
        ui.label(RichText::new(message).color(ACCENT_AMBER));
    }
    flush_left(ui, 6.0, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let (icon, tip) = favorite_look(clip.favorite);
        let color = if clip.favorite { ACCENT_AMBER } else { TEXT_SECONDARY };
        if ghost_icon_button(ui, icon, 30.0, color, BG_HOVER, tip).clicked() {
            action = Some(DetailsAction::Edit(ClipEdit::Favorite(!clip.favorite)));
        }
        if ghost_icon_button(ui, VectorIcon::Trash, 30.0, TEXT_SECONDARY, BG_HOVER, "Delete clip").clicked() {
            action = Some(DetailsAction::Delete);
        }
    });
    action
}

/// Shows that plain text can be edited, and when it is.
fn underline(ui: &Ui, field: &egui::Response) {
    if field.hovered() || field.has_focus() {
        let color = if field.has_focus() { TEXT_PRIMARY } else { TEXT_MUTED };
        let line = field.rect.with_min_y(field.rect.bottom() - 1.0);
        ui.painter().rect_filled(line, 0.0, color);
    }
}

/// The notes box. Known by its clip, so Ctrl+Z never brings back another clip's note.
pub fn note_id(clip_id: &str) -> egui::Id {
    egui::Id::new(("clip_note", clip_id))
}

/// As high as the note, up to a few lines. `MetalApp::keep_note` saves it.
fn note_box(ui: &mut Ui, clip: &ClipMetadata, state: &mut ViewerState, room: f32) {
    let id = note_id(&clip.id);
    let focused = ui.memory(|m| m.has_focus(id));
    if !focused && state.note_draft == state.note_saved {
        state.note_draft.clone_from(&clip.note);
        state.note_saved.clone_from(&clip.note);
    }
    let line = ui.text_style_height(&egui::TextStyle::Body);
    let lines = if room < 260.0 { 2.0 } else { MAX_NOTE_LINES };
    let shown = egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, true])
        .min_scrolled_height(line)
        .max_height(line * lines)
        .show(ui, |ui| {
            ui.add(
                TextEdit::multiline(&mut state.note_draft)
                    .id(id)
                    .frame(false)
                    .margin(Margin::ZERO)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .char_limit(MAX_NOTE_CHARS)
                    .text_color(TEXT_ON_PICTURE)
                    .hint_text(RichText::new("Add a note").color(TEXT_MUTED)),
            )
        });
    let below = shown.inner_rect.expand2(vec2(0.0, 3.0));
    underline(ui, &shown.inner.with_new_rect(below));
}
