use crate::icons::{ghost_icon_button, VectorIcon};
use crate::jobs::JobView;
use crate::share::{link_note, service_name};
use crate::theme::{ACCENT_AMBER, BG_CANVAS, BG_HOVER, BG_SURFACE, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::jobs::{show_job, JobAction};
use crate::views::viewer::{frame_shapes, output_label, size_estimate, TARGET_OPTIONS};
use crate::widgets::{
    fit_text, flush_left, hint, paint_focus, paint_image_contain, paint_image_cover, paint_text_left, poster_label,
    segmented, Button, ButtonKind,
};
use egui::{
    vec2, Align2, CornerRadius, FontId, Frame, Margin, Rect, RichText, Sense, TextureHandle,
    Ui, WidgetInfo, WidgetType,
};
use metal_core::edit::{Crop, FrameShape};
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

/// Left of the list, for the amber mark.
const MARK_W: f32 = 16.0;

/// One line of the list: the place, and how large a file it takes.
fn platform_line(ui: &mut Ui, platform: SharePlatform, height: f32, active: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, true, active, platform.label())
    });
    let lit = active || resp.hovered() || resp.has_focus();
    let color = if lit { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let name = fit_text(ui, platform.label(), FontId::proportional(19.0), color, rect.width() * 0.6);
    paint_text_left(ui, name, rect.left(), rect.center().y);
    let size = fit_text(ui, platform.sublabel(), FontId::proportional(13.0), TEXT_SECONDARY, 120.0);
    let left = rect.right() - size.size().x;
    paint_text_left(ui, size, left, rect.center().y);
    if active {
        let mark = Rect::from_center_size(rect.left_center() - vec2(MARK_W - 3.0, 0.0), vec2(4.0, height - 8.0));
        ui.painter().rect_filled(mark, 0.0, ACCENT_AMBER);
    }
    paint_focus(ui, &resp, rect.expand2(vec2(6.0, 0.0)));
    resp.clicked()
}

/// What the file will show, in the shape it gets.
fn preview(ui: &mut Ui, picture: Option<&TextureHandle>, frame: FrameShape, height: f32) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(area, 0.0, BG_SURFACE);
    let Some(picture) = picture else { return };
    if frame == FrameShape::Original {
        paint_image_cover(ui, picture, area, CornerRadius::ZERO);
        return;
    }
    if let FrameShape::Cropped(crop) = frame {
        let size = picture.size_vec2();
        let (x, y, w, h) = crop.area((size.x as u32, size.y as u32));
        let shown = vec2(size.x * w, size.y * h);
        let place = Rect::from_center_size(area.center(), shown * (area.width() / shown.x).min(area.height() / shown.y));
        let part = Rect::from_min_size(egui::pos2(x, y), vec2(w, h));
        ui.painter().image(picture.id(), place, part, egui::Color32::WHITE);
        return;
    }
    // Like the export: the whole picture, over itself enlarged. That's blurred there, dark here.
    let tall = Rect::from_center_size(area.center(), vec2(height * 9.0 / 16.0, height));
    paint_image_cover(ui, picture, tall, CornerRadius::ZERO);
    ui.painter().rect_filled(tall, 0.0, egui::Color32::from_black_alpha(170));
    paint_image_contain(ui, picture, tall, CornerRadius::ZERO);
}

