use crate::icons::{icon_button, paint_icon, VectorIcon};
use crate::theme::{
    format_bytes, format_duration, format_when, mono, semibold, ACCENT_AMBER, BG_CANVAS, BG_CONTROL,
    BG_HOVER, BG_SURFACE, BORDER_ACTIVE, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::widgets::{
    combo, fit_text, paint_image_cover, paint_text_left, secondary_button, segmented, CONTROL_H,
};
use egui::{
    vec2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, WidgetInfo, WidgetType,
};
use metal_core::library::FsLibraryStore;
use metal_core::models::ClipMetadata;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipTypeFilter {
    All,
    Clips,
    Sessions,
}

#[derive(Debug, Clone)]
pub struct LibraryFilterState {
    pub search_query: String,
    pub clip_type: ClipTypeFilter,
    pub selected_game: Option<String>,
    pub grid_mode: bool,
    pub selected_clip_id: Option<String>,
}

impl Default for LibraryFilterState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            clip_type: ClipTypeFilter::All,
            selected_game: None,
            grid_mode: true,
            selected_clip_id: None,
        }
    }
}

pub enum LibraryAction {
    None,
    OpenClip(String),
    OpenStorageModal,
}

/// Loads and caches local thumbnail JPEG/PNG files directly via `image::open` into `egui::TextureHandle`
/// so thumbnails always render crisply without `file://` URI failures.
pub fn get_or_load_thumbnail<'a>(
    ctx: &egui::Context,
    cache: &'a mut HashMap<PathBuf, TextureHandle>,
    path: &Path,
) -> Option<&'a TextureHandle> {
    if !cache.contains_key(path) {
        let img = image::open(path).ok()?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let handle = ctx.load_texture(
            path.to_string_lossy().into_owned(),
            color_img,
            egui::TextureOptions::LINEAR,
        );
        cache.insert(path.to_path_buf(), handle);
    }
    cache.get(path)
}

pub fn filter_clips<'a>(
    clips: &'a [ClipMetadata],
    filter: &LibraryFilterState,
) -> Vec<&'a ClipMetadata> {
    let q = filter.search_query.trim().to_ascii_lowercase();
    clips
        .iter()
        .filter(|c| match filter.clip_type {
            ClipTypeFilter::All => true,
            ClipTypeFilter::Clips => !c.is_full_recording,
            ClipTypeFilter::Sessions => c.is_full_recording,
        })
        .filter(|c| {
            filter
                .selected_game
                .as_deref()
                .is_none_or(|g| c.game.eq_ignore_ascii_case(g))
        })
        .filter(|c| {
            q.is_empty()
                || c.title.to_ascii_lowercase().contains(&q)
                || c.game.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

fn search_box(ui: &mut Ui, query: &mut String) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(240.0, CONTROL_H), Sense::hover());
    let id = ui.make_persistent_id("library_search");
    let focused = ui.memory(|m| m.has_focus(id));
    ui.painter().rect(
        rect,
        6.0,
        BG_CONTROL,
        Stroke::new(1.0_f32, if focused { ACCENT_AMBER } else { BORDER_SUBTLE }),
        StrokeKind::Inside,
    );
    let icon = Rect::from_center_size(rect.left_center() + vec2(17.0, 0.0), vec2(15.0, 15.0));
    paint_icon(ui.painter(), icon, VectorIcon::Search, TEXT_MUTED);

    let clear_w = if query.is_empty() { 8.0 } else { 28.0 };
    let field = Rect::from_min_max(
        rect.min + vec2(32.0, 0.0),
        rect.max - vec2(clear_w, 0.0),
    );
    // A child ui, so the field's own width never shifts the rest of the toolbar.
    ui.new_child(egui::UiBuilder::new().max_rect(field)).add_sized(
        field.size(),
        egui::TextEdit::singleline(query)
            .id(id)
            .frame(false)
            .margin(Margin::ZERO)
            .vertical_align(egui::Align::Center)
            .hint_text(RichText::new("Search clips or games...").color(TEXT_MUTED)),
    );
    if !query.is_empty() {
        let r = Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(20.0, 20.0));
        let clear = ui
            .interact(r, id.with("clear"), Sense::click())
            .on_hover_text("Clear search");
        let color = if clear.hovered() { TEXT_PRIMARY } else { TEXT_SECONDARY };
        paint_icon(ui.painter(), r.shrink(4.0), VectorIcon::Close, color);
        if clear.clicked() {
            query.clear();
        }
    }
}

