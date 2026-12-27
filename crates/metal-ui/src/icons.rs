use crate::theme::{
    ACCENT_AMBER, ACCENT_TINT, BG_CONTROL, BG_HOVER, BORDER_SUBTLE, STATUS_DANGER, STATUS_LIVE,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Color32, ColorImage, Pos2, Rect, Stroke, TextureFilter, TextureHandle, TextureOptions, Ui,
};
use metal_core::brand::ICON_PNG;
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorIcon {
    BackArrow,
    Close,
    Maximize,
    Restore,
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
    Pencil,
    ExternalLink,
    Refresh,
    VideoCam,
    Webcam,
    Sliders,
    Keyboard,
    HardDrive,
    Search,
    ChevronDown,
    Star,
    StarFilled,
    Upload,
    Scissors,
    EyeOff,
    Undo,
    MoveLeft,
    MoveRight,
    Plus,
    Picture,
    Clock,
    Warning,
}

/// The app's icon.
pub fn paint_brand_mark(ui: &mut Ui, size: f32) -> egui::Response {
    let id = egui::Id::new("brand_mark");
    let texture = ui.data(|d| d.get_temp::<TextureHandle>(id)).or_else(|| {
        let picture = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
        let size = [picture.width() as usize, picture.height() as usize];
        let picture = ColorImage::from_rgba_unmultiplied(size, &picture);
        let smooth = TextureOptions {
            mipmap_mode: Some(TextureFilter::Linear),
            ..TextureOptions::LINEAR
        };
        let texture = ui.ctx().load_texture("brand_mark", picture, smooth);
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        Some(texture)
    });
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if let Some(texture) = texture {
        egui::Image::new(&texture).paint_at(ui, rect);
    }
    resp
}

