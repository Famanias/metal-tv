use fontdue::{Font, FontSettings};
use std::path::Path;
use tiny_skia::{
    Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

pub const TOAST_WIDTH: u32 = 340;
pub const TOAST_HEIGHT: u32 = 72;

#[derive(Debug, Clone)]
pub struct ToastContent {
    pub title: String,
    pub subtitle: String,
    pub hotkey: String,
    /// Shows a red cross instead of the tick.
    pub failed: bool,
}

impl Default for ToastContent {
    fn default() -> Self {
        Self {
            title: "Clip Saved".to_string(),
            subtitle: "1:00 • VALORANT".to_string(),
            hotkey: "F8".to_string(),
            failed: false,
        }
    }
}

pub fn load_system_font(bold: bool) -> Option<Font> {
    let candidates: &[&str] = if bold {
        &[
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
        ]
    } else {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
            r"C:\Windows\Fonts\consola.ttf",
        ]
    };

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                return Some(font);
            }
        }
    }
    None
}

pub(crate) fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

pub(crate) fn draw_text(
    pixmap: &mut Pixmap,
    font: &Font,
    text: &str,
    size_px: f32,
    start_x: f32,
    baseline_y: f32,
    rgba: [u8; 4],
) -> f32 {
    let mut cursor_x = start_x;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();

    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, size_px);
        let gx = (cursor_x + metrics.xmin as f32).round() as i32;
        let gy = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;

        for row in 0..metrics.height {
            let py = gy + row as i32;
            if py < 0 || py >= ph {
                continue;
            }
            for col in 0..metrics.width {
                let px = gx + col as i32;
                if px < 0 || px >= pw {
                    continue;
                }
                let cov = bitmap[row * metrics.width + col] as f32 / 255.0;
                if cov <= 0.0 {
                    continue;
                }
                let src_a = (rgba[3] as f32 / 255.0) * cov;
                let idx = ((py * pw + px) * 4) as usize;
                // tiny-skia stores premultiplied RGBA
                let inv_a = 1.0 - src_a;
                let sr = (rgba[0] as f32) * src_a;
                let sg = (rgba[1] as f32) * src_a;
                let sb = (rgba[2] as f32) * src_a;
                data[idx] = (sr + data[idx] as f32 * inv_a).clamp(0.0, 255.0) as u8;
                data[idx + 1] = (sg + data[idx + 1] as f32 * inv_a).clamp(0.0, 255.0) as u8;
                data[idx + 2] = (sb + data[idx + 2] as f32 * inv_a).clamp(0.0, 255.0) as u8;
                data[idx + 3] =
                    ((src_a * 255.0) + data[idx + 3] as f32 * inv_a).clamp(0.0, 255.0) as u8;
            }
        }
        cursor_x += metrics.advance_width;
    }
    cursor_x - start_x
}

pub(crate) fn text_width(font: &Font, text: &str, size_px: f32) -> f32 {
    text.chars()
        .map(|ch| font.metrics(ch, size_px).advance_width)
        .sum()
}

/// Drops characters the font can't draw (they'd show as boxes) and shortens with `…` to fit.
pub fn fit_text(font: &Font, text: &str, size_px: f32, max_width: f32) -> String {
    let drawable: String = text
        .chars()
        .filter(|&ch| ch.is_whitespace() || font.lookup_glyph_index(ch) != 0)
        .collect();
    let clean = drawable.split_whitespace().collect::<Vec<_>>().join(" ");
    if text_width(font, &clean, size_px) <= max_width {
        return clean;
    }
    let room = max_width - text_width(font, "…", size_px);
    let mut width = 0.0;
    let kept: String = clean
        .chars()
        .take_while(|&ch| {
            width += font.metrics(ch, size_px).advance_width;
            width <= room
        })
        .collect();
    format!("{}…", kept.trim_end())
}

