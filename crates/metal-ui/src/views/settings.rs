use crate::icons::{icon_button, paint_icon, paint_level_meter, paint_status_dot, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::titlebar::format_status_pill;
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use metal_core::config::AppConfig;
use metal_core::models::{
    CaptureSource, CaptureStatus, CaptureTargets, EncoderKind, ResolutionPreset,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    CaptureVideo,
    AudioTracks,
    Hotkeys,
    Storage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSourceMode {
    AutoDetect,
    Window,
    Display,
}

impl From<&CaptureSource> for CaptureSourceMode {
    fn from(source: &CaptureSource) -> Self {
        match source {
            CaptureSource::Auto => Self::AutoDetect,
            CaptureSource::Window { .. } => Self::Window,
            CaptureSource::Display { .. } => Self::Display,
        }
    }
}

pub const AUTO_DETECT_LABEL: &str = "Auto-Detect Active Game Window";

#[derive(Debug, Clone)]
pub struct SettingsUiState {
    pub active_section: SettingsSection,
    pub targets: CaptureTargets,
    pub targets_version: u64,
    pub refreshing_targets: bool,
    pub game_audio_device: String,
    pub mic_device_label: String,
    pub feedback_message: Option<String>,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            active_section: SettingsSection::CaptureVideo,
            targets: CaptureTargets::default(),
            targets_version: 0,
            refreshing_targets: false,
            game_audio_device: "System Default — Headphones (WASAPI Loopback)".to_string(),
            mic_device_label: "Default Microphone (48 kHz)".to_string(),
            feedback_message: None,
        }
    }
}

