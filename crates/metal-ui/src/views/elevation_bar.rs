use crate::theme::{ACCENT_AMBER, ACCENT_TINT, BG_SURFACE, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets::{fit_text, paint_text_left, primary_button, secondary_button, CONTROL_H};
use egui::{vec2, Align, FontId, Layout, Margin, RichText, Sense, Stroke, Ui};
use metal_core::models::CaptureStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevationBarAction {
    None,
    RestartAsAdmin,
    Dismiss,
}

/// "Restart as Administrator" button with inline blocker/error feedback.
pub fn restart_as_admin_button(
    ui: &mut Ui,
    restarting: bool,
    blocker: Option<&str>,
    error: Option<&str>,
    primary: bool,
) -> bool {
    let clicked = ui
        .add_enabled_ui(blocker.is_none() && !restarting, |ui| {
            let label = if restarting {
                "Restarting..."
            } else {
                "Restart as Administrator"
            };
            if primary {
                primary_button(ui, label).clicked()
            } else {
                secondary_button(ui, label).clicked()
            }
        })
        .inner;
    if let Some(why) = blocker.or(error) {
        ui.label(RichText::new(why).size(12.0).color(TEXT_SECONDARY));
    }
    clicked
}

/// Formats the warning text shown when an Administrator game blocks global hotkeys under UIPI.
pub fn elevated_hotkey_message(target: &str, clip_hotkey: &str) -> String {
    let key = clip_hotkey.trim();
    if key.is_empty() {
        format!("{target} runs as Administrator — Windows blocks global hotkeys while it has focus.")
    } else {
        format!(
            "{target} runs as Administrator — Windows blocks global hotkeys ({key}) while it has focus."
        )
    }
}

/// Top strip alerting the user when an Administrator game blocks hotkeys under Windows UIPI.
#[allow(clippy::too_many_arguments)]
pub fn show_elevation_bar(
    ctx: &egui::Context,
    status: &CaptureStatus,
    daemon_online: bool,
    clip_hotkey: &str,
    dismissed_for: Option<&str>,
    restarting: bool,
    blocker: Option<&str>,
    error: Option<&str>,
) -> ElevationBarAction {
    let mut action = ElevationBarAction::None;
    if !daemon_online || status.daemon_elevated {
        return action;
    }
    let Some(target) = status.elevated_target.as_deref() else {
        return action;
    };
    if dismissed_for == Some(target) && !restarting && error.is_none() {
        return action;
    }

    let message = elevated_hotkey_message(target, clip_hotkey);
    egui::TopBottomPanel::top("elevation_bar")
        .frame(
            egui::Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, ACCENT_TINT))
                .inner_margin(Margin::symmetric(16, 8)),
        )
        .show(ctx, |ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), CONTROL_H),
                Layout::right_to_left(Align::Center),
                |ui| {
                    if !restarting && secondary_button(ui, "Dismiss").clicked() {
                        action = ElevationBarAction::Dismiss;
                    }
                    if restart_as_admin_button(ui, restarting, blocker, error, true) {
                        action = ElevationBarAction::RestartAsAdmin;
                    }
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_H), Sense::hover());
                    ui.painter().circle_filled(
                        egui::Pos2::new(rect.left() + 6.0, rect.center().y),
                        4.0,
                        ACCENT_AMBER,
                    );
                    let text_x = rect.left() + 18.0;
                    let g = fit_text(
                        ui,
                        &message,
                        FontId::proportional(12.5),
                        TEXT_PRIMARY,
                        (rect.right() - text_x - 8.0).max(0.0),
                    );
                    let elided = g.elided;
                    paint_text_left(ui, g, text_x, rect.center().y);
                    if elided {
                        resp.on_hover_text(&message);
                    }
                },
            );
        });
    action
}