/// Folder, space used and (when a cap is set) how full it is. Opens storage management.
fn storage_meter(
    ui: &mut Ui,
    folder: &str,
    used_bytes: u64,
    capped_bytes: u64,
    cap_gb: Option<u32>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(196.0, 34.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Manage storage"));
    let lit = resp.hovered() || resp.has_focus();
    ui.painter().rect(
        rect,
        6.0,
        if lit { BG_HOVER } else { BG_CONTROL },
        Stroke::new(1.0_f32, if resp.has_focus() { ACCENT_AMBER } else { BORDER_SUBTLE }),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(10.0, 0.0));
    let text_y = if cap_gb.is_some() { rect.top() + 13.0 } else { rect.center().y };

    let icon = Rect::from_center_size(egui::pos2(inner.left() + 7.0, text_y), vec2(14.0, 14.0));
    paint_icon(ui.painter(), icon, VectorIcon::Folder, TEXT_SECONDARY);
    let used = fit_text(ui, &format_bytes(used_bytes), mono(11.0), TEXT_PRIMARY, 80.0);
    let used_x = inner.right() - used.size().x;
    let label = fit_text(ui, folder, mono(11.0), TEXT_SECONDARY, used_x - inner.left() - 28.0);
    paint_text_left(ui, label, inner.left() + 20.0, text_y);
    paint_text_left(ui, used, used_x, text_y);

    if let Some(cap) = cap_gb {
        let cap_bytes = u64::from(cap.max(1)) * 1024 * 1024 * 1024;
        let frac = (capped_bytes as f64 / cap_bytes as f64).clamp(0.0, 1.0) as f32;
        let track = Rect::from_min_size(
            egui::pos2(inner.left(), rect.bottom() - 9.0),
            vec2(inner.width(), 3.0),
        );
        ui.painter().rect_filled(track, 1.5, BG_CANVAS);
        if capped_bytes > 0 {
            let fill = Rect::from_min_size(track.min, vec2((track.width() * frac).max(3.0), 3.0));
            ui.painter().rect_filled(fill, 1.5, ACCENT_AMBER);
        }
    }
    let tip = match cap_gb {
        Some(cap) => format!("{} of {cap} GB used. Manage storage", format_bytes(capped_bytes)),
        None => "Manage storage".to_owned(),
    };
    resp.on_hover_text(tip)
}

pub fn show_library_toolbar(
    ui: &mut Ui,
    clips: &[ClipMetadata],
    filter: &mut LibraryFilterState,
    clips_dir_label: &str,
    used_bytes: u64,
    capped_bytes: u64,
    cap_gb: Option<u32>,
) -> LibraryAction {
    let mut action = LibraryAction::None;

    ui.horizontal(|ui| {
        ui.set_height(34.0);
        search_box(ui, &mut filter.search_query);
        ui.add_space(4.0);
        let kinds = [
            (ClipTypeFilter::All, "All"),
            (ClipTypeFilter::Clips, "Clips"),
            (ClipTypeFilter::Sessions, "Sessions"),
        ];
        if let Some(kind) = segmented(ui, &kinds, Some(filter.clip_type)) {
            filter.clip_type = kind;
        }
        ui.add_space(4.0);

        let games: BTreeSet<&str> = clips.iter().map(|c| c.game.as_str()).collect();
        let current = filter.selected_game.as_deref().unwrap_or("All Games").to_owned();
        combo("game_filter_combo", 150.0, &current).show_ui(ui, |ui| {
            if ui
                .selectable_label(filter.selected_game.is_none(), "All Games")
                .clicked()
            {
                filter.selected_game = None;
            }
            for g in games {
                let selected = filter.selected_game.as_deref() == Some(g);
                if ui.selectable_label(selected, g).clicked() {
                    filter.selected_game = Some(g.to_string());
                }
            }
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if storage_meter(ui, clips_dir_label, used_bytes, capped_bytes, cap_gb).clicked() {
                action = LibraryAction::OpenStorageModal;
            }
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_button(ui, VectorIcon::List, CONTROL_H, !filter.grid_mode, "List view").clicked()
            {
                filter.grid_mode = false;
            }
            if icon_button(ui, VectorIcon::Grid, CONTROL_H, filter.grid_mode, "Grid view").clicked()
            {
                filter.grid_mode = true;
            }
        });
    });

    action
}

const CARD_GAP: f32 = 16.0;
const CARD_MIN_W: f32 = 380.0;
const CARD_FOOTER_H: f32 = 56.0;
const LIST_ROW_H: f32 = 60.0;

/// Text on a dark plate over a thumbnail, anchored by its left or right edge.
fn thumb_badge(ui: &Ui, text: &str, font: FontId, color: Color32, border: Color32, anchor: Pos2, right: bool) {
    let g = fit_text(ui, text, font, color, 120.0);
    let size = vec2(g.size().x + 14.0, 20.0);
    let min = if right { anchor - vec2(size.x, size.y) } else { anchor };
    let rect = Rect::from_min_size(min, size);
    ui.painter().rect(
        rect,
        4.0,
        Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 225),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    paint_text_left(ui, g, rect.left() + 7.0, rect.center().y);
}

fn card_border(resp: &egui::Response, selected: bool) -> Stroke {
    if selected || resp.has_focus() {
        Stroke::new(1.5_f32, ACCENT_AMBER)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, TEXT_MUTED)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    }
}

