//! Borderless window resize hit-testing and native OS drag-resize dispatch.

use crate::theme::BORDER_ACTIVE;
use egui::{
    pos2, CursorIcon, Id, LayerId, Order, Pos2, Rect, ResizeDirection, Stroke, StrokeKind,
    ViewportCommand,
};

/// Width of the resize grab strip along each outer window edge, in points.
pub const EDGE_THICKNESS: f32 = 6.0;
/// Size of the square resize grab zone at each of the four window corners, in points.
/// Corners take priority over edges so diagonal resizing is easy to grab.
pub const CORNER_SIZE: f32 = 12.0;

/// Returns which window edge or corner `pos` hits, or `None` if it is outside the resize border.
pub fn resize_direction(window_rect: Rect, pos: Pos2) -> Option<ResizeDirection> {
    if window_rect.width() <= 0.0 || window_rect.height() <= 0.0 || !window_rect.contains(pos) {
        return None;
    }

    let from_left = pos.x - window_rect.left();
    let from_right = window_rect.right() - pos.x;
    let from_top = pos.y - window_rect.top();
    let from_bottom = window_rect.bottom() - pos.y;

    let corner_left = from_left <= CORNER_SIZE;
    let corner_right = from_right <= CORNER_SIZE;
    let corner_top = from_top <= CORNER_SIZE;
    let corner_bottom = from_bottom <= CORNER_SIZE;

    if corner_top && corner_left {
        return Some(ResizeDirection::NorthWest);
    }
    if corner_top && corner_right {
        return Some(ResizeDirection::NorthEast);
    }
    if corner_bottom && corner_left {
        return Some(ResizeDirection::SouthWest);
    }
    if corner_bottom && corner_right {
        return Some(ResizeDirection::SouthEast);
    }

    if from_top <= EDGE_THICKNESS {
        return Some(ResizeDirection::North);
    }
    if from_bottom <= EDGE_THICKNESS {
        return Some(ResizeDirection::South);
    }
    if from_left <= EDGE_THICKNESS {
        return Some(ResizeDirection::West);
    }
    if from_right <= EDGE_THICKNESS {
        return Some(ResizeDirection::East);
    }

    None
}

/// Maps a resize direction to the matching bidirectional OS resize cursor.
pub fn cursor_for(dir: ResizeDirection) -> CursorIcon {
    match dir {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}

/// Paints a crisp 1px outer border and subtle bottom-right resize grip on floating windows
/// so borderless edges remain clearly defined against dark desktops.
fn paint_window_frame(ctx: &egui::Context, rect: Rect) {
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("window_resize_frame")));
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, BORDER_ACTIVE),
        StrokeKind::Inside,
    );

    let grip = Stroke::new(1.0_f32, BORDER_ACTIVE);
    let r = rect.right();
    let b = rect.bottom();
    painter.line_segment([pos2(r - 4.0, b - 10.0), pos2(r - 10.0, b - 4.0)], grip);
    painter.line_segment([pos2(r - 4.0, b - 6.0), pos2(r - 6.0, b - 4.0)], grip);
}

