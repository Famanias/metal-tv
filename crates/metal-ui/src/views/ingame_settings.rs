//! Settings for what works while playing: hotkeys, the microphone and the status HUD.

use super::settings::{card, text_field, SettingsAction, SettingsUiState};
use crate::mic_test::{MicTestPhase, MicTestSnapshot};
use crate::theme::{
    ACCENT_AMBER, BG_CONTROL, BG_SURFACE, STATUS_DANGER, STATUS_LIVE, TEXT_MUTED, TEXT_PRIMARY,
};
use crate::views::elevation_bar::restart_as_admin_button;
use crate::views::titlebar::status_line;
use crate::widgets::{
    fit_text, form_row, hint, paint_text_left, secondary_button, segmented, slider, status_pill, toggle_row,
    CONTROL_H,
};
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{vec2, CornerRadius, Event, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui};
use metal_core::config::{AppConfig, ToastCorner};
use metal_core::hotkeys::{key_problem, parse_hotkey, HotkeyAction};
use metal_core::models::{CaptureState, CaptureStatus};
use metal_core::voice_match::{Lesson, Teacher};

/// Range of the noise gate and of the meter under it, so the two line up.
const GATE_DB: std::ops::RangeInclusive<i32> = -80..=-20;
const GATE_W: f32 = 300.0;