/// Renders the corner toast into a premultiplied RGBA `Pixmap` (340x72).
pub fn render_toast(content: &ToastContent) -> Pixmap {
    let mut pixmap = Pixmap::new(TOAST_WIDTH, TOAST_HEIGHT).expect("valid pixmap size");

    let w = TOAST_WIDTH as f32;
    let h = TOAST_HEIGHT as f32;

    // Outer card background (#111318)
    if let Some(bg_path) = rounded_rect_path(1.0, 1.0, w - 2.0, h - 2.0, 10.0) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0x11, 0x13, 0x18, 0xF2));
        paint.anti_alias = true;
        pixmap.fill_path(&bg_path, &paint, FillRule::Winding, Transform::identity(), None);

        // 1px border (#262A33)
        let mut border = Paint::default();
        border.set_color(Color::from_rgba8(0x26, 0x2A, 0x33, 0xFF));
        border.anti_alias = true;
        let stroke = Stroke {
            width: 1.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&bg_path, &border, &stroke, Transform::identity(), None);
    }

    // Left amber accent strip (#F59E0B)
    if let Some(bar_path) = rounded_rect_path(2.0, 4.0, 4.0, h - 8.0, 2.0) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0xF5, 0x9E, 0x0B, 0xFF));
        paint.anti_alias = true;
        pixmap.fill_path(&bar_path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    // Icon tile (#1A1D24 with #2A2F3A border)
    if let Some(tile) = rounded_rect_path(16.0, 14.0, 44.0, 44.0, 8.0) {
        let mut fill = Paint::default();
        fill.set_color(Color::from_rgba8(0x1A, 0x1D, 0x24, 0xFF));
        fill.anti_alias = true;
        pixmap.fill_path(&tile, &fill, FillRule::Winding, Transform::identity(), None);

        let mut stroke_paint = Paint::default();
        stroke_paint.set_color(Color::from_rgba8(0x2A, 0x2F, 0x3A, 0xFF));
        stroke_paint.anti_alias = true;
        pixmap.stroke_path(
            &tile,
            &stroke_paint,
            &Stroke {
                width: 1.0,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
    }

    // 6-blade aperture icon inside tile
    let cx = 38.0f32;
    let cy = 36.0f32;
    let r_outer = 11.5f32;
    let r_inner = 4.8f32;
    if let Some(ring) = PathBuilder::from_circle(cx, cy, r_outer) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0x93, 0x9B, 0xA8, 0xFF));
        paint.anti_alias = true;
        pixmap.stroke_path(
            &ring,
            &paint,
            &Stroke {
                width: 2.0,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
    }
    for i in 0..6 {
        let a = (i as f32) * std::f32::consts::TAU / 6.0;
        let mut pb = PathBuilder::new();
        pb.move_to(cx + a.cos() * r_inner, cy + a.sin() * r_inner);
        pb.line_to(cx + (a + 0.42).cos() * r_outer, cy + (a + 0.42).sin() * r_outer);
        if let Some(blade) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(0x93, 0x9B, 0xA8, 0xFF));
            paint.anti_alias = true;
            pixmap.stroke_path(
                &blade,
                &paint,
                &Stroke {
                    width: 1.8,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
    }

    // Outcome dot on bottom-right of icon: amber tick, or red cross if it failed
    if let Some(dot) = PathBuilder::from_circle(48.0, 46.0, 6.5) {
        let mut paint = Paint::default();
        paint.set_color(if content.failed {
            Color::from_rgba8(0xEF, 0x44, 0x44, 0xFF)
        } else {
            Color::from_rgba8(0xF5, 0x9E, 0x0B, 0xFF)
        });
        paint.anti_alias = true;
        pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);

        let mut pb = PathBuilder::new();
        if content.failed {
            pb.move_to(45.6, 43.6);
            pb.line_to(50.4, 48.4);
            pb.move_to(50.4, 43.6);
            pb.line_to(45.6, 48.4);
        } else {
            pb.move_to(45.0, 46.2);
            pb.line_to(47.2, 48.4);
            pb.line_to(51.2, 43.8);
        }
        if let Some(check) = pb.finish() {
            let mut cp = Paint::default();
            cp.set_color(Color::from_rgba8(0x0E, 0x0F, 0x12, 0xFF));
            cp.anti_alias = true;
            pixmap.stroke_path(
                &check,
                &cp,
                &Stroke {
                    width: 1.8,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
    }

    // Hotkey badge on right
    let reg_font = load_system_font(false);
    let hotkey = reg_font
        .as_ref()
        .map_or_else(String::new, |f| fit_text(f, &content.hotkey, 11.5, 78.0));
    let hotkey_w = reg_font
        .as_ref()
        .map_or(0.0, |f| text_width(f, &hotkey, 11.5));
    let badge_w = if content.hotkey.is_empty() { 0.0 } else { (hotkey_w + 18.0).max(34.0) };
    let badge_x = w - badge_w - 14.0;
    if let Some(badge) = rounded_rect_path(badge_x, 23.0, badge_w, 26.0, 6.0).filter(|_| badge_w > 0.0) {
        let mut fill = Paint::default();
        fill.set_color(Color::from_rgba8(0x1A, 0x1D, 0x24, 0xFF));
        fill.anti_alias = true;
        pixmap.fill_path(&badge, &fill, FillRule::Winding, Transform::identity(), None);

        let mut border = Paint::default();
        border.set_color(Color::from_rgba8(0x2E, 0x34, 0x40, 0xFF));
        border.anti_alias = true;
        pixmap.stroke_path(
            &badge,
            &border,
            &Stroke {
                width: 1.0,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
    }

    // Text rendering
    let text_room = badge_x - 72.0 - 10.0;
    if let Some(bold_font) = load_system_font(true) {
        draw_text(
            &mut pixmap,
            &bold_font,
            &fit_text(&bold_font, &content.title, 15.5, text_room),
            15.5,
            72.0,
            32.0,
            [0xF1, 0xF3, 0xF5, 0xFF],
        );
    }
    if let Some(reg_font) = reg_font {
        draw_text(
            &mut pixmap,
            &reg_font,
            &fit_text(&reg_font, &content.subtitle, 12.0, text_room),
            12.0,
            72.0,
            51.0,
            [0x93, 0x9B, 0xA8, 0xFF],
        );
        draw_text(
            &mut pixmap,
            &reg_font,
            &hotkey,
            11.5,
            badge_x + (badge_w - hotkey_w) * 0.5,
            40.0,
            [0x93, 0x9B, 0xA8, 0xFF],
        );
    } else if let Some(rect) = Rect::from_xywh(72.0, 24.0, 120.0, 10.0) {
        // Fallback bar if no system fonts exist
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0xF1, 0xF3, 0xF5, 0xFF));
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }

    pixmap
}

/// Converts premultiplied RGBA `Pixmap` to premultiplied BGRA bytes for Win32 `UpdateLayeredWindow`.
pub fn pixmap_to_premul_bgra(pixmap: &Pixmap) -> Vec<u8> {
    let src = pixmap.data();
    let mut out = vec![0u8; src.len()];
    for (s, d) in src.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        d[0] = s[2]; // B
        d[1] = s[1]; // G
        d[2] = s[0]; // R
        d[3] = s[3]; // A
    }
    out
}

pub fn save_toast_png(pixmap: &Pixmap, path: &Path) -> Result<(), image::ImageError> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Un-premultiply RGBA for standard PNG output
    let src = pixmap.data();
    let mut rgba = vec![0u8; src.len()];
    for (s, d) in src.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        let a = s[3];
        if a == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            d.copy_from_slice(s);
        } else {
            let af = a as f32 / 255.0;
            d[0] = (s[0] as f32 / af).clamp(0.0, 255.0) as u8;
            d[1] = (s[1] as f32 / af).clamp(0.0, 255.0) as u8;
            d[2] = (s[2] as f32 / af).clamp(0.0, 255.0) as u8;
            d[3] = a;
        }
    }
    image::save_buffer(
        path,
        &rgba,
        pixmap.width(),
        pixmap.height(),
        image::ColorType::Rgba8,
    )
}
