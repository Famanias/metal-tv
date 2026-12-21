use crate::icons::{icon_button, paint_icon, VectorIcon};
use crate::theme::{
    format_bytes, format_duration, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, BORDER_SUBTLE,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, TextureHandle, Ui};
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

pub fn show_library_toolbar(
    ui: &mut Ui,
    clips: &[ClipMetadata],
    filter: &mut LibraryFilterState,
    clips_dir_label: &str,
    used_bytes: u64,
    cap_gb: Option<u32>,
) -> LibraryAction {
    let mut action = LibraryAction::None;

    ui.horizontal(|ui| {
        ui.set_height(32.0);

        ui.add_sized(
            [210.0, 28.0],
            egui::TextEdit::singleline(&mut filter.search_query)
                .hint_text("Search clips or games..."),
        );

        ui.add_space(6.0);
        for (kind, label) in [
            (ClipTypeFilter::All, "All"),
            (ClipTypeFilter::Clips, "Clips"),
            (ClipTypeFilter::Sessions, "Sessions"),
        ] {
            let active = filter.clip_type == kind;
            let btn = egui::Button::new(
                RichText::new(label)
                    .size(12.0)
                    .color(if active { ACCENT_AMBER } else { TEXT_SECONDARY }),
            )
            .fill(if active { BG_SURFACE } else { BG_CONTROL })
            .stroke(Stroke::new(
                1.0_f32,
                if active { ACCENT_AMBER } else { BORDER_SUBTLE },
            ));
            if ui.add(btn).clicked() {
                filter.clip_type = kind;
            }
        }

        ui.add_space(6.0);
        let games: BTreeSet<&str> = clips.iter().map(|c| c.game.as_str()).collect();
        let current_game = filter.selected_game.as_deref().unwrap_or("All Games");
        egui::ComboBox::from_id_salt("game_filter_combo")
            .width(120.0)
            .selected_text(current_game)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(filter.selected_game.is_none(), "All Games")
                    .clicked()
                {
                    filter.selected_game = None;
                }
                for g in games {
                    let sel = filter.selected_game.as_deref() == Some(g);
                    if ui.selectable_label(sel, g).clicked() {
                        filter.selected_game = Some(g.to_string());
                    }
                }
            });

        // Right-aligned storage pill (fixed width) + grid/list toggle buttons
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let cap_bytes = cap_gb.map(|g| u64::from(g) * 1024 * 1024 * 1024);
            let storage_resp = Frame::new()
                .fill(BG_CONTROL)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.set_width(180.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let (fr, _) = ui.allocate_exact_size(
                                egui::vec2(12.0, 12.0),
                                egui::Sense::hover(),
                            );
                            paint_icon(ui.painter(), fr, VectorIcon::Folder, TEXT_SECONDARY);
                            ui.label(
                                RichText::new(clips_dir_label)
                                    .size(11.0)
                                    .color(TEXT_SECONDARY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format_bytes(used_bytes))
                                            .strong()
                                            .size(11.0)
                                            .color(TEXT_PRIMARY),
                                    );
                                },
                            );
                        });
                        if let Some(cap) = cap_bytes {
                            let frac = (used_bytes as f32 / cap.max(1) as f32).clamp(0.0, 1.0);
                            let (bar_rect, _) = ui.allocate_exact_size(
                                egui::vec2(180.0, 3.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(bar_rect, 1.5, BG_CANVAS);
                            let mut fill = bar_rect;
                            fill.set_width((bar_rect.width() * frac).max(4.0));
                            ui.painter().rect_filled(fill, 1.5, ACCENT_AMBER);
                        }
                    });
                })
                .response
                .interact(egui::Sense::click());
            if storage_resp.clicked() {
                action = LibraryAction::OpenStorageModal;
            }

            ui.add_space(6.0);
            if icon_button(ui, VectorIcon::List, 28.0, !filter.grid_mode, "List view").clicked() {
                filter.grid_mode = false;
            }
            if icon_button(ui, VectorIcon::Grid, 28.0, filter.grid_mode, "Grid view").clicked() {
                filter.grid_mode = true;
            }
        });
    });

    action
}

