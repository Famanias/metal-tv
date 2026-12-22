use crate::theme::{semibold, TEXT_MUTED, TEXT_PRIMARY};
use crate::views::details::{collections, same_tag, MAX_TAG_CHARS};
use crate::widgets::{hint, modal, secondary_button, section_label, Button, ButtonKind, CONTROL_H};
use egui::{vec2, Align, Key, Layout, Margin, RichText, TextEdit, TextWrapMode};
use metal_core::models::ClipMetadata;

/// A clip being added to a collection from the library.
pub struct AddingToCollection {
    pub clip_id: String,
    name: String,
    opened: bool,
}

impl AddingToCollection {
    pub fn new(clip_id: String) -> Self {
        Self { clip_id, name: String::new(), opened: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionAction {
    None,
    Cancel,
    Add(String),
}

pub fn show_collection_modal(
    ctx: &egui::Context,
    clip: &ClipMetadata,
    clips: &[ClipMetadata],
    adding: &mut AddingToCollection,
) -> CollectionAction {
    let (action, dismissed) = modal(ctx, "collection_modal", 380.0, |ui| {
        let mut action = CollectionAction::None;
        ui.label(RichText::new("Add to collection").font(semibold(18.0)).color(TEXT_PRIMARY));
        ui.add_space(6.0);
        let field = ui.add(
            TextEdit::singleline(&mut adding.name)
                .margin(Margin::symmetric(10, 4))
                .min_size(vec2(0.0, CONTROL_H))
                .vertical_align(Align::Center)
                .desired_width(f32::INFINITY)
                .char_limit(MAX_TAG_CHARS)
                .hint_text(RichText::new("New collection").color(TEXT_MUTED)),
        );
        if !std::mem::replace(&mut adding.opened, true) {
            field.request_focus();
        }
        let named = !adding.name.trim_matches(|c: char| c == '#' || c.is_whitespace()).is_empty();
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        let (inside, others): (Vec<String>, Vec<String>) = collections(clips)
            .into_iter()
            .partition(|name| clip.tags.iter().any(|t| same_tag(t, name)));
        if !others.is_empty() {
            ui.add_space(6.0);
            section_label(ui, "YOUR COLLECTIONS");
            egui::ScrollArea::vertical().max_height(200.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for name in others {
                        if ui.selectable_label(false, &name).clicked() {
                            action = CollectionAction::Add(name);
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
                action = CollectionAction::Add(adding.name.clone());
            } else if secondary_button(ui, "Cancel").clicked() {
                action = CollectionAction::Cancel;
            }
        });
        action
    });
    if dismissed && action == CollectionAction::None {
        return CollectionAction::Cancel;
    }
    action
}
