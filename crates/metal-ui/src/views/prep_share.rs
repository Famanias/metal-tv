use crate::icons::{ghost_icon_button, VectorIcon};
use crate::jobs::JobView;
use crate::share::{link_note, service_name};
use crate::theme::{
    mono, semibold, ACCENT_AMBER, ACCENT_TINT, BG_CANVAS, BG_CONTROL, BG_HOVER, BORDER_ACTIVE,
    BORDER_SUBTLE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::jobs::{show_job, JobAction};
use crate::views::viewer::{frame_toggle, output_label, size_estimate, TARGET_OPTIONS};
use crate::widgets::{
    elide_middle, fit_text, hint, modal, paint_text_left, section_label, segmented, Button,
    ButtonKind,
};
use egui::{
    vec2, Align, CornerRadius, Frame, Layout, Margin, Pos2, RichText, Sense, Stroke, StrokeKind,
    Ui, WidgetInfo, WidgetType,
};
use metal_core::edit::FrameShape;
use std::path::Path;
use metal_core::models::{ClipMetadata, EncoderKind, ExportTarget};
use metal_core::share::{ShareConfig, ShareService};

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
            Self::Discord => "20 MB",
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
    /// Discord -> 20 MB (its default upload limit), TikTok/Facebook -> 100 MB, X -> 50 MB, YouTube -> Original.
    pub fn default_target(self) -> ExportTarget {
        match self {
            Self::Discord => ExportTarget::Discord20Mb,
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
    Upload,
    Job(JobAction),
    RevealInExplorer,
    OpenWebUploader,
}

const MODAL_W: f32 = 560.0;

fn platform_tile(ui: &mut Ui, platform: SharePlatform, width: f32, active: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 58.0), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, true, active, platform.label())
    });
    let (fill, border) = if active {
        (ACCENT_TINT, Stroke::new(1.5_f32, ACCENT_AMBER))
    } else if resp.hovered() {
        (BG_HOVER, Stroke::new(1.0_f32, BORDER_ACTIVE))
    } else {
        (BG_CONTROL, Stroke::new(1.0_f32, BORDER_SUBTLE))
    };
    ui.painter().rect(rect, 6.0, fill, border, StrokeKind::Inside);
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(3.0),
            4.0,
            Stroke::new(1.0_f32, TEXT_PRIMARY),
            StrokeKind::Inside,
        );
    }
    let sub_color = if active { ACCENT_AMBER } else { TEXT_SECONDARY };
    for (text, font, color, dy) in [
        (platform.label(), semibold(13.0), TEXT_PRIMARY, -9.0),
        (platform.sublabel(), mono(11.0), sub_color, 11.0),
    ] {
        let g = fit_text(ui, text, font, color, width - 8.0);
        let pos = Pos2::new(rect.center().x - g.size().x * 0.5, rect.center().y + dy);
        paint_text_left(ui, g, pos.x, pos.y);
    }
    resp.clicked()
}

fn summary_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_height(32.0);
        ui.label(RichText::new(label).color(TEXT_SECONDARY));
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