fn paint_thumbnail(
    ui: &Ui,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
    clip: &ClipMetadata,
    rect: Rect,
    radius: CornerRadius,
) {
    let tex = clip
        .thumbnail_path
        .as_ref()
        .and_then(|p| get_or_load_thumbnail(ui.ctx(), thumbs, p));
    if let Some(tex) = tex {
        paint_image_cover(ui, tex, rect, radius);
    } else {
        ui.painter().rect_filled(rect, radius, BG_CONTROL);
        let side = (rect.height() * 0.35).min(32.0);
        let icon = Rect::from_center_size(rect.center(), vec2(side, side));
        paint_icon(ui.painter(), icon, VectorIcon::Filmstrip, TEXT_MUTED);
    }
}

fn clip_card(
    ui: &mut Ui,
    clip: &ClipMetadata,
    width: f32,
    selected: bool,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> bool {
    let thumb_h = (width * 9.0 / 16.0).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, thumb_h + CARD_FOOTER_H), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {} clip", clip.game))
    });
    let fill = if resp.hovered() { BG_CONTROL } else { BG_SURFACE };
    ui.painter().rect_filled(rect, 8.0, fill);

    let thumb = Rect::from_min_size(rect.min, vec2(width, thumb_h));
    let top = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
    paint_thumbnail(ui, thumbs, clip, thumb, top);

    let (label, color, border) = if FsLibraryStore::is_export(&clip.file_path) {
        ("EXPORT", TEXT_SECONDARY, BORDER_ACTIVE)
    } else if clip.is_full_recording {
        ("SESSION", ACCENT_AMBER, ACCENT_AMBER)
    } else {
        ("CLIP", TEXT_PRIMARY, BORDER_ACTIVE)
    };
    thumb_badge(ui, label, semibold(10.5), color, border, thumb.min + vec2(10.0, 10.0), false);
    let duration = format_duration(clip.duration_secs);
    let corner = thumb.max - vec2(10.0, 10.0);
    thumb_badge(ui, &duration, mono(11.0), TEXT_PRIMARY, BORDER_ACTIVE, corner, true);

    let text_w = width - 24.0;
    let title = fit_text(ui, &clip.game, semibold(13.5), TEXT_PRIMARY, text_w);
    paint_text_left(ui, title, rect.left() + 12.0, thumb.bottom() + 19.0);
    let meta = format!(
        "{} • {}",
        format_bytes(clip.size_bytes),
        format_when(clip.created_at, chrono::Local::now())
    );
    let meta = fit_text(ui, &meta, mono(11.0), TEXT_SECONDARY, text_w);
    paint_text_left(ui, meta, rect.left() + 12.0, thumb.bottom() + 39.0);

    ui.painter()
        .rect_stroke(rect, 8.0, card_border(&resp, selected), StrokeKind::Inside);
    resp.clicked()
}