pub fn show_library_grid(
    ui: &mut Ui,
    ctx: &egui::Context,
    clips: &[&ClipMetadata],
    filter: &mut LibraryFilterState,
    thumbs: &mut HashMap<PathBuf, TextureHandle>,
) -> LibraryAction {
    let mut action = LibraryAction::None;

    egui::ScrollArea::vertical().show(ui, |ui| {
        if filter.grid_mode {
            let avail_w = ui.available_width().max(320.0);
            let cols = if avail_w >= 900.0 {
                3usize
            } else if avail_w >= 580.0 {
                2usize
            } else {
                1usize
            };
            let spacing = 14.0_f32;
            let card_w = ((avail_w - (cols as f32 - 1.0) * spacing) / cols as f32).floor();
            let thumb_h = (card_w * 9.0 / 16.0).round();

            egui::Grid::new("clip_library_grid")
                .num_columns(cols)
                .spacing([spacing, spacing])
                .show(ui, |ui| {
                    for (idx, clip) in clips.iter().enumerate() {
                        let is_selected =
                            filter.selected_clip_id.as_deref() == Some(clip.id.as_str());
                        let stroke = Stroke::new(
                            if is_selected { 1.5_f32 } else { 1.0_f32 },
                            if is_selected {
                                ACCENT_AMBER
                            } else {
                                BORDER_SUBTLE
                            },
                        );

                        let card = Frame::new()
                            .fill(BG_SURFACE)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(0))
                            .show(ui, |ui| {
                                ui.set_width(card_w);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    // 16:9 Thumbnail
                                    let (thumb_rect, thumb_resp) = ui.allocate_exact_size(
                                        egui::vec2(card_w, thumb_h),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().rect_filled(
                                        thumb_rect,
                                        CornerRadius {
                                            nw: 8,
                                            ne: 8,
                                            sw: 0,
                                            se: 0,
                                        },
                                        BG_CONTROL,
                                    );

                                    if let Some(tp) = &clip.thumbnail_path {
                                        if let Some(tex) = get_or_load_thumbnail(ctx, thumbs, tp) {
                                            ui.painter().image(
                                                tex.id(),
                                                thumb_rect,
                                                egui::Rect::from_min_max(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::pos2(1.0, 1.0),
                                                ),
                                                egui::Color32::WHITE,
                                            );
                                        }
                                    }

                                    // Top-left badge (CLIP / SESSION)
                                    let badge_label = if clip.is_full_recording {
                                        "SESSION"
                                    } else {
                                        "CLIP"
                                    };
                                    let badge_bg = if clip.is_full_recording {
                                        ACCENT_AMBER
                                    } else {
                                        egui::Color32::from_rgba_unmultiplied(0x12, 0x14, 0x19, 220)
                                    };
                                    let badge_fg = if clip.is_full_recording {
                                        BG_CANVAS
                                    } else {
                                        TEXT_PRIMARY
                                    };
                                    let badge_rect = egui::Rect::from_min_size(
                                        thumb_rect.min + egui::vec2(8.0, 8.0),
                                        egui::vec2(
                                            if clip.is_full_recording { 62.0 } else { 42.0 },
                                            20.0,
                                        ),
                                    );
                                    ui.painter().rect_filled(badge_rect, 4.0, badge_bg);
                                    ui.painter().text(
                                        badge_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        badge_label,
                                        egui::FontId::proportional(10.5),
                                        badge_fg,
                                    );

                                    // Bottom-right duration badge
                                    let dur_str = format_duration(clip.duration_secs);
                                    let dur_rect = egui::Rect::from_min_size(
                                        thumb_rect.max - egui::vec2(52.0, 26.0),
                                        egui::vec2(44.0, 18.0),
                                    );
                                    ui.painter().rect_filled(
                                        dur_rect,
                                        4.0,
                                        egui::Color32::from_rgba_unmultiplied(0x0E, 0x0F, 0x12, 220),
                                    );
                                    ui.painter().text(
                                        dur_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        dur_str,
                                        egui::FontId::monospace(11.0),
                                        TEXT_PRIMARY,
                                    );

                                    // Card footer below thumbnail (also clickable!)
                                    let footer_resp = Frame::new()
                                        .inner_margin(Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            ui.set_width(card_w - 24.0);
                                            ui.label(
                                                RichText::new(&clip.game)
                                                    .strong()
                                                    .size(13.5)
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} • {}",
                                                    format_bytes(clip.size_bytes),
                                                    clip.created_at.format("%b %d %H:%M")
                                                ))
                                                .size(11.5)
                                                .color(TEXT_SECONDARY),
                                            );
                                        })
                                        .response
                                        .interact(egui::Sense::click());

                                    thumb_resp.clicked() || footer_resp.clicked()
                                })
                                .inner
                            });

                        if card.inner {
                            filter.selected_clip_id = Some(clip.id.clone());
                            action = LibraryAction::OpenClip(clip.id.clone());
                        }

                        if (idx + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        } else {
            for clip in clips {
                let row = Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&clip.game).strong().color(TEXT_PRIMARY));
                            ui.label(RichText::new(&clip.title).color(TEXT_SECONDARY));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format_duration(clip.duration_secs))
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format_bytes(clip.size_bytes))
                                            .color(TEXT_MUTED),
                                    );
                                },
                            );
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if row.clicked() {
                    action = LibraryAction::OpenClip(clip.id.clone());
                }
            }
        }
    });

    action
}