/// Updates the resize cursor when hovering a borderless window edge/corner and starts an OS
/// resize drag on primary press. Skips when maximized, fullscreen, a popup/modal is open, or an
/// in-app widget already owns the pointer.
pub fn handle_window_resize(ctx: &egui::Context) {
    let (maximized, fullscreen, pointer_pos, primary_pressed) = ctx.input(|i| {
        let vp = i.viewport();
        (
            vp.maximized.unwrap_or(false),
            vp.fullscreen.unwrap_or(false),
            i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()),
            i.pointer.primary_pressed(),
        )
    });
    if maximized || fullscreen {
        return;
    }

    let screen_rect = ctx.screen_rect();
    paint_window_frame(ctx, screen_rect);

    let blocked = ctx.is_using_pointer()
        || ctx.memory(|m| m.any_popup_open() || m.top_modal_layer().is_some());
    if blocked {
        return;
    }

    let Some(pos) = pointer_pos else {
        return;
    };
    let Some(dir) = resize_direction(screen_rect, pos) else {
        return;
    };

    ctx.set_cursor_icon(cursor_for(dir));
    if primary_pressed {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn window() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 760.0))
    }

    #[test]
    fn detects_all_four_corners() {
        let r = window();
        assert_eq!(resize_direction(r, pos2(0.0, 0.0)), Some(ResizeDirection::NorthWest));
        assert_eq!(resize_direction(r, pos2(12.0, 12.0)), Some(ResizeDirection::NorthWest));

        assert_eq!(resize_direction(r, pos2(1280.0, 0.0)), Some(ResizeDirection::NorthEast));
        assert_eq!(resize_direction(r, pos2(1268.0, 12.0)), Some(ResizeDirection::NorthEast));

        assert_eq!(resize_direction(r, pos2(0.0, 760.0)), Some(ResizeDirection::SouthWest));
        assert_eq!(resize_direction(r, pos2(12.0, 748.0)), Some(ResizeDirection::SouthWest));

        assert_eq!(resize_direction(r, pos2(1280.0, 760.0)), Some(ResizeDirection::SouthEast));
        assert_eq!(resize_direction(r, pos2(1268.0, 748.0)), Some(ResizeDirection::SouthEast));
    }

    #[test]
    fn corners_take_precedence_over_edges() {
        let r = window();
        // Along top edge but within CORNER_SIZE of left/right corner
        assert_eq!(resize_direction(r, pos2(10.0, 2.0)), Some(ResizeDirection::NorthWest));
        assert_eq!(resize_direction(r, pos2(1270.0, 2.0)), Some(ResizeDirection::NorthEast));
        // Along left/right edge but within CORNER_SIZE of bottom corner
        assert_eq!(resize_direction(r, pos2(2.0, 750.0)), Some(ResizeDirection::SouthWest));
        assert_eq!(resize_direction(r, pos2(1278.0, 750.0)), Some(ResizeDirection::SouthEast));
    }

    #[test]
    fn detects_all_four_edges() {
        let r = window();
        assert_eq!(resize_direction(r, pos2(640.0, 0.0)), Some(ResizeDirection::North));
        assert_eq!(resize_direction(r, pos2(640.0, 6.0)), Some(ResizeDirection::North));

        assert_eq!(resize_direction(r, pos2(640.0, 760.0)), Some(ResizeDirection::South));
        assert_eq!(resize_direction(r, pos2(640.0, 754.0)), Some(ResizeDirection::South));

        assert_eq!(resize_direction(r, pos2(0.0, 380.0)), Some(ResizeDirection::West));
        assert_eq!(resize_direction(r, pos2(6.0, 380.0)), Some(ResizeDirection::West));

        assert_eq!(resize_direction(r, pos2(1280.0, 380.0)), Some(ResizeDirection::East));
        assert_eq!(resize_direction(r, pos2(1274.0, 380.0)), Some(ResizeDirection::East));
    }

    #[test]
    fn interior_and_outside_points_return_none() {
        let r = window();
        assert_eq!(resize_direction(r, pos2(640.0, 380.0)), None);
        assert_eq!(resize_direction(r, pos2(13.0, 7.0)), None);
        assert_eq!(resize_direction(r, pos2(7.0, 13.0)), None);
        // Close button area in titlebar (x in [1240, 1266], y in [11, 37]) must never be stolen.
        assert_eq!(resize_direction(r, pos2(1253.0, 24.0)), None);
        assert_eq!(resize_direction(r, pos2(1266.0, 11.0)), None);
        // Outside window rect
        assert_eq!(resize_direction(r, pos2(-1.0, 100.0)), None);
        assert_eq!(resize_direction(r, pos2(1281.0, 100.0)), None);
        assert_eq!(resize_direction(r, pos2(100.0, -1.0)), None);
        assert_eq!(resize_direction(r, pos2(100.0, 761.0)), None);
    }

    #[test]
    fn maps_every_direction_to_matching_cursor() {
        assert_eq!(cursor_for(ResizeDirection::North), CursorIcon::ResizeVertical);
        assert_eq!(cursor_for(ResizeDirection::South), CursorIcon::ResizeVertical);
        assert_eq!(cursor_for(ResizeDirection::East), CursorIcon::ResizeHorizontal);
        assert_eq!(cursor_for(ResizeDirection::West), CursorIcon::ResizeHorizontal);
        assert_eq!(cursor_for(ResizeDirection::NorthWest), CursorIcon::ResizeNwSe);
        assert_eq!(cursor_for(ResizeDirection::SouthEast), CursorIcon::ResizeNwSe);
        assert_eq!(cursor_for(ResizeDirection::NorthEast), CursorIcon::ResizeNeSw);
        assert_eq!(cursor_for(ResizeDirection::SouthWest), CursorIcon::ResizeNeSw);
    }
}
