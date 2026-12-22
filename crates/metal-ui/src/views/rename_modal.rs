use crate::theme::{semibold, TEXT_PRIMARY};
use crate::widgets::{modal, secondary_button, Button, ButtonKind, CONTROL_H};
use egui::text::{CCursor, CCursorRange};
use egui::{vec2, Align, Key, Layout, Margin, RichText, TextEdit};

/// A clip being renamed from the library.
pub struct Renaming {
    pub clip_id: String,
    pub title: String,
    opened: bool,
}

impl Renaming {
    pub fn new(clip_id: String, title: String) -> Self {
        Self { clip_id, title, opened: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameModalAction {
    None,
    Cancel,
    Confirm,
}

pub fn show_rename_modal(ctx: &egui::Context, renaming: &mut Renaming) -> RenameModalAction {
    let (action, dismissed) = modal(ctx, "rename_modal", 380.0, |ui| {
        ui.label(RichText::new("Rename clip").font(semibold(18.0)).color(TEXT_PRIMARY));
        ui.add_space(6.0);
        let mut field = TextEdit::singleline(&mut renaming.title)
            .margin(Margin::symmetric(10, 4))
            .min_size(vec2(0.0, CONTROL_H))
            .vertical_align(Align::Center)
            .desired_width(f32::INFINITY)
            .show(ui);
        if !renaming.opened {
            renaming.opened = true;
            field.response.request_focus();
            let all = CCursorRange::two(CCursor::new(0), CCursor::new(renaming.title.chars().count()));
            field.state.cursor.set_char_range(Some(all));
            field.state.store(ctx, field.response.id);
        }
        let named = !renaming.title.trim().is_empty();
        let entered = field.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let rename = ui.add_enabled(named, Button::new(ButtonKind::Primary, "Rename"));
            if rename.clicked() || (named && entered) {
                RenameModalAction::Confirm
            } else if secondary_button(ui, "Cancel").clicked() {
                RenameModalAction::Cancel
            } else {
                RenameModalAction::None
            }
        })
        .inner
    });
    if dismissed && action == RenameModalAction::None {
        return RenameModalAction::Cancel;
    }
    action
}