pub fn selected_source_label(source: &CaptureSource, targets: &CaptureTargets) -> String {
    match source {
        CaptureSource::Auto => AUTO_DETECT_LABEL.to_string(),
        CaptureSource::Window { hwnd, title, exe } => {
            if let Some(w) = targets.windows.iter().find(|w| w.hwnd == *hwnd) {
                w.display_label.clone()
            } else {
                format!("{title} — {exe}")
            }
        }
        CaptureSource::Display {
            device_name,
            friendly_name,
            width,
            height,
            is_primary,
        } => {
            if let Some(d) = targets
                .displays
                .iter()
                .find(|d| d.device_name == *device_name)
            {
                d.display_label.clone()
            } else if *is_primary {
                format!("{friendly_name} ({width}×{height}) • Primary")
            } else {
                format!("{friendly_name} ({width}×{height})")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    SaveAndSync,
    OpenStorageModal,
    BrowseFolder,
    RefreshTargets,
}

pub fn show_settings(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    status: &CaptureStatus,
    daemon_online: bool,
) -> SettingsAction {
    let mut action = SettingsAction::None;

    ui.horizontal_top(|ui| {
        // 180px left navigation rail
        Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(160.0);
                ui.set_min_height(ui.available_height().max(520.0));
                ui.vertical(|ui| {
                    for (sec, icon, label) in [
                        (
                            SettingsSection::CaptureVideo,
                            VectorIcon::VideoCam,
                            "Capture & Video",
                        ),
                        (
                            SettingsSection::AudioTracks,
                            VectorIcon::Sliders,
                            "Audio Tracks",
                        ),
                        (SettingsSection::Hotkeys, VectorIcon::Keyboard, "Hotkeys"),
                        (SettingsSection::Storage, VectorIcon::HardDrive, "Storage"),
                    ] {
                        let active = state.active_section == sec;
                        let resp = Frame::new()
                            .fill(if active {
                                BG_CONTROL
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if active {
                                    ACCENT_AMBER
                                } else {
                                    egui::Color32::TRANSPARENT
                                },
                            ))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(14.0, 14.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        r,
                                        icon,
                                        if active {
                                            ACCENT_AMBER
                                        } else {
                                            TEXT_SECONDARY
                                        },
                                    );
                                    ui.label(
                                        RichText::new(label).size(12.5).color(if active {
                                            TEXT_PRIMARY
                                        } else {
                                            TEXT_SECONDARY
                                        }),
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            state.active_section = sec;
                        }
                    }

                    ui.add_space(24.0);
                    ui.label(
                        RichText::new("Metal TV v0.1.0 • MIT")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                });
            });

        ui.add_space(14.0);

        // Right content column showing ONLY the active section so everything fits inside 1280x760
        ui.vertical(|ui| {
            let col_w = ui.available_width().max(560.0);
            let card_min_w = (col_w - 34.0).max(520.0);

            match state.active_section {
                SettingsSection::CaptureVideo => {
                    show_capture_source_card(ui, config, state, card_min_w, &mut action);
                    ui.add_space(12.0);
                    show_replay_video_card(ui, config, card_min_w);
                }
                SettingsSection::AudioTracks => {
                    show_audio_tracks_card(ui, config, state, card_min_w);
                }
                SettingsSection::Hotkeys => {
                    show_hotkeys_card(ui, config, status, daemon_online, card_min_w);
                }
                SettingsSection::Storage => {
                    show_storage_card(ui, config, card_min_w, &mut action);
                }
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let save_btn =
                    egui::Button::new(RichText::new("Save Settings").strong().color(BG_CANVAS))
                        .fill(ACCENT_AMBER);
                if ui.add(save_btn).clicked() {
                    action = SettingsAction::SaveAndSync;
                }
                if let Some(msg) = state.feedback_message.as_deref() {
                    ui.add_space(12.0);
                    ui.label(RichText::new(msg).size(12.0).color(TEXT_SECONDARY));
                }
            });
        });
    });

    action
}

fn show_capture_source_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    card_min_w: f32,
    action: &mut SettingsAction,
) {
    let source_mode = CaptureSourceMode::from(&config.capture_source);

    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(card_min_w);
            ui.label(
                RichText::new("CAPTURE SOURCE")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Mode").size(12.5).color(TEXT_SECONDARY));
                ui.add_space(12.0);
                for (m, lbl) in [
                    (CaptureSourceMode::AutoDetect, "Auto-Detect"),
                    (CaptureSourceMode::Window, "Open Windows"),
                    (CaptureSourceMode::Display, "Displays / Monitors"),
                ] {
                    let active = source_mode == m;
                    let btn = egui::Button::new(
                        RichText::new(lbl)
                            .size(12.0)
                            .color(if active { ACCENT_AMBER } else { TEXT_SECONDARY }),
                    )
                    .fill(if active { BG_CANVAS } else { BG_CONTROL })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active { ACCENT_AMBER } else { BORDER_SUBTLE },
                    ));
                    if ui.add(btn).clicked() {
                        match m {
                            CaptureSourceMode::AutoDetect => {
                                config.capture_source = CaptureSource::Auto;
                            }
                            CaptureSourceMode::Window => {
                                if let Some(first) = state.targets.windows.first() {
                                    config.capture_source = CaptureSource::Window {
                                        hwnd: first.hwnd,
                                        title: first.title.clone(),
                                        exe: first.exe.clone(),
                                    };
                                }
                            }
                            CaptureSourceMode::Display => {
                                if let Some(first) = state.targets.displays.first() {
                                    config.capture_source = CaptureSource::Display {
                                        device_name: first.device_name.clone(),
                                        friendly_name: first.friendly_name.clone(),
                                        width: first.width,
                                        height: first.height,
                                        is_primary: first.is_primary,
                                    };
                                }
                            }
                        }
                    }
                }
            });

            ui.add_space(8.0);
            let selected_text = selected_source_label(&config.capture_source, &state.targets);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Target").size(12.5).color(TEXT_SECONDARY));
                ui.add_space(6.0);
                egui::ComboBox::from_id_salt("capture_target_combo")
                    .width(460.0)
                    .selected_text(selected_text)
                    .show_ui(ui, |ui| {
                        ui.label(
                            RichText::new("AUTO-DETECT")
                                .size(10.5)
                                .strong()
                                .color(TEXT_MUTED),
                        );
                        if ui
                            .selectable_label(
                                matches!(config.capture_source, CaptureSource::Auto),
                                AUTO_DETECT_LABEL,
                            )
                            .clicked()
                        {
                            config.capture_source = CaptureSource::Auto;
                        }

                        ui.separator();
                        ui.label(
                            RichText::new("OPEN WINDOWS")
                                .size(10.5)
                                .strong()
                                .color(TEXT_MUTED),
                        );
                        if state.targets.windows.is_empty() {
                            ui.label(
                                RichText::new("No open windows reported — click Refresh")
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        } else {
                            for win in &state.targets.windows {
                                let is_selected = matches!(
                                    &config.capture_source,
                                    CaptureSource::Window { hwnd, .. } if *hwnd == win.hwnd
                                );
                                if ui.selectable_label(is_selected, &win.display_label).clicked() {
                                    config.capture_source = CaptureSource::Window {
                                        hwnd: win.hwnd,
                                        title: win.title.clone(),
                                        exe: win.exe.clone(),
                                    };
                                }
                            }
                        }

                        ui.separator();
                        ui.label(
                            RichText::new("DISPLAYS / MONITORS")
                                .size(10.5)
                                .strong()
                                .color(TEXT_MUTED),
                        );
                        if state.targets.displays.is_empty() {
                            ui.label(
                                RichText::new("No monitors reported — click Refresh")
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        } else {
                            for disp in &state.targets.displays {
                                let is_selected = matches!(
                                    &config.capture_source,
                                    CaptureSource::Display { device_name, .. }
                                        if *device_name == disp.device_name
                                );
                                if ui.selectable_label(is_selected, &disp.display_label).clicked() {
                                    config.capture_source = CaptureSource::Display {
                                        device_name: disp.device_name.clone(),
                                        friendly_name: disp.friendly_name.clone(),
                                        width: disp.width,
                                        height: disp.height,
                                        is_primary: disp.is_primary,
                                    };
                                }
                            }
                        }
                    });
                if icon_button(ui, VectorIcon::Refresh, 26.0, false, "Refresh targets").clicked() {
                    state.refreshing_targets = true;
                    *action = SettingsAction::RefreshTargets;
                }
                if state.refreshing_targets {
                    ui.label(RichText::new("Refreshing...").size(11.5).color(TEXT_MUTED));
                }
            });
        });
}

