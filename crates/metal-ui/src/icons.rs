use crate::theme::{ACCENT_AMBER, BG_CONTROL, BORDER_SUBTLE, TEXT_PRIMARY, TEXT_SECONDARY};
use egui::{Color32, Pos2, Rect, Stroke, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorIcon {
    BackArrow,
    Close,
    Maximize,
    Minimize,
    SettingsGear,
    Grid,
    List,
    Folder,
    Filmstrip,
    Play,
    Pause,
    StepBack,
    StepForward,
    Loop,
    Speaker,
    SpeakerMuted,
    Mic,
    MicMuted,
    Trash,
    Clipboard,
    ExternalLink,
    Refresh,
    VideoCam,
    Sliders,
    Keyboard,
    HardDrive,
}

/// Draws the 6-blade aperture/shutter brand mark for Metal TV.
pub fn paint_brand_mark(ui: &mut Ui, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.42;

    p.circle_stroke(c, r, Stroke::new(1.8_f32, TEXT_PRIMARY));
    p.circle_filled(c, r * 0.28, ACCENT_AMBER);

    for i in 0..6 {
        let angle = (i as f32) * std::f32::consts::TAU / 6.0;
        let p1 = Pos2::new(c.x + angle.cos() * (r * 0.42), c.y + angle.sin() * (r * 0.42));
        let p2 = Pos2::new(
            c.x + (angle + 0.35).cos() * r,
            c.y + (angle + 0.35).sin() * r,
        );
        p.line_segment([p1, p2], Stroke::new(1.5_f32, TEXT_PRIMARY));
    }

    resp
}

/// Paints a crisp geometric vector icon inside `rect` with `color`.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: VectorIcon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.36;
    let stroke = Stroke::new(1.5_f32, color);

    match icon {
        VectorIcon::BackArrow => {
            painter.line_segment([Pos2::new(c.x - s, c.y), Pos2::new(c.x + s, c.y)], stroke);
            painter.line_segment(
                [Pos2::new(c.x - s, c.y), Pos2::new(c.x - s * 0.25, c.y - s * 0.7)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - s, c.y), Pos2::new(c.x - s * 0.25, c.y + s * 0.7)],
                stroke,
            );
        }
        VectorIcon::Close => {
            painter.line_segment(
                [Pos2::new(c.x - s * 0.75, c.y - s * 0.75), Pos2::new(c.x + s * 0.75, c.y + s * 0.75)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + s * 0.75, c.y - s * 0.75), Pos2::new(c.x - s * 0.75, c.y + s * 0.75)],
                stroke,
            );
        }
        VectorIcon::Maximize => {
            let r = Rect::from_center_size(c, egui::vec2(s * 1.5, s * 1.5));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
        }
        VectorIcon::Minimize => {
            painter.line_segment(
                [Pos2::new(c.x - s * 0.8, c.y), Pos2::new(c.x + s * 0.8, c.y)],
                stroke,
            );
        }
        VectorIcon::SettingsGear => {
            painter.circle_stroke(c, s * 0.65, stroke);
            painter.circle_filled(c, s * 0.24, color);
            for i in 0..6 {
                let a = (i as f32) * std::f32::consts::TAU / 6.0;
                let p1 = Pos2::new(c.x + a.cos() * (s * 0.65), c.y + a.sin() * (s * 0.65));
                let p2 = Pos2::new(c.x + a.cos() * (s * 1.05), c.y + a.sin() * (s * 1.05));
                painter.line_segment([p1, p2], stroke);
            }
        }
        VectorIcon::Grid => {
            let box_s = s * 0.72;
            let gap = s * 0.24;
            for dx in [-1.0_f32, 1.0] {
                for dy in [-1.0_f32, 1.0] {
                    let center = Pos2::new(c.x + dx * (box_s * 0.5 + gap * 0.5), c.y + dy * (box_s * 0.5 + gap * 0.5));
                    let r = Rect::from_center_size(center, egui::vec2(box_s, box_s));
                    painter.rect_stroke(r, 1.0, stroke, egui::StrokeKind::Inside);
                }
            }
        }
        VectorIcon::List => {
            for dy in [-0.65_f32, 0.0, 0.65] {
                let y = c.y + dy * s;
                painter.line_segment([Pos2::new(c.x - s, y), Pos2::new(c.x + s, y)], stroke);
            }
        }
        VectorIcon::Folder => {
            let r = Rect::from_center_size(Pos2::new(c.x, c.y + s * 0.12), egui::vec2(s * 1.8, s * 1.3));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(r.left(), r.top()), Pos2::new(r.left() + s * 0.7, r.top() - s * 0.35)],
                stroke,
            );
        }
        VectorIcon::Filmstrip | VectorIcon::VideoCam => {
            let r = Rect::from_center_size(c, egui::vec2(s * 1.9, s * 1.4));
            painter.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Inside);
            painter.line_segment([Pos2::new(r.left() + 4.0, r.top()), Pos2::new(r.left() + 4.0, r.bottom())], stroke);
            painter.line_segment([Pos2::new(r.right() - 4.0, r.top()), Pos2::new(r.right() - 4.0, r.bottom())], stroke);
        }
        VectorIcon::Play => {
            let pts = vec![
                Pos2::new(c.x - s * 0.6, c.y - s * 0.8),
                Pos2::new(c.x + s * 0.85, c.y),
                Pos2::new(c.x - s * 0.6, c.y + s * 0.8),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        VectorIcon::Pause => {
            let bar_w = s * 0.42;
            let bar_h = s * 1.5;
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(c.x - s * 0.42, c.y), egui::vec2(bar_w, bar_h)),
                1.0,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(c.x + s * 0.42, c.y), egui::vec2(bar_w, bar_h)),
                1.0,
                color,
            );
        }
        VectorIcon::StepBack => {
            painter.line_segment(
                [Pos2::new(c.x - s * 0.75, c.y - s * 0.75), Pos2::new(c.x - s * 0.75, c.y + s * 0.75)],
                Stroke::new(1.8_f32, color),
            );
            let pts = vec![
                Pos2::new(c.x + s * 0.75, c.y - s * 0.75),
                Pos2::new(c.x - s * 0.45, c.y),
                Pos2::new(c.x + s * 0.75, c.y + s * 0.75),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        VectorIcon::StepForward => {
            painter.line_segment(
                [Pos2::new(c.x + s * 0.75, c.y - s * 0.75), Pos2::new(c.x + s * 0.75, c.y + s * 0.75)],
                Stroke::new(1.8_f32, color),
            );
            let pts = vec![
                Pos2::new(c.x - s * 0.75, c.y - s * 0.75),
                Pos2::new(c.x + s * 0.45, c.y),
                Pos2::new(c.x - s * 0.75, c.y + s * 0.75),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        VectorIcon::Loop | VectorIcon::Refresh => {
            painter.circle_stroke(c, s * 0.75, stroke);
            painter.line_segment(
                [Pos2::new(c.x + s * 0.4, c.y - s * 0.8), Pos2::new(c.x + s * 0.85, c.y - s * 0.4)],
                stroke,
            );
        }
        VectorIcon::Speaker | VectorIcon::SpeakerMuted => {
            let pts = vec![
                Pos2::new(c.x - s * 0.85, c.y - s * 0.35),
                Pos2::new(c.x - s * 0.35, c.y - s * 0.35),
                Pos2::new(c.x + s * 0.2, c.y - s * 0.8),
                Pos2::new(c.x + s * 0.2, c.y + s * 0.8),
                Pos2::new(c.x - s * 0.35, c.y + s * 0.35),
                Pos2::new(c.x - s * 0.85, c.y + s * 0.35),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            if icon == VectorIcon::SpeakerMuted {
                painter.line_segment(
                    [Pos2::new(c.x + s * 0.4, c.y - s * 0.4), Pos2::new(c.x + s * 0.95, c.y + s * 0.4)],
                    stroke,
                );
                painter.line_segment(
                    [Pos2::new(c.x + s * 0.95, c.y - s * 0.4), Pos2::new(c.x + s * 0.4, c.y + s * 0.4)],
                    stroke,
                );
            } else {
                painter.line_segment(
                    [Pos2::new(c.x + s * 0.55, c.y - s * 0.4), Pos2::new(c.x + s * 0.55, c.y + s * 0.4)],
                    stroke,
                );
            }
        }
        VectorIcon::Mic | VectorIcon::MicMuted => {
            let cap = Rect::from_center_size(Pos2::new(c.x, c.y - s * 0.25), egui::vec2(s * 0.75, s * 1.15));
            painter.rect_stroke(cap, 3.0, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(c.x, c.y + s * 0.35), Pos2::new(c.x, c.y + s * 0.9)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - s * 0.45, c.y + s * 0.9), Pos2::new(c.x + s * 0.45, c.y + s * 0.9)],
                stroke,
            );
            if icon == VectorIcon::MicMuted {
                painter.line_segment(
                    [Pos2::new(c.x - s * 0.85, c.y - s * 0.85), Pos2::new(c.x + s * 0.85, c.y + s * 0.85)],
                    Stroke::new(1.8_f32, Color32::from_rgb(0xEF, 0x44, 0x44)),
                );
            }
        }
        VectorIcon::Trash => {
            let body = Rect::from_center_size(Pos2::new(c.x, c.y + s * 0.2), egui::vec2(s * 1.2, s * 1.35));
            painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(c.x - s * 0.85, c.y - s * 0.55), Pos2::new(c.x + s * 0.85, c.y - s * 0.55)],
                stroke,
            );
        }
        VectorIcon::Clipboard => {
            let body = Rect::from_center_size(Pos2::new(c.x, c.y + s * 0.1), egui::vec2(s * 1.3, s * 1.6));
            painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Inside);
            let clip = Rect::from_center_size(Pos2::new(c.x, c.y - s * 0.72), egui::vec2(s * 0.7, s * 0.35));
            painter.rect_filled(clip, 1.0, color);
        }
        VectorIcon::ExternalLink => {
            let r = Rect::from_center_size(Pos2::new(c.x - s * 0.12, c.y + s * 0.12), egui::vec2(s * 1.3, s * 1.3));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            painter.line_segment([c, Pos2::new(c.x + s * 0.85, c.y - s * 0.85)], stroke);
            painter.line_segment(
                [Pos2::new(c.x + s * 0.25, c.y - s * 0.85), Pos2::new(c.x + s * 0.85, c.y - s * 0.85)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + s * 0.85, c.y - s * 0.25), Pos2::new(c.x + s * 0.85, c.y - s * 0.85)],
                stroke,
            );
        }
        VectorIcon::Sliders => {
            for (dy, knob_x) in [(-0.55_f32, -0.3_f32), (0.0, 0.35), (0.55, -0.15)] {
                let y = c.y + dy * s;
                painter.line_segment([Pos2::new(c.x - s, y), Pos2::new(c.x + s, y)], stroke);
                painter.circle_filled(Pos2::new(c.x + knob_x * s, y), 2.2, color);
            }
        }
        VectorIcon::Keyboard | VectorIcon::HardDrive => {
            let r = Rect::from_center_size(c, egui::vec2(s * 1.9, s * 1.2));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            painter.line_segment([Pos2::new(c.x - s * 0.5, c.y + s * 0.2), Pos2::new(c.x + s * 0.5, c.y + s * 0.2)], stroke);
        }
    }
}

/// Renders a clean square icon button using vector strokes (zero missing-glyph tofu boxes).
pub fn icon_button(
    ui: &mut Ui,
    icon: VectorIcon,
    size: f32,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let bg = if active {
        ACCENT_AMBER
    } else if resp.hovered() {
        Color32::from_rgb(0x25, 0x29, 0x32)
    } else {
        BG_CONTROL
    };
    let fg = if active {
        Color32::from_rgb(0x0E, 0x0F, 0x12)
    } else if resp.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    ui.painter().rect_filled(rect, 6.0, bg);
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0_f32, if active { ACCENT_AMBER } else { BORDER_SUBTLE }),
        egui::StrokeKind::Inside,
    );
    paint_icon(ui.painter(), rect, icon, fg);
    if !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Draws a small colored status dot.
pub fn paint_status_dot(ui: &mut Ui, color: Color32, radius: f32) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(radius * 2.5, radius * 2.5), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

/// Draws a segmented audio level meter bar.
pub fn paint_level_meter(ui: &mut Ui, level_0_to_1: f32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    let segments = 24usize;
    let gap = 2.0_f32;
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
