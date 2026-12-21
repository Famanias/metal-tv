use crate::icons::{icon_button, paint_icon, VectorIcon};
use crate::theme::{
    ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke};
use metal_core::bitrate::{compute_target_bitrate_kbps, estimate_size_mb};
use metal_core::models::{ClipMetadata, EncoderKind, ExportTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharePlatform {
    Discord,
    TikTok,
    X,
    Facebook,
    YouTube,
}

impl SharePlatform {
    pub fn label(self) -> &'static str {
        match self {
            Self::Discord => "Discord",
            Self::TikTok => "TikTok",
            Self::X => "X",
            Self::Facebook => "Facebook",
            Self::YouTube => "YouTube",
        }
    }

    pub fn sublabel(self) -> &'static str {
        match self {
            Self::Discord => "25 MB",
            Self::TikTok => "100 MB",
            Self::X => "50 MB",
            Self::Facebook => "100 MB",
            Self::YouTube => "Original",
        }
    }

    pub fn uploader_url(self) -> &'static str {
        match self {
            Self::Discord => "https://discord.com/app",
            Self::TikTok => "https://www.tiktok.com/upload",
            Self::X => "https://x.com/compose/post",
            Self::Facebook => "https://www.facebook.com/",
            Self::YouTube => "https://studio.youtube.com/",
        }
    }

    /// Platform default target-size presets per spec §2.10:
    /// Discord -> 25 MB, TikTok/Facebook -> 100 MB, X -> 50 MB, YouTube -> Original.
    pub fn default_target(self) -> ExportTarget {
        match self {
            Self::Discord => ExportTarget::Discord25Mb,
            Self::TikTok | Self::Facebook => ExportTarget::CustomMb(100),
            Self::X => ExportTarget::Discord50Mb,
            Self::YouTube => ExportTarget::Original,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepShareAction {
    None,
    Close,
    CompressAndCopy,
    RevealInExplorer,
    OpenWebUploader,
}

pub fn show_prep_share_modal(
    ctx: &egui::Context,
    clip: &ClipMetadata,
    trimmed_secs: f64,
    encoder: EncoderKind,
    platform: &mut SharePlatform,
    target: &mut ExportTarget,
    status_msg: Option<&str>,
) -> PrepShareAction {
    let mut action = PrepShareAction::None;

    egui::Window::new("Prep & Share")
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([560.0, 430.0])
        .frame(
            Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Prep & Share")
                            .strong()
                            .size(18.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} • {:.1}s trimmed • Local export only",
                            clip.game, trimmed_secs
                        ))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if icon_button(ui, VectorIcon::Close, 26.0, false, "Close").clicked() {
                        action = PrepShareAction::Close;
                    }
                });
            });

            ui.add_space(14.0);
            ui.label(
                RichText::new("TARGET PLATFORM")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);

            ui.columns(5, |cols| {
                for (idx, p) in [
                    SharePlatform::Discord,
                    SharePlatform::TikTok,
                    SharePlatform::X,
                    SharePlatform::Facebook,
                    SharePlatform::YouTube,
                ]
                .into_iter()
                .enumerate()
                {
                    let active = *platform == p;
                    let resp = Frame::new()
                        .fill(if active { BG_CANVAS } else { BG_CONTROL })
                        .stroke(Stroke::new(
                            if active { 1.5_f32 } else { 1.0_f32 },
                            if active { ACCENT_AMBER } else { BORDER_SUBTLE },
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 10))
                        .show(&mut cols[idx], |ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(p.label())
                                        .strong()
                                        .size(12.5)
                                        .color(if active { ACCENT_AMBER } else { TEXT_PRIMARY }),
                                );
                                ui.label(
                                    RichText::new(p.sublabel())
                                        .size(11.0)
                                        .color(TEXT_SECONDARY),
                                );
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        *platform = p;
                        *target = p.default_target();
                    }
                }
            });

            ui.add_space(14.0);
            // Spec invariant: heading MUST read "OUTPUT SUMMARY"
            ui.label(
                RichText::new("OUTPUT SUMMARY")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);

            Frame::new()
                .fill(BG_CANVAS)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Target Limit").size(12.0).color(TEXT_SECONDARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            for (t, lbl) in [
                                (ExportTarget::Original, "Orig"),
                                (ExportTarget::CustomMb(100), "100 MB"),
                                (ExportTarget::Discord50Mb, "50 MB"),
                                (ExportTarget::Discord25Mb, "25 MB"),
                                (ExportTarget::Discord10Mb, "10 MB"),
                            ] {
                                let active = *target == t;
                                let btn = egui::Button::new(
                                    RichText::new(lbl)
                                        .size(11.5)
                                        .color(if active { BG_CANVAS } else { TEXT_SECONDARY }),
                                )
                                .fill(if active { ACCENT_AMBER } else { BG_CONTROL });
                                if ui.add(btn).clicked() {
                                    *target = t;
                                }
                            }
                        });
                    });

                    let est_mb = target
                        .target_mb()
                        .and_then(|mb| compute_target_bitrate_kbps(trimmed_secs, mb, 128))
                        .map(|kbps| estimate_size_mb(trimmed_secs, kbps, 128))
                        .unwrap_or(clip.size_bytes as f64 / (1024.0 * 1024.0));

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Estimated Output")
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{:.1} MB • {}p{} ({})",
                                    est_mb,
                                    clip.height,
                                    clip.fps,
                                    encoder.display_name()
                                ))
                                .monospace()
                                .size(12.0)
                                .color(TEXT_PRIMARY),
                            );
                        });
                    });

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Local File").size(12.0).color(TEXT_SECONDARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(clip.file_path.to_string_lossy())
                                    .monospace()
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                });

            ui.add_space(14.0);
            ui.label(
                RichText::new("ONE-CLICK LOCAL ACTIONS")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);

            // Primary action button with crisp vector clipboard icon
            let primary_resp = Frame::new()
                .fill(ACCENT_AMBER)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        paint_icon(ui.painter(), r, VectorIcon::Clipboard, BG_CANVAS);
                        ui.label(
                            RichText::new("Compress & Copy Video")
                                .strong()
                                .size(13.5)
                                .color(BG_CANVAS),
                        );
                    });
                })
                .response
                .interact(egui::Sense::click());
            if primary_resp.clicked() {
                action = PrepShareAction::CompressAndCopy;
            }

            ui.add_space(8.0);
            ui.columns(2, |cols| {
                let rev = Frame::new()
                    .fill(BG_CONTROL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(&mut cols[0], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(14.0, 14.0),
                                egui::Sense::hover(),
                            );
                            paint_icon(ui.painter(), r, VectorIcon::Folder, TEXT_PRIMARY);
                            ui.label(
                                RichText::new("Reveal in Explorer")
                                    .size(12.5)
                                    .color(TEXT_PRIMARY),
                            );
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if rev.clicked() {
                    action = PrepShareAction::RevealInExplorer;
                }

                let web = Frame::new()
                    .fill(BG_CONTROL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(&mut cols[1], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(14.0, 14.0),
                                egui::Sense::hover(),
                            );
                            paint_icon(ui.painter(), r, VectorIcon::ExternalLink, TEXT_PRIMARY);
                            ui.label(
                                RichText::new("Open Web Uploader")
                                    .size(12.5)
                                    .color(TEXT_PRIMARY),
                            );
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if web.clicked() {
                    action = PrepShareAction::OpenWebUploader;
                }
            });

            if let Some(msg) = status_msg {
                ui.add_space(8.0);
                ui.label(RichText::new(msg).size(12.0).color(ACCENT_AMBER));
            }
        });

    action
}
