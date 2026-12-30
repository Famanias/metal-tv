//! The badges of Moments on the timeline. The phone app draws the same ones
//! (`mobile/.../Moments.kt`), on the same 24-unit grid.

use crate::theme::{semibold, ACCENT_AMBER, BG_SURFACE, BORDER_ACTIVE, TEXT_SECONDARY};
use egui::{vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MomentIcon {
    Bookmark,
    Kill,
    /// This many kills, from two on.
    Multi(u32),
    Ace,
    /// A dragon, baron or herald in League of Legends.
    Steal,
    /// This many Moments, too close together to show each.
    Group(usize),
}

/// Paints a round badge. A chosen one is amber.
pub fn paint_moment(painter: &Painter, center: Pos2, radius: f32, icon: MomentIcon, chosen: bool) {
    let (color, border) =
        if chosen { (ACCENT_AMBER, ACCENT_AMBER) } else { (TEXT_SECONDARY, BORDER_ACTIVE) };
    let line = (radius / 9.0).max(1.0);
    painter.circle(center, radius - line / 2.0, BG_SURFACE, Stroke::new(line, border));

    let unit = radius * 1.2 / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * unit;
    let solid = |points: &[(f32, f32)], color: Color32| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    let dot = |x: f32, y: f32, r: f32, color: Color32| {
        painter.circle_filled(at(x, y), r * unit, color);
    };
    let word = |text: String| {
        // Three letters or more need smaller ones.
        let size = radius * if text.len() > 2 { 0.72 } else { 0.88 };
        painter.text(center, Align2::CENTER_CENTER, text, semibold(size), color);
    };

    match icon {
        MomentIcon::Bookmark => {
            // In two halves, because of the notch at the bottom.
            solid(&[(6.3, 4.0), (12.0, 4.0), (12.0, 16.0), (6.3, 20.2)], color);
            solid(&[(12.0, 4.0), (17.7, 4.0), (17.7, 20.2), (12.0, 16.0)], color);
        }
        MomentIcon::Kill => {
            dot(12.0, 10.6, 8.2, color);
            let jaw = Rect::from_min_max(at(6.8, 14.0), at(17.2, 21.0));
            painter.rect_filled(jaw, 1.5 * unit, color);
            dot(8.7, 11.2, 2.1, BG_SURFACE);
            dot(15.3, 11.2, 2.1, BG_SURFACE);
            solid(&[(12.0, 13.6), (13.2, 15.8), (10.8, 15.8)], BG_SURFACE);
            for x in [9.6, 13.0] {
                solid(&[(x, 18.6), (x + 1.4, 18.6), (x + 1.4, 21.2), (x, 21.2)], BG_SURFACE);
            }
        }
        MomentIcon::Ace => {
            solid(
                &[(12.0, 2.5), (18.4, 9.6), (19.6, 12.2), (12.0, 16.0), (4.4, 12.2), (5.6, 9.6)],
                color,
            );
            dot(8.2, 13.7, 4.0, color);
            dot(15.8, 13.7, 4.0, color);
            solid(&[(12.0, 13.0), (15.0, 21.2), (9.0, 21.2)], color);
        }
        MomentIcon::Steal => {
            solid(&[(14.0, 2.0), (13.0, 10.0), (11.0, 13.5), (5.5, 13.5)], color);
            solid(&[(13.0, 10.0), (18.5, 10.0), (9.8, 22.0), (11.0, 13.5)], color);
        }
        MomentIcon::Multi(kills) => word(format!("{kills}K")),
        MomentIcon::Group(count) => word(count.to_string()),
    }
}
