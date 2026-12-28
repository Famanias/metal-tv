//! The albums that clips can be dropped on, shown while they're dragged through the library.

use crate::theme::{semibold, ACCENT_AMBER, BG_CANVAS, BG_CONTROL, BG_SURFACE, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::drive_card::count_clips;
use egui::{pos2, vec2, Align2, FontId, Id, LayerId, Order, Pos2, Rect};

const CHIP_H: f32 = 32.0;
const GAP: f32 = 6.0;
const PAD: f32 = 16.0;
const CAPTION_H: f32 = 26.0;

/// Shows the albums at the top or bottom of `area`, and the number of clips beside the mouse.
/// Returns the album the mouse is on, or `Some(None)` on "New album".
pub fn show_album_strip(
    ctx: &egui::Context,
    area: Rect,
    albums: &[String],
    clips: usize,
    mouse: Pos2,
    at_top: bool,
) -> Option<Option<String>> {
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("album_strip")));
    let font = FontId::proportional(13.5);
    let left = area.left() + PAD;
    let room = area.width() - 2.0 * PAD;
    // The dialog behind "New album" lists every album, so it's fine if some don't fit here.
    let max_rows = ((area.height() * 0.4) / (CHIP_H + GAP)).max(1.0) as usize;

    let names = std::iter::once(None).chain(albums.iter().map(Some));
    let (mut chips, mut x, mut row) = (Vec::new(), 0.0, 0);
    for name in names {
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.map_or("+ New album", String::as_str).to_owned(),
            font.clone(),
            TEXT_PRIMARY,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(200.0);
        let text = painter.layout_job(job);
        let width = text.size().x + 28.0;
        if x > 0.0 && x + width > room {
            (x, row) = (0.0, row + 1);
        }
        if row == max_rows {
            break;
        }
        chips.push((name, text, Rect::from_min_size(pos2(x, row as f32 * (CHIP_H + GAP)), vec2(width, CHIP_H))));
        x += width + GAP;
    }
    let rows = chips.last().map_or(0.0, |(_, _, r)| r.bottom());
    let height = CAPTION_H + rows + 2.0 * 12.0;
    let strip = match at_top {
        true => area.with_max_y(area.top() + height),
        false => area.with_min_y(area.bottom() - height),
    };
    painter.rect_filled(strip, 0.0, BG_SURFACE);
    let caption = "Drop on an album, or drag out of the window to copy the files";
    painter.text(pos2(left, strip.top() + 12.0), Align2::LEFT_TOP, caption, FontId::proportional(12.5), TEXT_SECONDARY);

    let mut target = None;
    for (name, text, place) in chips {
        let place = place.translate(vec2(left, strip.top() + 12.0 + CAPTION_H));
        let on = place.expand(GAP * 0.5).contains(mouse);
        if on {
            target = Some(name.cloned());
        }
        painter.rect_filled(place, 4.0, if on { ACCENT_AMBER } else { BG_CONTROL });
        let color = if on { BG_CANVAS } else { TEXT_PRIMARY };
        let at = pos2(place.left() + 14.0, (place.center().y - text.size().y * 0.5).round());
        painter.galley_with_override_text_color(at, text, color);
    }

    let label = painter.layout_no_wrap(count_clips(clips as u32), semibold(13.0), BG_CANVAS);
    let size = label.size() + vec2(20.0, 12.0);
    // Beside the mouse, and still inside the window at its right and bottom edges.
    let at = (mouse + vec2(16.0, 18.0)).min(area.max - size - vec2(8.0, 8.0));
    painter.rect_filled(Rect::from_min_size(at, size), 4.0, ACCENT_AMBER);
    painter.galley(at + vec2(10.0, 6.0), label, BG_CANVAS);
    target
}
