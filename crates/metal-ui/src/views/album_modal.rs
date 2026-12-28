use crate::theme::TEXT_MUTED;
use crate::views::details::{albums, same_tag, MAX_TAG_CHARS};
use crate::widgets::{dialog_title, hint, modal, secondary_button, section_label, Button, ButtonKind, CONTROL_H};
use egui::{vec2, Align, Key, Layout, Margin, RichText, TextEdit, TextWrapMode};
use metal_core::models::ClipMetadata;

/// Clips being added to an album from the library.
pub struct AddingToAlbum {
    pub clip_ids: Vec<String>,
    name: String,
    opened: bool,
}

impl AddingToAlbum {
    pub fn new(clip_ids: Vec<String>) -> Self {
        Self { clip_ids, name: String::new(), opened: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumAction {
    None,
    Cancel,
    Add(String),
}

pub fn show_album_modal(
    ctx: &egui::Context,
    picked: &[ClipMetadata],
    clips: &[ClipMetadata],
    adding: &mut AddingToAlbum,
) -> AlbumAction {
    let (action, dismissed) = modal(ctx, "album_modal", 380.0, |ui| {
        let mut action = AlbumAction::None;
        let title = match picked.len() {
            1 => "Add to album".to_owned(),
            n => format!("Add {n} clips to album"),
        };
        dialog_title(ui, &title);
        ui.add_space(6.0);
        let field = ui.add(
            TextEdit::singleline(&mut adding.name)
                .margin(Margin::symmetric(10, 4))
                .min_size(vec2(0.0, CONTROL_H))
                .vertical_align(Align::Center)
                .desired_width(f32::INFINITY)
                .char_limit(MAX_TAG_CHARS)
                .hint_text(RichText::new("New album").color(TEXT_MUTED)),
        );
        if !std::mem::replace(&mut adding.opened, true) {
            field.request_focus();
        }
        let named = !adding.name.trim_matches(|c: char| c == '#' || c.is_whitespace()).is_empty();
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        let (inside, others): (Vec<String>, Vec<String>) = albums(clips)
            .into_iter()
            .partition(|name| picked.iter().all(|c| c.tags.iter().any(|t| same_tag(t, name))));
        if !others.is_empty() {
            ui.add_space(6.0);
            section_label(ui, "YOUR ALBUMS");
            egui::ScrollArea::vertical().max_height(200.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for name in others {
                        if ui.selectable_label(false, &name).clicked() {
                            action = AlbumAction::Add(name);
                        }
                    }
                });
            });
        }
        if !inside.is_empty() {
            hint(ui, &format!("Already in {}", inside.join(", ")));
        }

        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let add = ui.add_enabled(named, Button::new(ButtonKind::Primary, "Add"));
            if add.clicked() || (named && entered) {
                action = AlbumAction::Add(adding.name.clone());
            } else if secondary_button(ui, "Cancel").clicked() {
                action = AlbumAction::Cancel;
            }
        });
        action
    });
    if dismissed && action == AlbumAction::None {
        return AlbumAction::Cancel;
    }
    action
}