/// The step before a clip leaves the app: a panel over the right side of the clip.
#[allow(clippy::too_many_arguments)]
pub fn show_prep_share_modal(
    ctx: &egui::Context,
    clip: &ClipMetadata,
    // The video as it plays, with everything hidden covered.
    picture: Option<&TextureHandle>,
    trimmed_secs: f64,
    encoder: EncoderKind,
    platform: &mut SharePlatform,
    target: &mut ExportTarget,
    frame: &mut FrameShape,
    // As made on the phone.
    crop: Option<Crop>,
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
    let screen = ctx.screen_rect();
    let width = (screen.width() * 0.42).clamp(400.0, 760.0);
    let margin = if screen.height() < 700.0 { 24.0 } else { 32.0 };
    let id = egui::Id::new("prep_share_modal");
    let shown = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).anchor(Align2::RIGHT_TOP, egui::Vec2::ZERO))
        .backdrop_color(egui::Color32::from_black_alpha(178))
        .frame(Frame::new().fill(BG_CANVAS).inner_margin(Margin {
            left: (margin - MARK_W) as i8,
            right: margin as i8,
            top: 32,
            bottom: 20,
        }))
        .show(ctx, |ui| {
            // Where the window's own X is, so closing is always in the same corner.
            let corner = Rect::from_center_size(screen.right_top() + vec2(-27.0, 24.0), vec2(28.0, 28.0));
            let mut x = ui.new_child(egui::UiBuilder::new().max_rect(corner));
            x.set_clip_rect(screen);
            let close = ghost_icon_button(&mut x, VectorIcon::Close, 28.0, TEXT_SECONDARY, BG_HOVER, "Close");

            ui.set_width(width - 2.0 * margin + MARK_W);
            ui.set_height(screen.height() - 52.0);
            let mut action = if close.clicked() { PrepShareAction::Close } else { PrepShareAction::None };
            let bottom = ui.max_rect().bottom();
            let inset = || Frame::new().inner_margin(Margin { left: MARK_W as i8, ..Margin::ZERO });
            inset().show(ui, |ui| poster_label(ui, "Share", 46.0));
            ui.add_space(8.0);
            // The picture gets what the rest leaves, or nothing if that's too little.
            let height_id = id.with("rest");
            let rest = ui.data(|d| d.get_temp::<f32>(height_id)).unwrap_or(500.0);
            let room = (bottom - ui.cursor().top() - rest - 14.0).min((ui.available_width() - MARK_W) * 9.0 / 16.0);
            if room >= 70.0 {
                inset().show(ui, |ui| preview(ui, picture, *frame, room));
                ui.add_space(6.0);
            }
            let list = egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| inset().show(ui, |ui| {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let line_h = if screen.height() < 700.0 { 28.0 } else { 33.0 };
                    for p in [
                        SharePlatform::Discord,
                        SharePlatform::TikTok,
                        SharePlatform::YouTube,
                        SharePlatform::X,
                        SharePlatform::Facebook,
                    ] {
                        if platform_line(ui, p, line_h, *platform == p) {
                            *platform = p;
                            *target = p.default_target();
                        }
                    }
                });
                options(ui, clip, trimmed_secs, encoder, target, frame, crop);
                ui.add_space(8.0);
                let picked = actions(ui, share, sharing, exporting, share_problem);
                if picked != PrepShareAction::None {
                    action = picked;
                }
                flush_left(ui, 12.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let reveal = Button::new(ButtonKind::Secondary, "Reveal in Explorer").icon(VectorIcon::Folder);
                    let reveal = ui.add_enabled(shareable.is_some(), reveal);
                    if reveal.clicked() {
                        action = PrepShareAction::RevealInExplorer;
                    }
                    if let Some(path) = shareable {
                        reveal.on_hover_text(path.to_string_lossy());
                    }
                    let site = format!("Open {}", platform.label());
                    let site = Button::new(ButtonKind::Secondary, &site).icon(VectorIcon::ExternalLink);
                    if ui.add(site).on_hover_text("Opens its upload page in your browser").clicked() {
                        action = PrepShareAction::OpenWebUploader;
                    }
                });
                if shareable.is_none() {
                    let text = "Something is hidden or muted, so make the file first";
                    ui.label(RichText::new(text).size(12.5).color(ACCENT_AMBER));
                }
                match (job, status_msg) {
                    (Some(job), _) => {
                        if let Some(act) = show_job(ui, job) {
                            action = PrepShareAction::Job(act);
                        }
                    }
                    (None, Some(msg)) => {
                        ui.label(RichText::new(msg).size(12.5).color(ACCENT_AMBER));
                    }
                    (None, None) => {}
                }
            }));
            let used = list.content_size.y;
            if (used - rest).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(height_id, used));
                ui.ctx().request_discard("the share panel changed its height");
            }
            action
        });
    let close = shown.should_close();
    match shown.inner {
        PrepShareAction::None if close => PrepShareAction::Close,
        action => action,
    }
}

fn options(
    ui: &mut Ui,
    clip: &ClipMetadata,
    trimmed_secs: f64,
    encoder: EncoderKind,
    target: &mut ExportTarget,
    frame: &mut FrameShape,
    crop: Option<Crop>,
) {
    ui.add_space(10.0);
    if let Some(shape) = segmented(ui, &frame_shapes(crop), Some(*frame)) {
        *frame = shape;
    }
    if let Some(size) = segmented(ui, &TARGET_OPTIONS, Some(*target)) {
        *target = size;
    }
    ui.add_space(4.0);
    let text = format!(
        "{}, {}, {trimmed_secs:.1} s",
        size_estimate(clip, trimmed_secs, *target),
        output_label(clip, *frame),
    );
    ui.label(RichText::new(text).color(TEXT_SECONDARY)).on_hover_text(encoder.display_name());
}

/// The main button, and what happens with the clip once it's clicked.
fn actions(
    ui: &mut Ui,
    share: &ShareConfig,
    sharing: bool,
    exporting: bool,
    share_problem: Option<&str>,
) -> PrepShareAction {
    let mut action = PrepShareAction::None;
    let width = ui.available_width();
    if sharing {
        ui.add_enabled_ui(!exporting && share_problem.is_none(), |ui| {
            let label = format!("Upload to {} & Copy Link", service_name(share.service));
            let upload = Button::new(ButtonKind::Primary, &label).width(width).height(38.0);
            if ui.add(upload).clicked() {
                action = PrepShareAction::Upload;
            }
        });
        match share_problem {
            Some(problem) => hint(ui, &format!("Finish this in Settings, Sharing. {problem}")),
            None => hint(ui, link_note(share)),
        }
    }
    ui.add_enabled_ui(!exporting, |ui| {
        let (kind, height) = match sharing {
            true => (ButtonKind::Secondary, 32.0),
            false => (ButtonKind::Primary, 38.0),
        };
        let make = Button::new(kind, "Make the file").width(width).height(height);
        if ui.add(make).clicked() {
            action = PrepShareAction::CompressAndCopy;
        }
    });
    if !sharing {
        hint(ui, "Then it's ready to paste. It stays on this PC until you upload it.");
    }
    action
}