/// The hotkey that was just pressed. Letters and digits only count with keys that fields don't use
/// themselves, so typing one, Ctrl+A and Ctrl+Z still work.
fn pressed_hotkey(ui: &Ui) -> Option<String> {
    ui.input(|i| {
        i.events.iter().rev().find_map(|event| {
            let Event::Key { key, pressed: true, modifiers: m, .. } = event else { return None };
            let name = key.name();
            let function = name.len() > 1 && name.starts_with('F');
            if !function && !m.alt && !(m.ctrl && m.shift) {
                return None;
            }
            let held = [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")];
            let held: String = held.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
            Some(held + name).filter(|spec| parse_hotkey(spec).is_some())
        })
    })
}

#[allow(clippy::too_many_arguments)]
pub fn show_hotkeys_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    status: &CaptureStatus,
    daemon_online: bool,
    restarting_as_admin: bool,
    elevation_error: Option<&str>,
    blocker: Option<&str>,
) -> bool {
    let mut restart_clicked = false;
    card(ui, "", |ui| {
        form_row(ui, "Status", |ui| {
            let (color, text) = status_line(status, daemon_online, &config.clip_hotkey);
            let max_w = ui.available_width();
            status_pill(ui, color, &text, max_w, false);
        });
        if daemon_online && !status.daemon_elevated {
            if let Some(app) = status.elevated_target.as_deref() {
                ui.add_space(4.0);
                Frame::new()
                    .fill(BG_SURFACE)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(format!(
                                "{app} is running as Administrator. Windows blocks standard apps \
                                 from seeing global hotkeys while it has focus."
                            ))
                            .size(12.5)
                            .color(TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if restart_as_admin_button(
                                ui,
                                restarting_as_admin,
                                blocker,
                                elevation_error,
                                true,
                            ) {
                                restart_clicked = true;
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        }
        for action in HotkeyAction::ALL {
            form_row(ui, action.label(), |ui| {
                let field = text_field(ui, action.key_mut(config), 120.0);
                if let Some(pressed) = pressed_hotkey(ui).filter(|_| field.has_focus()) {
                    // The cursor goes after it, so Backspace still works.
                    let end = CCursorRange::one(CCursor::new(pressed.len()));
                    if let Some(mut text) = TextEditState::load(ui.ctx(), field.id) {
                        text.cursor.set_char_range(Some(end));
                        text.store(ui.ctx(), field.id);
                    }
                    *action.key_mut(config) = pressed;
                }
                if action.key(config).is_empty() && !field.has_focus() {
                    let g = fit_text(ui, "Off", FontId::proportional(12.0), TEXT_MUTED, 100.0);
                    paint_text_left(ui, g, field.rect.left(), field.rect.center().y);
                }
                let failed = status.hotkey_errors.iter().find(|(a, _)| *a == action);
                if let (true, Some((_, error))) = (daemon_online, failed) {
                    let size = vec2(ui.available_width(), CONTROL_H);
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
                    let font = FontId::proportional(12.0);
                    let g = fit_text(ui, error, font, STATUS_DANGER, rect.width());
                    paint_text_left(ui, g, rect.left(), rect.center().y);
                    resp.on_hover_text(error);
                }
            });
        }
        if daemon_online && status.daemon_elevated {
            form_row(ui, "Permissions", |ui| {
                let max_w = ui.available_width();
                status_pill(
                    ui,
                    STATUS_LIVE,
                    "Administrator • Works in Admin games",
                    max_w,
                    false,
                );
            });
        } else if daemon_online && status.elevated_target.is_none() {
            form_row(ui, "Admin Games", |ui| {
                if restart_as_admin_button(
                    ui,
                    restarting_as_admin,
                    blocker,
                    elevation_error,
                    false,
                ) {
                    restart_clicked = true;
                }
            });
            hint(
                ui,
                "Needed only for games that run as Administrator (such as Marvel Rivals).",
            );
        }
        match key_problem(config) {
            Some(problem) => {
                ui.label(RichText::new(problem).size(12.0).color(STATUS_DANGER));
            }
            None => hint(
                ui,
                "Click a field and press the key, such as F6 or Ctrl+Shift+F6. Leave it empty to turn it off.",
            ),
        }
    });
    restart_clicked
}

/// Microphone level, with a mark where the noise gate opens.
fn level_bar(ui: &mut Ui, db: Option<i32>, threshold: i32) {
    let (rect, _) = ui.allocate_exact_size(vec2(GATE_W, 6.0), Sense::hover());
    let (min, max) = (*GATE_DB.start() as f32, *GATE_DB.end() as f32);
    let x_of = |db: i32| {
        egui::remap_clamp(db as f32, min..=max, rect.left()..=rect.right())
    };
    let p = ui.painter();
    p.rect_filled(rect, 0.0, BG_CONTROL);
    if let Some(db) = db {
        let lit = Rect::from_min_max(rect.min, Pos2::new(x_of(db), rect.bottom()));
        let color = if db >= threshold { STATUS_LIVE } else { TEXT_MUTED };
        p.rect_filled(lit, 0.0, color);
    }
    p.vline(
        x_of(threshold),
        rect.expand2(vec2(0.0, 3.0)).y_range(),
        Stroke::new(2.0_f32, ACCENT_AMBER),
    );
}

pub fn show_mic_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &SettingsUiState,
    status: &CaptureStatus,
    daemon_online: bool,
    action: &mut SettingsAction,
) {
    card(ui, "MICROPHONE", |ui| {
        toggle_row(ui, "Noise Gate", &mut config.noise_gate);
        if config.noise_gate {
            form_row(ui, "Threshold", |ui| {
                slider(ui, &mut config.noise_gate_db, GATE_DB, GATE_W);
                ui.label(format!("{} dB", config.noise_gate_db));
            });
            form_row(ui, "Your Level", |ui| {
                let db = status.mic_db.filter(|_| daemon_online);
                level_bar(ui, db, config.noise_gate_db);
                if db.is_none() {
                    hint(ui, "Shown while a replay is running");
                }
            });
            hint(
                ui,
                "Sound quieter than the threshold is recorded as silence, and can't be brought back.",
            );
        }
        toggle_row(ui, "Push-to-Talk", &mut config.push_to_talk);
        if config.push_to_talk {
            form_row(ui, "Hold This Key", |ui| {
                text_field(ui, &mut config.push_to_talk_key, 120.0);
                hint(ui, "One key, such as V, Mouse4 or CapsLock");
            });
            hint(
                ui,
                "Your voice is recorded only while the key is held. Discord and your game still get \
                 the key. Metal TV can't read Discord's setting, so enter the same key here.",
            );
            if daemon_online && !status.daemon_elevated {
                if let Some(app) = status.elevated_target.as_deref() {
                    ui.label(
                        RichText::new(format!(
                            "{app} is running as Administrator — Windows is blocking your \
                             push-to-talk key while it has focus. Restart Metal TV as Administrator \
                             under Hotkeys."
                        ))
                        .size(12.0)
                        .color(ACCENT_AMBER),
                    );
                }
            }
            hint(
                ui,
                "If a game runs as administrator, Windows may hide the key from Metal TV and your \
                 voice would be missing. Record a short test in that game first.",
            );
        }
        let available = config.mic_enabled;
        let mut listening = config.voice_clip && available;
        ui.add_enabled_ui(available, |ui| {
            toggle_row(ui, "Say \"Metal, clip that\" to Save a Clip", &mut listening);
        });
        if !available {
            hint(ui, "Turn on the Microphone track to use this.");
            return;
        }
        config.voice_clip = listening;
        match &status.voice_clip_error {
            Some(error) if listening && daemon_online => {
                ui.label(RichText::new(error).size(12.0).color(STATUS_DANGER));
            }
            _ if listening && daemon_online && status.state == CaptureState::Idle => hint(
                ui,
                "Not listening yet: start a game or pick a capture source so replay is active. \
                 With push-to-talk, hold the key while you say it.",
            ),
            _ => hint(
                ui,
                "Listens while a replay is running, only on this PC. With push-to-talk, hold the \
                 key while you say it.",
            ),
        }
        if listening {
            show_teaching(ui, &state.mic_test, state.voice_taught, action);
        }
    });
}

/// Teaching the voice command how the player says it.
fn show_teaching(
    ui: &mut Ui,
    mic: &MicTestSnapshot,
    taught: bool,
    action: &mut SettingsAction,
) {
    let teaching = mic.phase == MicTestPhase::Teaching;
    form_row(ui, "Your Voice", |ui| {
        let label = match (teaching, taught) {
            (true, _) => "Cancel",
            (false, true) => "Teach Again",
            (false, false) => "Teach It Your Voice",
        };
        if secondary_button(ui, label).clicked() {
            *action =
                if teaching { SettingsAction::StopTeaching } else { SettingsAction::TeachVoice };
        }
        if taught && !teaching && secondary_button(ui, "Forget My Voice").clicked() {
            *action = SettingsAction::ForgetVoice;
        }
    });
    let (color, text) = match mic.lesson {
        Some(Lesson::Phrase(heard)) => (
            ACCENT_AMBER,
            format!(
                "Say \"Metal, clip that\" the way you would in a game, then wait a moment. \
                 {} of {}",
                heard + 1,
                Teacher::PHRASES
            ),
        ),
        Some(Lesson::OtherTalk(seconds)) => (
            ACCENT_AMBER,
            format!(
                "Good. Now talk about anything else, such as your last match, so it learns what \
                 to ignore. {seconds} seconds left"
            ),
        ),
        Some(Lesson::Done) => {
            (STATUS_LIVE, "It knows your voice now. Start a replay and try it.".into())
        }
        Some(Lesson::Failed) => (
            STATUS_DANGER,
            "That didn't work. Say it the same way each time, and don't say it while talking \
             about something else."
                .into(),
        ),
        None if taught => (
            TEXT_MUTED,
            "Listens for your voice. Only a description of how it sounds is saved, on this PC."
                .into(),
        ),
        None => (
            TEXT_MUTED,
            "If it doesn't hear you well, teach it how you say it. Works with any accent and \
             takes half a minute."
                .into(),
        ),
    };
    ui.label(RichText::new(text).size(12.0).color(color));
}

pub fn show_auto_clip_card(ui: &mut Ui, config: &mut AppConfig, status: &CaptureStatus, daemon_online: bool) {
    let replay_secs = config.buffer_seconds;
    let auto = &mut config.auto_clip;
    card(ui, "AUTOMATIC CLIPS", |ui| {
        toggle_row(ui, "Save My Best Kills by Themselves", &mut auto.enabled);
        if !auto.enabled {
            hint(ui, "For Counter-Strike 2, Dota 2, League of Legends, Valorant and Marvel Rivals.");
            return;
        }
        let kills = [(1, "Every Kill"), (2, "Double"), (3, "Triple"), (4, "4 Kills"), (5, "Ace / Penta")];
        if let Some(least) = form_row(ui, "Save From", |ui| segmented(ui, &kills, Some(auto.min_kills))) {
            auto.min_kills = least;
        }
        toggle_row(ui, "Stolen Dragons, Barons and Heralds", &mut auto.steals);
        form_row(ui, "Before the First Kill", |ui| {
            slider(ui, &mut auto.before_secs, 3..=60, 200.0);
            ui.label(format!("{} s", auto.before_secs));
        });
        form_row(ui, "After the Last Kill", |ui| {
            slider(ui, &mut auto.after_secs, 2..=30, 200.0);
            ui.label(format!("{} s", auto.after_secs));
        });
        if auto.before_secs + auto.after_secs + 20 > replay_secs {
            hint(
                ui,
                "Your replay is short for this, so long fights may be cut. A longer Replay Length helps.",
            );
        }
        if let Some(error) = status.auto_clip_error.as_ref().filter(|_| daemon_online) {
            ui.label(RichText::new(error).size(12.0).color(STATUS_DANGER));
        }
        hint(
            ui,
            "Works while a replay is running. Kills close together become one clip, saved 15 to 30 \
             seconds after the last one. While you record, kills are only marked in the recording.",
        );
        hint(
            ui,
            "In Valorant and Marvel Rivals, Metal TV looks for your kills in the recorded picture, so \
             don't cover the kill list or the KO banner with an overlay.",
        );
        hint(
            ui,
            "Restart Counter-Strike 2 and Dota 2 once after turning this on: Metal TV adds a small file \
             to their settings folders, so they report your kills to this PC. Dota 2 also needs \
             -gamestateintegration in its launch options in Steam. Turning this off removes the files.",
        );
    });
}

pub fn show_hud_card(ui: &mut Ui, config: &mut AppConfig) {
    card(ui, "STATUS HUD", |ui| {
        toggle_row(ui, "Show Status While Playing", &mut config.hud_enabled);
        if config.hud_enabled {
            let corners = [
                (ToastCorner::TopLeft, "Top Left"),
                (ToastCorner::TopRight, "Top Right"),
                (ToastCorner::BottomLeft, "Bottom Left"),
                (ToastCorner::BottomRight, "Bottom Right"),
            ];
            let picked = form_row(ui, "Corner", |ui| {
                segmented(ui, &corners, Some(config.hud_corner))
            });
            if let Some(corner) = picked {
                config.hud_corner = corner;
            }
        }
        hint(
            ui,
            "Shows recording, bookmarks and microphone. It's left out of your clips. Games in \
             exclusive fullscreen cover it; use borderless or windowed mode.",
        );
    });
}