#[allow(clippy::too_many_arguments)]
pub fn show_prep_share_modal(
    ctx: &egui::Context,
    clip: &ClipMetadata,
    trimmed_secs: f64,
    encoder: EncoderKind,
    platform: &mut SharePlatform,
    target: &mut ExportTarget,
    frame: &mut FrameShape,
    // The file that may leave this PC, if there is one.
    shareable: Option<&Path>,
    share: &ShareConfig,
    // What still has to be set up before uploading.
    share_problem: Option<&str>,
    // The latest export or upload of this clip.
    job: Option<&JobView>,
    status_msg: Option<&str>,
) -> PrepShareAction {
    let sharing = share.service != ShareService::Off;
    let exporting = job.is_some_and(JobView::is_active);
    let (mut action, dismissed) = modal(ctx, "prep_share_modal", MODAL_W, |ui| {
        let mut action = PrepShareAction::None;
        let max_h = (ctx.screen_rect().height() - 80.0).max(240.0);
        egui::ScrollArea::vertical()
            .max_height(max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let modal_w = ui.available_width();

        ui.horizontal(|ui| {
            ui.label(RichText::new("Prep & Share").font(semibold(18.0)).color(TEXT_PRIMARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = ghost_icon_button(
                    ui,
                    VectorIcon::Close,
                    28.0,
                    TEXT_SECONDARY,
                    BG_HOVER,
                    "Close",
                );
                if close.clicked() {
                    action = PrepShareAction::Close;
                }
            });
        });
        ui.label(
            RichText::new(format!(
                "{} • {trimmed_secs:.1}s trimmed{}",
                clip.game,
                if sharing { "" } else { " • Local export only" }
            ))
            .color(TEXT_SECONDARY),
        );

        ui.add_space(12.0);
        section_label(ui, "TARGET PLATFORM");
        let platforms = [
            SharePlatform::Discord,
            SharePlatform::TikTok,
            SharePlatform::X,
            SharePlatform::Facebook,
            SharePlatform::YouTube,
        ];
        ui.horizontal(|ui| {
            let gap = 8.0;
            ui.spacing_mut().item_spacing.x = gap;
            let w = (modal_w - gap * 4.0) / 5.0;
            for p in platforms {
                if platform_tile(ui, p, w, *platform == p) {
                    *platform = p;
                    *target = p.default_target();
                }
            }
        });

        ui.add_space(12.0);
        // Spec invariant: heading MUST read "OUTPUT SUMMARY"
        section_label(ui, "OUTPUT SUMMARY");
        Frame::new()
            .fill(BG_CANVAS)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.set_width((modal_w - 30.0).max(180.0));
                ui.spacing_mut().item_spacing.y = 4.0;
                summary_row(ui, "Target Limit", |ui| {
                    if let Some(t) = segmented(ui, &TARGET_OPTIONS, Some(*target)) {
                        *target = t;
                    }
                });
                summary_row(ui, "Vertical Video", |ui| frame_toggle(ui, frame));
                summary_row(ui, "Output Size", |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} • {} ({})",
                            size_estimate(clip, trimmed_secs, *target),
                            output_label(clip, *frame),
                            encoder.display_name()
                        ))
                        .font(mono(12.0))
                        .color(TEXT_PRIMARY),
                    );
                });
                summary_row(ui, "Local File", |ui| {
                    let Some(path) = shareable.map(Path::to_string_lossy) else {
                        let text = "Something is hidden or muted, so export it first";
                        ui.label(RichText::new(text).size(12.0).color(ACCENT_AMBER));
                        return;
                    };
                    ui.label(
                        RichText::new(elide_middle(&path, 56))
                            .font(mono(11.0))
                            .color(TEXT_SECONDARY),
                    )
                    .on_hover_text(path.as_ref());
                });
            });

        ui.add_space(12.0);
        if sharing {
            section_label(ui, "SHARE A LINK");
            ui.add_enabled_ui(!exporting && share_problem.is_none(), |ui| {
                let label = format!("Upload to {} & Copy Link", service_name(share.service));
                let upload = Button::new(ButtonKind::Primary, &label)
                    .icon(VectorIcon::Upload)
                    .width(modal_w)
                    .height(38.0);
                if ui.add(upload).clicked() {
                    action = PrepShareAction::Upload;
                }
            });
            match share_problem {
                Some(problem) => hint(ui, &format!("Finish this in Settings, Sharing. {problem}")),
                None => hint(ui, link_note(share)),
            }
            ui.add_space(8.0);
        }
        section_label(ui, "ONE-CLICK LOCAL ACTIONS");
        ui.add_enabled_ui(!exporting, |ui| {
            let kind = if sharing { ButtonKind::Secondary } else { ButtonKind::Primary };
            let copy = Button::new(kind, "Compress & Copy Video")
                .icon(VectorIcon::Clipboard)
                .width(modal_w)
                .height(38.0);
            if ui.add(copy).clicked() {
                action = PrepShareAction::CompressAndCopy;
            }
        });
        ui.horizontal(|ui| {
            let w = (modal_w - 8.0) / 2.0;
            let reveal = Button::new(ButtonKind::Secondary, "Reveal in Explorer")
                .icon(VectorIcon::Folder)
                .width(w)
                .height(34.0);
            if ui.add_enabled(shareable.is_some(), reveal).clicked() {
                action = PrepShareAction::RevealInExplorer;
            }
            let web = Button::new(ButtonKind::Secondary, "Open Web Uploader")
                .icon(VectorIcon::ExternalLink)
                .width(w)
                .height(34.0);
            if ui.add(web).clicked() {
                action = PrepShareAction::OpenWebUploader;
            }
        });

        ui.add_space(2.0);
        match (job, status_msg) {
            (Some(job), _) => {
                if let Some(act) = show_job(ui, job) {
                    action = PrepShareAction::Job(act);
                }
            }
            (None, Some(msg)) => {
                ui.label(RichText::new(msg).size(12.0).color(ACCENT_AMBER));
            }
            (None, None) => hint(ui, "Copies the encoded MP4 to your clipboard, ready to paste."),
        }
            });
        action
    });
    if dismissed && action == PrepShareAction::None {
        action = PrepShareAction::Close;
    }
    action
}
