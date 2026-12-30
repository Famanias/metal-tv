use crate::widgets::{dialog_title, modal, secondary_button, Button, ButtonKind, CONTROL_H};
use egui::text::{CCursor, CCursorRange};
use egui::{vec2, Align, Key, Layout, Margin, TextEdit};
use metal_core::moments::MAX_NAME_CHARS;

/// A clip being renamed from the library, or one of its bookmarks.
#[derive(Debug, Clone)]
pub struct Renaming {
    pub clip_id: String,
    pub title: String,
    /// A bookmark can do without a name.
    is_bookmark: bool,
    opened: bool,
}

impl Renaming {
    pub fn new(clip_id: String, title: String) -> Self {
        Self { clip_id, title, is_bookmark: false, opened: false }
    }

    pub fn bookmark(clip_id: String, name: String) -> Self {
        Self { is_bookmark: true, ..Self::new(clip_id, name) }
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
        let (heading, longest, example) = match renaming.is_bookmark {
            true => ("Rename bookmark", MAX_NAME_CHARS, "Bookmark"),
            false => ("Rename clip", usize::MAX, ""),
        };
        dialog_title(ui, heading);
        ui.add_space(6.0);
        let mut field = TextEdit::singleline(&mut renaming.title)
            .char_limit(longest)
            .hint_text(example)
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
        let named = renaming.is_bookmark || !renaming.title.trim().is_empty();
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