/// Paints a line icon inside `rect`. Every icon is authored on one 24-unit grid with one stroke
/// weight, so mixed icons sit together evenly at any size.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: VectorIcon, color: Color32) {
    let unit = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - egui::vec2(12.0, 12.0) * unit;
    let stroke = Stroke::new((2.0 * unit).max(1.35), color);
    let at = |x: f32, y: f32| Pos2::new(origin.x + x * unit, origin.y + y * unit);
    let path = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let closed = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::closed_line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let solid = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::convex_polygon(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            color,
            Stroke::NONE,
        ));
    };
    let boxed = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        painter.rect_stroke(
            Rect::from_min_max(at(x0, y0), at(x1, y1)),
            r * unit,
            stroke,
            egui::StrokeKind::Middle,
        );
    };
    let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| {
        let pts: Vec<(f32, f32)> = (0..=20)
            .map(|i| from + (to - from) * i as f32 / 20.0)
            .map(|a| (cx + r * a.cos(), cy + r * a.sin()))
            .collect();
        path(&pts);
    };
    let dot = |x: f32, y: f32, r: f32| {
        painter.circle_filled(at(x, y), r * unit, color);
    };

    match icon {
        VectorIcon::BackArrow => {
            path(&[(20.0, 12.0), (4.0, 12.0)]);
            path(&[(11.0, 5.0), (4.0, 12.0), (11.0, 19.0)]);
        }
        VectorIcon::Close => {
            path(&[(5.0, 5.0), (19.0, 19.0)]);
            path(&[(19.0, 5.0), (5.0, 19.0)]);
        }
        VectorIcon::Maximize => boxed(5.0, 5.0, 19.0, 19.0, 1.5),
        VectorIcon::Restore => {
            boxed(4.0, 8.0, 16.0, 20.0, 1.5);
            path(&[(8.0, 8.0), (8.0, 4.0), (20.0, 4.0), (20.0, 16.0), (16.0, 16.0)]);
        }
        VectorIcon::Minimize => path(&[(5.0, 12.0), (19.0, 12.0)]),
        VectorIcon::SettingsGear => {
            // Eight teeth: alternate between two radii around the hub.
            let pts: Vec<(f32, f32)> = (0..32)
                .map(|i| {
                    let r = if (i / 2) % 2 == 0 { 10.4 } else { 7.6 };
                    let a = (i as f32 + 0.5) * TAU / 32.0 - TAU / 32.0;
                    (12.0 + r * a.cos(), 12.0 + r * a.sin())
                })
                .collect();
            closed(&pts);
            painter.circle_stroke(at(12.0, 12.0), 3.2 * unit, stroke);
        }
        VectorIcon::Grid => {
            for (x, y) in [(3.5, 3.5), (13.5, 3.5), (3.5, 13.5), (13.5, 13.5)] {
                boxed(x, y, x + 7.0, y + 7.0, 1.0);
            }
        }
        VectorIcon::List => {
            for y in [6.0, 12.0, 18.0] {
                dot(4.0, y, 1.4);
                path(&[(9.0, y), (21.0, y)]);
            }
        }
        VectorIcon::Folder => closed(&[
            (3.0, 5.0),
            (9.0, 5.0),
            (11.5, 8.0),
            (21.0, 8.0),
            (21.0, 19.5),
            (3.0, 19.5),
        ]),
        VectorIcon::Filmstrip => {
            boxed(3.0, 4.0, 21.0, 20.0, 2.0);
            path(&[(7.5, 4.0), (7.5, 20.0)]);
            path(&[(16.5, 4.0), (16.5, 20.0)]);
            for y in [9.3, 14.7] {
                path(&[(3.0, y), (7.5, y)]);
                path(&[(16.5, y), (21.0, y)]);
            }
        }
        VectorIcon::VideoCam => {
            boxed(2.5, 6.0, 15.5, 18.0, 2.0);
            closed(&[(15.5, 11.0), (21.5, 7.5), (21.5, 16.5), (15.5, 13.0)]);
        }
        // A lens on a stand, unlike `VideoCam`, which stands for recording.
        VectorIcon::Webcam => {
            painter.circle_stroke(at(12.0, 9.5), 7.0 * unit, stroke);
            painter.circle_stroke(at(12.0, 9.5), 2.5 * unit, stroke);
            path(&[(12.0, 16.5), (12.0, 21.0)]);
            path(&[(7.0, 21.0), (17.0, 21.0)]);
        }
        VectorIcon::Play => solid(&[(7.0, 4.0), (20.0, 12.0), (7.0, 20.0)]),
        VectorIcon::Pause => {
            solid(&[(6.0, 4.5), (10.0, 4.5), (10.0, 19.5), (6.0, 19.5)]);
            solid(&[(14.0, 4.5), (18.0, 4.5), (18.0, 19.5), (14.0, 19.5)]);
        }
        VectorIcon::StepBack => {
            path(&[(5.5, 5.0), (5.5, 19.0)]);
            solid(&[(19.0, 5.0), (19.0, 19.0), (8.5, 12.0)]);
        }
        VectorIcon::StepForward => {
            path(&[(18.5, 5.0), (18.5, 19.0)]);
            solid(&[(5.0, 5.0), (15.5, 12.0), (5.0, 19.0)]);
        }
        VectorIcon::Loop => {
            path(&[(3.5, 11.5), (3.5, 7.0), (20.5, 7.0)]);
            path(&[(17.0, 3.5), (20.5, 7.0), (17.0, 10.5)]);
            path(&[(20.5, 12.5), (20.5, 17.0), (3.5, 17.0)]);
            path(&[(7.0, 13.5), (3.5, 17.0), (7.0, 20.5)]);
        }
        VectorIcon::Refresh => {
            arc(12.0, 12.0, 8.5, 0.0, 1.75 * PI);
            path(&[(19.5, 2.0), (19.5, 6.8), (14.7, 6.8)]);
        }
        VectorIcon::Speaker | VectorIcon::SpeakerMuted => {
            closed(&[
                (3.0, 9.0),
                (6.5, 9.0),
                (11.5, 4.5),
                (11.5, 19.5),
                (6.5, 15.0),
                (3.0, 15.0),
            ]);
            if icon == VectorIcon::SpeakerMuted {
                path(&[(16.0, 9.0), (22.0, 15.0)]);
                path(&[(22.0, 9.0), (16.0, 15.0)]);
            } else {
                arc(11.5, 12.0, 4.6, -0.27 * PI, 0.27 * PI);
                arc(11.5, 12.0, 9.0, -0.27 * PI, 0.27 * PI);
            }
        }
        VectorIcon::Mic | VectorIcon::MicMuted => {
            boxed(9.0, 2.5, 15.0, 14.0, 3.0);
            arc(12.0, 11.0, 7.0, 0.0, PI);
            path(&[(12.0, 18.0), (12.0, 21.5)]);
            if icon == VectorIcon::MicMuted {
                painter.line_segment(
                    [at(3.0, 3.0), at(21.0, 21.0)],
                    Stroke::new(stroke.width, STATUS_DANGER),
                );
            }
        }
        VectorIcon::Trash => {
            path(&[(3.5, 6.5), (20.5, 6.5)]);
            path(&[(8.5, 6.5), (8.5, 3.0), (15.5, 3.0), (15.5, 6.5)]);
            path(&[(5.5, 6.5), (6.5, 21.0), (17.5, 21.0), (18.5, 6.5)]);
            path(&[(10.0, 11.0), (10.0, 16.5)]);
            path(&[(14.0, 11.0), (14.0, 16.5)]);
        }
        VectorIcon::Clipboard => {
            boxed(5.0, 4.5, 19.0, 21.0, 2.0);
            solid(&[(8.5, 2.5), (15.5, 2.5), (15.5, 7.0), (8.5, 7.0)]);
        }
        VectorIcon::Pencil => {
            path(&[(3.5, 20.5), (4.5, 15.5), (16.0, 4.0), (20.0, 8.0), (8.5, 19.5), (3.5, 20.5)]);
            path(&[(13.0, 7.0), (17.0, 11.0)]);
        }
        VectorIcon::ExternalLink => {
            path(&[(11.0, 5.0), (4.0, 5.0), (4.0, 20.0), (19.0, 20.0), (19.0, 13.0)]);
            path(&[(11.0, 13.0), (20.5, 3.5)]);
            path(&[(14.5, 3.5), (20.5, 3.5), (20.5, 9.5)]);
        }
        VectorIcon::Sliders => {
            for (y, knob) in [(6.0, 9.0), (12.0, 16.0), (18.0, 7.0)] {
                path(&[(3.0, y), (21.0, y)]);
                dot(knob, y, 2.8);
            }
        }
        VectorIcon::Keyboard => {
            boxed(2.0, 5.5, 22.0, 18.5, 2.0);
            for x in [6.0, 10.0, 14.0, 18.0] {
                dot(x, 10.0, 1.2);
            }
            path(&[(7.5, 14.5), (16.5, 14.5)]);
        }
        VectorIcon::HardDrive => {
            closed(&[
                (6.0, 5.0),
                (18.0, 5.0),
                (22.0, 13.0),
                (22.0, 19.0),
                (2.0, 19.0),
                (2.0, 13.0),
            ]);
            path(&[(2.0, 13.0), (22.0, 13.0)]);
            dot(17.5, 16.0, 1.3);
        }
        VectorIcon::Clock => {
            painter.circle_stroke(at(12.0, 12.0), 9.0 * unit, stroke);
            path(&[(12.0, 6.5), (12.0, 12.0), (16.0, 14.0)]);
        }
        VectorIcon::Warning => {
            closed(&[(12.0, 3.0), (22.0, 20.5), (2.0, 20.5)]);
            path(&[(12.0, 9.5), (12.0, 14.0)]);
            dot(12.0, 17.2, 1.3);
        }
        VectorIcon::Search => {
            painter.circle_stroke(at(10.5, 10.5), 6.5 * unit, stroke);
            path(&[(15.5, 15.5), (21.0, 21.0)]);
        }
        VectorIcon::ChevronDown => path(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        VectorIcon::Star | VectorIcon::StarFilled => {
            let corner = |i: usize| {
                let r = if i % 2 == 0 { 9.5 } else { 4.2 };
                let a = i as f32 * TAU / 10.0 - PI / 2.0;
                (12.0 + r * a.cos(), 12.6 + r * a.sin())
            };
            let points: Vec<(f32, f32)> = (0..10).map(corner).collect();
            if icon == VectorIcon::StarFilled {
                // A star isn't convex, so it's filled as a fan of triangles.
                let mut fan = egui::Mesh::default();
                fan.colored_vertex(at(12.0, 12.6), color);
                for (i, &(x, y)) in (0u32..).zip(&points) {
                    fan.colored_vertex(at(x, y), color);
                    fan.add_triangle(0, i + 1, (i + 1) % 10 + 1);
                }
                painter.add(fan);
            }
            closed(&points);
        }
        VectorIcon::Upload => {
            path(&[(12.0, 16.0), (12.0, 4.0)]);
            path(&[(7.0, 9.0), (12.0, 4.0), (17.0, 9.0)]);
            path(&[(4.0, 15.0), (4.0, 20.0), (20.0, 20.0), (20.0, 15.0)]);
        }
        VectorIcon::Scissors => {
            for x in [6.0, 18.0] {
                painter.circle_stroke(at(x, 18.0), 3.0 * unit, stroke);
            }
            path(&[(8.0, 15.7), (17.0, 3.5)]);
            path(&[(16.0, 15.7), (7.0, 3.5)]);
        }
        VectorIcon::EyeOff => {
            path(&[(2.0, 12.0), (6.0, 7.5), (12.0, 5.5), (18.0, 7.5), (22.0, 12.0)]);
            path(&[(2.0, 12.0), (6.0, 16.5), (12.0, 18.5), (18.0, 16.5), (22.0, 12.0)]);
            painter.circle_stroke(at(12.0, 12.0), 3.0 * unit, stroke);
            path(&[(4.0, 3.0), (20.0, 21.0)]);
        }
        VectorIcon::Picture => {
            boxed(3.0, 4.0, 21.0, 20.0, 2.0);
            painter.circle_stroke(at(8.5, 9.0), 1.75 * unit, stroke);
            path(&[(3.0, 17.5), (8.5, 13.0), (11.5, 15.5), (16.0, 11.0), (21.0, 15.5)]);
        }
        VectorIcon::Undo => {
            path(&[(8.5, 4.0), (4.0, 8.5), (8.5, 13.0)]);
            path(&[(4.0, 8.5), (15.0, 8.5)]);
            arc(15.0, 13.75, 5.25, -0.5 * PI, 0.5 * PI);
            path(&[(15.0, 19.0), (9.0, 19.0)]);
        }
        VectorIcon::MoveLeft => {
            path(&[(4.0, 5.0), (4.0, 19.0)]);
            path(&[(21.0, 12.0), (9.0, 12.0)]);
            path(&[(13.5, 7.0), (8.5, 12.0), (13.5, 17.0)]);
        }
        VectorIcon::MoveRight => {
            path(&[(20.0, 5.0), (20.0, 19.0)]);
            path(&[(3.0, 12.0), (15.0, 12.0)]);
            path(&[(10.5, 7.0), (15.5, 12.0), (10.5, 17.0)]);
        }
        VectorIcon::Plus => {
            path(&[(12.0, 5.0), (12.0, 19.0)]);
            path(&[(5.0, 12.0), (19.0, 12.0)]);
        }
    }
}

