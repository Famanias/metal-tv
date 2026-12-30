//! One page with every key.

use crate::icons::{ghost_icon_button, VectorIcon};
use crate::theme::{mono, BG_HOVER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets::{dialog_title, fit_text, hint, modal, paint_text_left, poster_label};
use egui::{vec2, Align, FontId, Layout, Pos2, Sense, Ui};
use metal_core::config::AppConfig;
use metal_core::hotkeys::HotkeyAction;

type Group = (&'static str, &'static [(&'static str, &'static str)]);

pub const SHORTCUTS: [Group; 3] = [
    (
        "Library",
        &[
            ("Ctrl + click", "Select one more clip"),
            ("Shift + click", "Select all clips up to this one"),
            ("Ctrl + A", "Select all"),
            ("Esc", "Clear the selection"),
            ("Ctrl + C", "Copy the selected clips"),
            ("Delete", "Delete the selected clips"),
            ("Ctrl + Z", "Undo deleting"),
            ("Ctrl + F", "Search"),
        ],
    ),
    (
        "Watching a clip",
        &[
            ("Space", "Play or pause"),
            ("← →", "5 seconds back or forward"),
            (", .", "One frame back or forward"),
            ("Page Up / Down", "Previous or next clip"),
            ("F", "Full screen, like a double-click"),
            ("Esc", "Leave full screen"),
            ("P", "Save this moment as a picture"),
            ("B", "Add a bookmark"),
        ],
    ),
    (
        "Editing",
        &[
            ("I", "Start the clip here"),
            ("O", "End the clip here"),
            ("S", "Split here, after clicking Split"),
            ("Delete", "Delete the selected part or box"),
            ("Ctrl + Z", "Undo"),
            ("Ctrl + wheel", "Zoom the timeline"),
        ],
    ),
];

const ROW_H: f32 = 24.0;
const KEY_W: f32 = 122.0;

fn group(ui: &mut Ui, title: &str, rows: impl Iterator<Item = (String, &'static str)>) {
    poster_label(ui, title, 19.0);
    ui.add_space(6.0);
    for (key, what) in rows {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let (color, shown) = if key.is_empty() { (TEXT_MUTED, "Off") } else { (TEXT_PRIMARY, key.as_str()) };
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{shown}: {what}")));
        let y = row.center().y;
        let key = fit_text(ui, shown, mono(12.5), color, KEY_W - 8.0);
        paint_text_left(ui, key, row.left(), y);
        let what = fit_text(ui, what, FontId::proportional(13.0), TEXT_SECONDARY, row.width() - KEY_W);
        paint_text_left(ui, what, row.left() + KEY_W, y);
    }
    ui.add_space(18.0);
}

/// Returns whether to close it.
pub fn show_shortcuts(ctx: &egui::Context, config: &AppConfig) -> bool {
    let (close, dismissed) = modal(ctx, "shortcuts_modal", 720.0, |ui| {
        // The title, the space around it and the dialog's own edges.
        let room = ctx.screen_rect().height() - 190.0;
        // Without this the list gets no more than egui's usual height for a dialog.
        ui.set_max_height(room + 90.0);
        let top = ui.max_rect();
        let corner = egui::Rect::from_min_size(Pos2::new(top.right() - 24.0, top.top() - 4.0), vec2(28.0, 28.0));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner));
        let close = ghost_icon_button(&mut corner, VectorIcon::Close, 28.0, TEXT_SECONDARY, BG_HOVER, "Close");
        dialog_title(ui, "Shortcuts");
        hint(ui, "Press ? or F1 anywhere to open this page.");
        ui.add_space(14.0);
        egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let gap = 28.0;
            let width = (ui.available_width() - gap - 12.0) * 0.5;
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let [library, watching, editing] = SHORTCUTS;
                let column = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        add(ui);
                    });
                };
                let listed = |ui: &mut Ui, (title, rows): Group| {
                    group(ui, title, rows.iter().map(|(key, what)| ((*key).to_owned(), *what)));
                };
                column(ui, &mut |ui| {
                    listed(ui, watching);
                    listed(ui, editing);
                });
                column(ui, &mut |ui| {
                    listed(ui, library);
                    let keys = HotkeyAction::ALL.map(|a| (a.key(config).trim().to_owned(), a.label()));
                    group(ui, "While you play", keys.into_iter());
                });
            });
        });
        close.clicked()
    });
    close || dismissed
}
