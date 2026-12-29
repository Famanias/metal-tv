//! Progress of exports and uploads: a strip along the bottom of every screen, and the same row
//! inside the Share panel.

use crate::icons::{ghost_icon_button, VectorIcon};
use crate::jobs::{JobState, JobView};
use crate::theme::{
    mono, ACCENT_AMBER, BG_HOVER, BG_SURFACE, BORDER_ACTIVE, STATUS_DANGER, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::drive_card::count_clips;
use crate::widgets::{
    dialog_title, fit_text, modal, paint_text_left, secondary_button, Button, ButtonKind,
};
use metal_core::brand::APP_NAME;
use metal_core::library::SCREENSHOTS_DIR;
use std::path::Path;
use egui::{pos2, vec2, Align, Color32, FontId, Layout, Margin, Rect, RichText, Sense, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobAction {
    Cancel(u64),
    Retry(u64),
    Dismiss(u64),
    CopyLink(u64),
    ClearNotice,
    ShowPicture,
    ClearPicture,
}

const ROW_H: f32 = 32.0;
const MAX_ROWS: usize = 3;

fn row(ui: &mut Ui, text: &str, color: Color32, buttons: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), ROW_H),
        Layout::right_to_left(Align::Center),
        |ui| {
            buttons(ui);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
            let g = fit_text(ui, text, FontId::proportional(13.0), color, rect.width() - 12.0);
            let elided = g.elided;
            paint_text_left(ui, g, rect.left(), rect.center().y);
            if elided {
                resp.on_hover_text(text);
            }
        },
    );
}

fn progress_bar(ui: &mut Ui, fraction: f32) {
    let percent = format!("{:.0}%", fraction * 100.0);
    let (rect, _) = ui.allocate_exact_size(vec2(40.0, ROW_H), Sense::hover());
    let g = fit_text(ui, &percent, mono(11.5), TEXT_SECONDARY, rect.width());
    paint_text_left(ui, g, rect.left(), rect.center().y);
    let (rect, _) = ui.allocate_exact_size(vec2(160.0, ROW_H), Sense::hover());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    ui.painter().rect_filled(track, 0.0, BORDER_ACTIVE);
    let done = Rect::from_min_size(track.min, vec2(track.width() * fraction.clamp(0.0, 1.0), 4.0));
    ui.painter().rect_filled(done, 0.0, ACCENT_AMBER);
}

pub fn show_job(ui: &mut Ui, job: &JobView) -> Option<JobAction> {
    let mut action = None;
    let (text, color) = match &job.state {
        _ if job.cancelling => (format!("Cancelling: {}", job.title), TEXT_SECONDARY),
        JobState::Waiting => (format!("Waiting to start: {}", job.title), TEXT_SECONDARY),
        JobState::Running { doing, .. } => (format!("{doing}: {}", job.title), TEXT_PRIMARY),
        JobState::Done { message, .. } => (format!("{}: {message}", job.title), TEXT_PRIMARY),
        JobState::Failed(why) => (format!("{}: {why}", job.title), STATUS_DANGER),
        JobState::Cancelled => (format!("Cancelled: {}", job.title), TEXT_SECONDARY),
    };
    row(ui, &text, color, |ui| {
        if job.is_active() {
            if !job.cancelling && secondary_button(ui, "Cancel").clicked() {
                action = Some(JobAction::Cancel(job.id));
            }
            if let JobState::Running { fraction, .. } = job.state {
                progress_bar(ui, fraction);
            }
            return;
        }
        let close = ghost_icon_button(ui, VectorIcon::Close, 28.0, TEXT_SECONDARY, BG_HOVER, "Dismiss");
        if close.clicked() {
            action = Some(JobAction::Dismiss(job.id));
        }
        let next = match &job.state {
            JobState::Done { link: Some(_), .. } => Some(("Copy Link", JobAction::CopyLink(job.id))),
            JobState::Failed(_) | JobState::Cancelled => Some(("Try Again", JobAction::Retry(job.id))),
            _ => None,
        };
        if let Some((label, next)) = next {
            if secondary_button(ui, label).clicked() {
                action = Some(next);
            }
        }
    });
    action
}