fn show_replay_video_card(ui: &mut Ui, config: &mut AppConfig, card_min_w: f32) {
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(card_min_w);
            ui.label(
                RichText::new("INSTANT REPLAY & VIDEO")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label("Auto-Capture Detected Games");
                ui.checkbox(&mut config.auto_capture_games, "");
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Buffer Length");
                for (secs, lbl) in [(30, "30s"), (60, "1m"), (120, "2m"), (300, "5m")] {
                    let active = config.buffer_seconds == secs;
                    let btn = egui::Button::new(
                        RichText::new(lbl)
                            .size(12.0)
                            .color(if active { BG_CANVAS } else { TEXT_SECONDARY }),
                    )
                    .fill(if active { ACCENT_AMBER } else { BG_CONTROL });
                    if ui.add(btn).clicked() {
                        config.buffer_seconds = secs;
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Resolution");
                for preset in [
                    ResolutionPreset::P720,
                    ResolutionPreset::P1080,
                    ResolutionPreset::P1440,
                    ResolutionPreset::Native,
                ] {
                    if ui
                        .selectable_label(config.resolution == preset, preset.label())
                        .clicked()
                    {
                        config.resolution = preset;
                    }
                }
                ui.add_space(16.0);
                ui.label("FPS");
                for fps in [30u32, 60u32] {
                    if ui
                        .selectable_label(config.fps == fps, format!("{fps} fps"))
                        .clicked()
                    {
                        config.fps = fps;
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Hardware Encoder");
                let current = config
                    .encoder_override
                    .map_or("Auto (NVENC / AMF / QSV / CPU)", EncoderKind::display_name);
                egui::ComboBox::from_id_salt("encoder_combo")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(config.encoder_override.is_none(), "Auto")
                            .clicked()
                        {
                            config.encoder_override = None;
                        }
                        for kind in [
                            EncoderKind::Nvenc,
                            EncoderKind::Amf,
                            EncoderKind::Qsv,
                            EncoderKind::CpuX264,
                        ] {
                            if ui
                                .selectable_label(
                                    config.encoder_override == Some(kind),
                                    kind.display_name(),
                                )
                                .clicked()
                            {
                                config.encoder_override = Some(kind);
                            }
                        }
                    });
            });
        });
}