/// Allocates space for an inline icon and paints it.
pub fn inline_icon(ui: &mut Ui, icon: VectorIcon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint_icon(ui.painter(), rect, icon, color);
}

fn icon_glyph_rect(rect: Rect) -> Rect {
    let side = (rect.height() * 0.58).round();
    Rect::from_center_size(rect.center(), egui::vec2(side, side))
}

/// Square bordered icon button. `active` marks a toggle that is on.
pub fn icon_button(
    ui: &mut Ui,
    icon: VectorIcon,
    size: f32,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let lit = resp.hovered() || resp.has_focus();
    let (fill, border, fg) = if active {
        (ACCENT_TINT, ACCENT_AMBER, ACCENT_AMBER)
    } else if lit {
        (BG_HOVER, BORDER_SUBTLE, TEXT_PRIMARY)
    } else {
        (BG_CONTROL, BORDER_SUBTLE, TEXT_SECONDARY)
    };
    let border = if resp.has_focus() { ACCENT_AMBER } else { border };
    ui.painter().rect(
        rect,
        6.0,
        fill,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    paint_icon(ui.painter(), icon_glyph_rect(rect), icon, fg);
    finish_icon_response(resp, tooltip)
}

/// Borderless icon button for window controls and transport rows.
pub fn ghost_icon_button(
    ui: &mut Ui,
    icon: VectorIcon,
    size: f32,
    color: Color32,
    hover_fill: Color32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let lit = resp.hovered() || resp.has_focus();
    if lit {
        ui.painter().rect_filled(rect, 6.0, hover_fill);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0_f32, ACCENT_AMBER),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if lit && color == TEXT_SECONDARY { TEXT_PRIMARY } else { color };
    paint_icon(ui.painter(), icon_glyph_rect(rect), icon, fg);
    finish_icon_response(resp, tooltip)
}

fn finish_icon_response(resp: egui::Response, tooltip: &str) -> egui::Response {
    let enabled = resp.enabled();
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tooltip)
    });
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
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
                STATUS_DANGER
            } else if i >= segments - 9 {
                ACCENT_AMBER
            } else {
                STATUS_LIVE
            }
        } else {
            Color32::from_rgb(0x22, 0x26, 0x2F)
        };
        painter.rect_filled(seg_rect, 1.5, color);
    }
}
