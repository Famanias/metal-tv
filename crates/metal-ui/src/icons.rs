use crate::theme::{ACCENT_AMBER, TEXT_PRIMARY};
use egui::{Color32, Pos2, Rect, Stroke, Ui};

/// Draws the minimalist aperture/shutter brand mark for Metal TV.
pub fn paint_brand_mark(ui: &mut Ui, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.42;

    p.circle_stroke(c, r, Stroke::new(2.0_f32, TEXT_PRIMARY));
    p.circle_filled(c, r * 0.28, ACCENT_AMBER);

    for i in 0..6 {
        let angle = (i as f32) * std::f32::consts::TAU / 6.0;
        let p1 = Pos2::new(c.x + angle.cos() * (r * 0.45), c.y + angle.sin() * (r * 0.45));
        let p2 = Pos2::new(c.x + angle.cos() * r, c.y + angle.sin() * r);
        p.line_segment([p1, p2], Stroke::new(1.5_f32, TEXT_PRIMARY));
    }

    resp
}

/// Draws a small colored status dot.
pub fn paint_status_dot(ui: &mut Ui, color: Color32, radius: f32) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(radius * 2.5, radius * 2.5), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

/// Draws a simple segmented audio level meter bar.
pub fn paint_level_meter(ui: &mut Ui, level_0_to_1: f32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    let segments = 24usize;
    let gap = 2.0f32;
    let seg_w = ((width - gap * (segments as f32 - 1.0)) / segments as f32).max(2.0);
    let lit = ((level_0_to_1.clamp(0.0, 1.0)) * segments as f32).round() as usize;

    for i in 0..segments {
        let x = rect.left() + i as f32 * (seg_w + gap);
        let seg_rect = Rect::from_min_size(Pos2::new(x, rect.top()), egui::vec2(seg_w, height));
        let color = if i < lit {
            if i >= segments - 4 {
                Color32::from_rgb(0xEF, 0x44, 0x44)
            } else if i >= segments - 9 {
                ACCENT_AMBER
            } else {
                Color32::from_rgb(0x22, 0xC5, 0x5E)
            }
        } else {
            Color32::from_rgb(0x22, 0x26, 0x2F)
        };
        painter.rect_filled(seg_rect, 1.5, color);
    }
}
