use crate::theme::{format_duration, mono, semibold, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::library::get_or_load_thumbnail;
use crate::widgets::{fit_text, modal, paint_image_cover, paint_text_left, secondary_button};
use crate::theme::BG_HOVER;
use egui::{vec2, Align, CornerRadius, FontId, Layout, Rect, RichText, Sense, TextureHandle};
use metal_core::models::ClipMetadata;
use std::collections::HashMap;
use std::path::PathBuf;

pub enum AddClipAction {
    None,
    Close,
    Add(String),
}

/// Lists the library's clips, this game's first, to join one onto the edit.
pub fn show_add_clip_modal(
    ctx: &egui::Context,
    game: &str,
    clips: &[ClipMetadata],
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> AddClipAction {
    const WIDTH: f32 = 460.0;
    const ROW_H: f32 = 52.0;
    let mut sorted: Vec<&ClipMetadata> = clips.iter().filter(|c| c.duration_secs > 0.0).collect();
    sorted.sort_by_key(|c| c.game != game);

    let (mut action, dismissed) = modal(ctx, "add_clip_modal", WIDTH, |ui| {
        let mut action = AddClipAction::None;
        ui.label(RichText::new("Add a clip").font(semibold(18.0)).color(TEXT_PRIMARY));
        ui.label(RichText::new("It goes after the selected part.").color(TEXT_SECONDARY));
        ui.add_space(6.0);
        let list_h = (ctx.screen_rect().height() - 200.0).clamp(ROW_H * 3.0, ROW_H * 6.5);
        let list = egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, true]);
        list.show_rows(ui, ROW_H, sorted.len(), |ui, rows| {
            let row_w = (ui.available_width() - 12.0).max(180.0);
            for clip in &sorted[rows] {
                let (r, resp) = ui.allocate_exact_size(vec2(row_w, ROW_H), Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &clip.title)
                });
                if resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 6.0, BG_HOVER);
                }
                let picture = Rect::from_min_size(r.min + vec2(6.0, 5.0), vec2(75.0, 42.0));
                if let Some(path) = &clip.thumbnail_path {
                    if let Some(tex) = get_or_load_thumbnail(ctx, thumbs, path) {
                        paint_image_cover(ui, tex, picture, CornerRadius::same(4));
                    }
                }
                let x = picture.right() + 12.0;
                let room = r.right() - x - 70.0;
                let body = FontId::proportional(13.0);
                let title = fit_text(ui, &clip.title, body, TEXT_PRIMARY, room);
                paint_text_left(ui, title, x, r.center().y - 9.0);
                let small = FontId::proportional(11.5);
                let game = fit_text(ui, &clip.game, small, TEXT_MUTED, room);
                paint_text_left(ui, game, x, r.center().y + 9.0);
                let length = format_duration(clip.duration_secs);
                let g = fit_text(ui, &length, mono(11.5), TEXT_SECONDARY, 60.0);
                let left = r.right() - 8.0 - g.size().x;
                paint_text_left(ui, g, left, r.center().y);
                if resp.clicked() {
                    action = AddClipAction::Add(clip.id.clone());
                }
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if secondary_button(ui, "Cancel").clicked() {
                action = AddClipAction::Close;
            }
        });
        action
    });
    if dismissed && matches!(action, AddClipAction::None) {
        action = AddClipAction::Close;
    }
    action
}
