use crate::theme::{BG_SURFACE, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::updates::{UpdateStatus, Updates};
use crate::widgets::{primary_button, secondary_button};
use egui::{Align, Layout, Margin, RichText, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateBarAction {
    None,
    Install,
    Later,
}

/// "Restart and Update", and what's in the way if it can't be used now.
pub fn install_button(ui: &mut Ui, updates: &Updates, blocker: Option<&str>) -> bool {
    let installing = updates.is_installing();
    let clicked = ui
        .add_enabled_ui(blocker.is_none() && !installing, |ui| {
            let label = if installing { "Stopping Recorder..." } else { "Restart and Update" };
            primary_button(ui, label).clicked()
        })
        .inner;
    if let Some(why) = blocker.or(updates.problem.as_deref()) {
        ui.label(RichText::new(why).color(TEXT_SECONDARY));
    }
    clicked
}

/// A strip along the bottom of the window once an update has been downloaded.
pub fn show_update_bar(
    ctx: &egui::Context,
    updates: &Updates,
    blocker: Option<&str>,
) -> UpdateBarAction {
    let mut action = UpdateBarAction::None;
    if !matches!(updates.status, UpdateStatus::Ready(_)) || updates.dismissed {
        return action;
    }
    egui::TopBottomPanel::bottom("update_bar")
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(BG_SURFACE).inner_margin(Margin::symmetric(20, 8)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(updates.status.text()).color(TEXT_PRIMARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !updates.is_installing() && secondary_button(ui, "Later").clicked() {
                        action = UpdateBarAction::Later;
                    }
                    if install_button(ui, updates, blocker) {
                        action = UpdateBarAction::Install;
                    }
                });
            });
        });
    action
}