fn show_audio_tracks_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
    card_min_w: f32,
) {
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(card_min_w);
            ui.label(
                RichText::new("AUDIO DEVICES (SEPARATE TRACKS)")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label("Game Audio");
                egui::ComboBox::from_id_salt("game_audio_dev_combo")
                    .width(300.0)
                    .selected_text(&state.game_audio_device)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.game_audio_device,
                            "System Default — Headphones (WASAPI Loopback)".to_string(),
                            "System Default — Headphones (WASAPI Loopback)",
                        );
                    });
                paint_level_meter(ui, 0.42, 110.0, 10.0);
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Microphone");
                egui::ComboBox::from_id_salt("mic_audio_dev_combo")
                    .width(300.0)
                    .selected_text(&state.mic_device_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.mic_device_label,
                            "Default Microphone (48 kHz)".to_string(),
                            "Default Microphone (48 kHz)",
                        );
                    });
                paint_level_meter(ui, 0.28, 110.0, 10.0);
            });

            ui.add_space(10.0);
            ui.checkbox(&mut config.mic_enabled, "Record Microphone on Track 2");
            ui.add_space(4.0);
            ui.checkbox(
                &mut config.toast_enabled,
                "Show In-Game Corner Toast on Clip Save",
            );
        });
}

fn show_hotkeys_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    status: &CaptureStatus,
    daemon_online: bool,
    card_min_w: f32,
) {
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(card_min_w);
            ui.label(
                RichText::new("HOTKEYS")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0);

            let (dot_color, status_text) =
                format_status_pill(status, daemon_online, &config.clip_hotkey);
            Frame::new()
                .fill(BG_CONTROL)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        paint_status_dot(ui, dot_color, 4.0);
                        ui.label(RichText::new(status_text).size(12.0).color(TEXT_PRIMARY));
                    });
                });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label("Save Instant Replay");
                ui.add_sized(
                    [100.0, 26.0],
                    egui::TextEdit::singleline(&mut config.clip_hotkey),
                );
                ui.add_space(20.0);
                ui.label("Start / Stop Recording");
                ui.add_sized(
                    [100.0, 26.0],
                    egui::TextEdit::singleline(&mut config.record_hotkey),
                );
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Press Save Settings to apply hotkey changes to the background daemon.",
                )
                .size(11.5)
                .color(TEXT_MUTED),
            );
        });
}

fn show_storage_card(
    ui: &mut Ui,
    config: &mut AppConfig,
    card_min_w: f32,
    action: &mut SettingsAction,
) {
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(card_min_w);
            ui.label(
                RichText::new("STORAGE")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label("Save Folder");
                let mut dir_str = config.clips_dir.to_string_lossy().into_owned();
                if ui
                    .add_sized([360.0, 26.0], egui::TextEdit::singleline(&mut dir_str))
                    .changed()
                {
                    config.clips_dir = std::path::PathBuf::from(dir_str);
                }
                if ui.button("Browse").clicked() {
                    *action = SettingsAction::BrowseFolder;
                }
                if ui.button("Manage Disk Usage").clicked() {
                    *action = SettingsAction::OpenStorageModal;
                }
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Clips and recordings are saved directly to this folder as MP4 files.",
                )
                .size(11.5)
                .color(TEXT_MUTED),
            );
        });
}