fn clip_row(
    ui: &mut Ui,
    clip: &ClipMetadata,
    selected: bool,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), LIST_ROW_H), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {} clip", clip.game))
    });
    let fill = if resp.hovered() { BG_CONTROL } else { BG_SURFACE };
    ui.painter().rect_filled(rect, 6.0, fill);

    let thumb = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(78.0, 44.0));
    paint_thumbnail(ui, thumbs, clip, thumb, CornerRadius::same(4));

    // Fixed right-hand columns, so values line up from row to row.
    let y = rect.center().y;
    let mut x = rect.right() - 16.0;
    for (text, col_w, color) in [
        (format_duration(clip.duration_secs), 64.0, TEXT_PRIMARY),
        (format_bytes(clip.size_bytes), 90.0, TEXT_SECONDARY),
        (format_when(clip.created_at, chrono::Local::now()), 150.0, TEXT_SECONDARY),
    ] {
        let g = fit_text(ui, &text, mono(11.5), color, col_w);
        let left = x - g.size().x;
        paint_text_left(ui, g, left, y);
        x -= col_w;
    }

    let left = thumb.right() + 14.0;
    let text_w = (x - left - 12.0).max(40.0);
    let game = fit_text(ui, &clip.game, semibold(13.5), TEXT_PRIMARY, text_w);
    paint_text_left(ui, game, left, y - 9.0);
    let kind = if FsLibraryStore::is_export(&clip.file_path) {
        "Export"
    } else if clip.is_full_recording {
        "Session"
    } else {
        "Clip"
    };
    let title = fit_text(
        ui,
        &format!("{kind} • {}", clip.title),
        FontId::proportional(12.0),
        TEXT_SECONDARY,
        text_w,
    );
    paint_text_left(ui, title, left, y + 10.0);

    ui.painter()
        .rect_stroke(rect, 6.0, card_border(&resp, selected), StrokeKind::Inside);
    resp.clicked()
}

fn show_no_matches(ui: &mut Ui, filter: &mut LibraryFilterState) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(24.0));
        ui.label(RichText::new("No clips match").font(semibold(18.0)).color(TEXT_PRIMARY));
        ui.label(
            RichText::new("Try a different search, type or game.").color(TEXT_SECONDARY),
        );
        ui.add_space(8.0);
        if secondary_button(ui, "Clear Filters").clicked() {
            filter.search_query.clear();
            filter.clip_type = ClipTypeFilter::All;
            filter.selected_game = None;
        }
    });
}

pub fn show_library_grid(
    ui: &mut Ui,
    clips: &[&ClipMetadata],
    filter: &mut LibraryFilterState,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> LibraryAction {
    if clips.is_empty() {
        show_no_matches(ui, filter);
        return LibraryAction::None;
    }

    let avail_w = ui.available_width();
    let (cols, row_h, gap) = if filter.grid_mode {
        let cols = (((avail_w + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).max(1);
        let card_w = grid_card_width(avail_w, cols);
        (cols, (card_w * 9.0 / 16.0).round() + CARD_FOOTER_H, CARD_GAP)
    } else {
        (1, LIST_ROW_H, 6.0)
    };

    let mut opened = None;
    ui.spacing_mut().item_spacing.y = gap;
    // Only rows on screen are laid out, so thumbnails load as they scroll into view.
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, row_h, clips.len().div_ceil(cols), |ui, rows| {
            ui.spacing_mut().item_spacing = vec2(CARD_GAP, gap);
            for row in rows {
                let start = row * cols;
                let end = (start + cols).min(clips.len());
                ui.horizontal(|ui| {
                    for clip in &clips[start..end] {
                        let selected = filter.selected_clip_id.as_deref() == Some(clip.id.as_str());
                        let clicked = if filter.grid_mode {
                            clip_card(ui, clip, grid_card_width(avail_w, cols), selected, thumbs)
                        } else {
                            clip_row(ui, clip, selected, thumbs)
                        };
                        if clicked {
                            opened = Some(clip.id.clone());
                        }
                    }
                });
            }
        });

    match opened {
        Some(id) => {
            filter.selected_clip_id = Some(id.clone());
            LibraryAction::OpenClip(id)
        }
        None => LibraryAction::None,
    }
}

fn grid_card_width(avail_w: f32, cols: usize) -> f32 {
    ((avail_w - (cols as f32 - 1.0) * CARD_GAP) / cols as f32).floor()
}