/// Takes no space at all while there's nothing to show.
/// `picture` is one that was just saved.
pub fn show_jobs_strip(
    ctx: &egui::Context,
    jobs: &[JobView],
    notice: Option<&str>,
    picture: Option<&Path>,
) -> Option<JobAction> {
    if jobs.is_empty() && notice.is_none() && picture.is_none() {
        return None;
    }
    let mut action = None;
    egui::TopBottomPanel::bottom("jobs_strip")
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(BG_SURFACE).inner_margin(Margin::symmetric(20, 6)))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(notice) = notice {
                row(ui, notice, ACCENT_AMBER, |ui| {
                    let icon = VectorIcon::Close;
                    if ghost_icon_button(ui, icon, 28.0, TEXT_SECONDARY, BG_HOVER, "Dismiss").clicked() {
                        action = Some(JobAction::ClearNotice);
                    }
                });
            }
            if let Some(picture) = picture {
                let name = picture.file_name().unwrap_or_default().to_string_lossy();
                row(ui, &format!("Picture saved in {SCREENSHOTS_DIR}: {name}"), TEXT_PRIMARY, |ui| {
                    if ghost_icon_button(ui, VectorIcon::Close, 28.0, TEXT_SECONDARY, BG_HOVER, "Dismiss").clicked() {
                        action = Some(JobAction::ClearPicture);
                    }
                    if secondary_button(ui, "Show in folder").clicked() {
                        action = Some(JobAction::ShowPicture);
                    }
                });
            }
            for job in jobs.iter().take(MAX_ROWS) {
                action = show_job(ui, job).or(action);
            }
            if jobs.len() > MAX_ROWS {
                let more = format!("{} more in the queue", jobs.len() - MAX_ROWS);
                ui.label(RichText::new(more).size(12.0).color(TEXT_SECONDARY));
            }
        });
    action
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitModalAction {
    None,
    Stay,
    ToTray,
    QuitAnyway,
}

/// Asks before closing the app, saying what it would stop. `to_upload` is how many clips still
/// have to go to Google Drive.
pub fn show_quit_modal(
    ctx: &egui::Context,
    job_running: bool,
    recording: bool,
    to_upload: u32,
    unsaved_settings: bool,
) -> QuitModalAction {
    let ask = format!("Shut down {APP_NAME}?");
    let (title, text, quit) = if job_running {
        let text = "An export or upload hasn't finished. Quitting now cancels it.";
        ("Still working", text, "Quit Anyway")
    } else if recording {
        let text = "Your recording is stopped and saved first. The hotkeys won't work until you open it again.";
        (ask.as_str(), text, "Shut Down")
    } else {
        let text = "Recording and hotkeys stop until you open it again.";
        (ask.as_str(), text, "Shut Down")
    };
    let (action, dismissed) = modal(ctx, "quit_modal", 380.0, |ui| {
        let mut action = QuitModalAction::None;
        let top = ui.max_rect();
        let corner = Rect::from_min_size(pos2(top.right() - 24.0, top.top() - 4.0), vec2(28.0, 28.0));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner));
        if ghost_icon_button(&mut corner, VectorIcon::Close, 28.0, TEXT_SECONDARY, BG_HOVER, "Close").clicked() {
            action = QuitModalAction::Stay;
        }
        dialog_title(ui, title);
        ui.label(RichText::new(text).color(TEXT_SECONDARY));
        ui.label(RichText::new("Minimize keeps it running in the tray.").color(TEXT_SECONDARY));
        if to_upload > 0 {
            let left = format!(
                "Still to upload to Google Drive: {}. That goes on next time.",
                count_clips(to_upload)
            );
            ui.label(RichText::new(left).color(TEXT_SECONDARY));
        }
        if unsaved_settings {
            ui.label(RichText::new("Your changes in Settings aren't saved and will be lost.").color(ACCENT_AMBER));
        }
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(Button::new(ButtonKind::Danger, quit)).clicked() {
                action = QuitModalAction::QuitAnyway;
            }
            if secondary_button(ui, "Minimize").clicked() {
                action = QuitModalAction::ToTray;
            }
        });
        action
    });
    if dismissed && action == QuitModalAction::None {
        return QuitModalAction::Stay;
    }
    action
}
