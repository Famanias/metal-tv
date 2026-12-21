use crate::icons::{icon_button, paint_icon, paint_level_meter, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use metal_core::config::AppConfig;
use metal_core::models::{EncoderKind, ResolutionPreset};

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

#[derive(Debug, Clone)]
pub struct SettingsUiState {
    pub active_section: SettingsSection,
    pub source_mode: CaptureSourceMode,
    pub selected_target: String,
    pub game_audio_device: String,
    pub mic_device_label: String,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            active_section: SettingsSection::CaptureVideo,
            source_mode: CaptureSourceMode::AutoDetect,
            selected_target: "Primary Display (WGC)".to_string(),
            game_audio_device: "System Default — Headphones (WASAPI Loopback)".to_string(),
            mic_device_label: "Default Microphone (48 kHz)".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    SaveAndSync,
    OpenStorageModal,
    BrowseFolder,
}

pub fn show_settings(
    ui: &mut Ui,
    config: &mut AppConfig,
    state: &mut SettingsUiState,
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
                        (SettingsSection::CaptureVideo, VectorIcon::VideoCam, "Capture & Video"),
                        (SettingsSection::AudioTracks, VectorIcon::Sliders, "Audio Tracks"),
                        (SettingsSection::Hotkeys, VectorIcon::Keyboard, "Hotkeys"),
                        (SettingsSection::Storage, VectorIcon::HardDrive, "Storage"),
                    ] {
                        let active = state.active_section == sec;
                        let resp = Frame::new()
                            .fill(if active { BG_CONTROL } else { egui::Color32::TRANSPARENT })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if active { ACCENT_AMBER } else { egui::Color32::TRANSPARENT },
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
                                        if active { ACCENT_AMBER } else { TEXT_SECONDARY },
                                    );
                                    ui.label(
                                        RichText::new(label)
                                            .size(12.5)
                                            .color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }),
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

        // Right content column (uniform full-width cards stacked vertically)
        ui.vertical(|ui| {
            let col_w = ui.available_width().max(560.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.vertical(|ui| {

            // 1. CAPTURE SOURCE card
            Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_width(col_w - 34.0);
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
                            (CaptureSourceMode::AutoDetect, "Auto-Detect Game"),
                            (CaptureSourceMode::Window, "Window"),
                            (CaptureSourceMode::Display, "Display"),
                        ] {
                            let active = state.source_mode == m;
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
                                state.source_mode = m;
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Target").size(12.5).color(TEXT_SECONDARY));
                        ui.add_space(6.0);
                        egui::ComboBox::from_id_salt("capture_target_combo")
                            .width(300.0)
                            .selected_text(&state.selected_target)
                            .show_ui(ui, |ui| {
                                for opt in [
                                    "Primary Display (WGC)",
                                    "Auto-Detect Active Game Window",
                                    "Display 1 (1920x1080)",
                                ] {
                                    ui.selectable_value(
                                        &mut state.selected_target,
                                        opt.to_string(),
                                        opt,
                                    );
                                }
                            });
                        if icon_button(ui, VectorIcon::Refresh, 26.0, false, "Refresh targets")
                            .clicked()
                        {
                            state.selected_target = "Primary Display (WGC)".to_string();
                        }
                        if ui.button("Pick Screen...").clicked() {
                            state.source_mode = CaptureSourceMode::Display;
                            state.selected_target = "Display 1 (1920x1080)".to_string();
                        }
                    });
                });

            ui.add_space(12.0);

            // 2. INSTANT REPLAY & VIDEO card
            Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_width(col_w - 34.0);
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

            ui.add_space(12.0);

            // 3. AUDIO DEVICES (SEPARATE TRACKS) card
            Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_width(col_w - 34.0);
                    ui.label(
                        RichText::new("AUDIO DEVICES (SEPARATE TRACKS)")
                            .size(11.0)
                            .strong()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label("Game Audio");
                        egui::ComboBox::from_id_salt("game_audio_dev_combo")
                            .width(280.0)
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

                    ui.horizontal(|ui| {
                        ui.label("Microphone");
                        egui::ComboBox::from_id_salt("mic_audio_dev_combo")
                            .width(280.0)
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

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut config.mic_enabled, "Record Microphone on Track 2");
                        ui.checkbox(
                            &mut config.toast_enabled,
                            "Show In-Game Corner Toast on Clip Save",
                        );
                    });
                });

            ui.add_space(12.0);

            // 4. HOTKEYS & STORAGE card
            Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_width(col_w - 34.0);
                    ui.label(
                        RichText::new("HOTKEYS & STORAGE")
                            .size(11.0)
                            .strong()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label("Save Instant Replay");
                        ui.add_sized(
                            [90.0, 26.0],
                            egui::TextEdit::singleline(&mut config.clip_hotkey),
                        );
                        ui.add_space(16.0);
                        ui.label("Start / Stop Recording");
                        ui.add_sized(
                            [90.0, 26.0],
                            egui::TextEdit::singleline(&mut config.record_hotkey),
                        );
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Save Folder");
                        let mut dir_str = config.clips_dir.to_string_lossy().into_owned();
                        if ui
                            .add_sized([340.0, 26.0], egui::TextEdit::singleline(&mut dir_str))
                            .changed()
                        {
                            config.clips_dir = std::path::PathBuf::from(dir_str);
                        }
                        if ui.button("Browse").clicked() {
                            action = SettingsAction::BrowseFolder;
                        }
                        if ui.button("Manage Disk Usage").clicked() {
                            action = SettingsAction::OpenStorageModal;
                        }
                    });
                });

            ui.add_space(14.0);
            let save_btn = egui::Button::new(
                RichText::new("Save Settings")
                    .strong()
                    .color(BG_CANVAS),
            )
            .fill(ACCENT_AMBER);
            if ui.add(save_btn).clicked() {
                action = SettingsAction::SaveAndSync;
            }
                });
            });
        });
    });

    action
}
