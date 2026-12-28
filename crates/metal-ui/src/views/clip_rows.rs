//! Where each clip of the library goes: rows of cards, or single rows, under their headings.

use crate::views::library::SortBy;
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone};
use egui::{vec2, Rect, Vec2};
use metal_core::models::ClipMetadata;
use std::ops::Range;

pub const HEADING_H: f32 = 46.0;

/// The heading a clip of this day goes under, and the first day that heading is for.
fn heading_of(day: NaiveDate, today: NaiveDate) -> (String, NaiveDate) {
    let ago = |days: u32| today.checked_sub_days(Days::new(days.into())).unwrap_or(today);
    let monday = ago(today.weekday().num_days_from_monday());
    match day {
        d if d >= today => ("Today".into(), today),
        d if d >= ago(1) => ("Yesterday".into(), ago(1)),
        d if d >= monday => ("This week".into(), monday),
        d => (d.format("%B %Y").to_string(), d.with_day(1).unwrap_or(d)),
    }
}

/// Each heading with the first clip under it. The clips are in the order of `sort` already.
pub fn headings<Tz: TimeZone>(clips: &[&ClipMetadata], sort: SortBy, now: &DateTime<Tz>) -> Vec<(String, usize)> {
    let (mut found, mut at) = (Vec::new(), 0);
    let day = |c: &ClipMetadata| c.created_at.with_timezone(&now.timezone()).date_naive();
    // In some places, midnight doesn't exist on the day the clocks change.
    let start_of = |day: NaiveDate| {
        let hour = |h| now.timezone().from_local_datetime(&day.and_hms_opt(h, 0, 0)?).earliest();
        (0..4).find_map(hour).map(|at| at.to_utc())
    };
    while let Some(first) = clips.get(at) {
        let rest = &clips[at..];
        // Asking Windows for the local day of a clip is slow, so that happens once for each group.
        let (heading, len) = match sort {
            SortBy::Newest => {
                let (heading, from) = heading_of(day(first), now.date_naive());
                let from = start_of(from).unwrap_or(first.created_at);
                (heading, rest.partition_point(|c| c.created_at >= from))
            }
            SortBy::Game => {
                let game = first.game.to_lowercase();
                (first.game.clone(), rest.partition_point(|c| c.game.to_lowercase() == game))
            }
            SortBy::Longest | SortBy::Biggest => return vec![(String::new(), 0)],
        };
        found.push((heading, at));
        at += len.max(1);
    }
    found
}

struct Section {
    heading: String,
    top: f32,
    clips: Range<usize>,
}

pub struct ClipRows {
    sections: Vec<Section>,
    cols: usize,
    card: Vec2,
    gap: f32,
    pub height: f32,
}

impl ClipRows {
    pub fn new(headings: Vec<(String, usize)>, count: usize, cols: usize, card: Vec2, gap: f32) -> Self {
        let ends: Vec<usize> = headings.iter().skip(1).map(|h| h.1).chain([count]).collect();
        let mut rows = Self { sections: Vec::new(), cols, card, gap, height: 0.0 };
        for ((heading, start), end) in headings.into_iter().zip(ends) {
            let section = Section { heading, top: rows.height, clips: start..end };
            rows.height = rows.first_row(&section) + section.clips.len().div_ceil(cols) as f32 * (card.y + gap);
            rows.sections.push(section);
        }
        rows
    }

    fn first_row(&self, section: &Section) -> f32 {
        section.top + if section.heading.is_empty() { 0.0 } else { HEADING_H }
    }

    pub fn headings(&self) -> impl Iterator<Item = (&str, f32)> {
        self.sections.iter().filter(|s| !s.heading.is_empty()).map(|s| (s.heading.as_str(), s.top))
    }

    /// The clips in the rows from one height to another.
    pub fn between(&self, from: f32, to: f32) -> Vec<(usize, Rect)> {
        let step = self.card + Vec2::splat(self.gap);
        let mut found = Vec::new();
        for section in &self.sections {
            let top = self.first_row(section);
            let rows = section.clips.len().div_ceil(self.cols);
            if to < top || from > top + rows as f32 * step.y {
                continue;
            }
            let row = |y: f32| ((y - top) / step.y).max(0.0) as usize;
            let shown = row(from) * self.cols..((row(to) + 1) * self.cols).min(section.clips.len());
            found.extend(shown.map(|i| {
                let min = vec2((i % self.cols) as f32 * step.x, top + (i / self.cols) as f32 * step.y);
                (section.clips.start + i, Rect::from_min_size(min.to_pos2(), self.card))
            }));
        }
        found
    }

    /// The clips that a box drawn with the mouse touches.
    pub fn touched(&self, area: Rect) -> impl Iterator<Item = usize> {
        let near = self.between(area.top(), area.bottom());
        near.into_iter().filter(move |(_, card)| card.intersects(area)).map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use egui::pos2;

    fn clips(times: &[&str]) -> Vec<ClipMetadata> {
        let at = |t: &&str| DateTime::parse_from_rfc3339(t).unwrap().to_utc();
        times.iter().map(|t| ClipMetadata { created_at: at(t), ..Default::default() }).collect()
    }

    #[test]
    fn clips_go_under_the_day_they_were_made_on_here() {
        // A Thursday, two hours ahead of UTC.
        let now = "2026-11-05T09:00:00+02:00".parse::<DateTime<FixedOffset>>().unwrap();
        let clips = clips(&[
            "2026-11-05T12:00:00Z", // from a clock that was ahead
            "2026-11-04T22:30:00Z", // half past midnight here
            "2026-11-04T21:30:00Z",
            "2026-11-02T10:00:00Z",
            "2026-11-01T10:00:00Z", // the Sunday before
            "2026-10-31T10:00:00Z",
            "2025-10-31T10:00:00Z",
        ]);
        let clips: Vec<&ClipMetadata> = clips.iter().collect();
        let found = headings(&clips, SortBy::Newest, &now);
        let found: Vec<(&str, usize)> = found.iter().map(|(h, i)| (h.as_str(), *i)).collect();
        assert_eq!(
            found,
            [
                ("Today", 0),
                ("Yesterday", 2),
                ("This week", 3),
                ("November 2026", 4),
                ("October 2026", 5),
                ("October 2025", 6),
            ]
        );
        assert_eq!(headings(&clips, SortBy::Longest, &now), [(String::new(), 0)]);
        assert!(headings(&[], SortBy::Newest, &now).is_empty());
    }

    #[test]
    fn only_rows_in_view_are_laid_out_and_a_box_finds_what_it_touches() {
        // Three cards under the first heading, 500 under the second, two to a row.
        let headings = vec![("Today".to_owned(), 0), ("May 2026".to_owned(), 3)];
        let rows = ClipRows::new(headings, 503, 2, vec2(100.0, 50.0), 10.0);
        let second = HEADING_H + 2.0 * 60.0;
        assert_eq!(rows.headings().collect::<Vec<_>>(), [("Today", 0.0), ("May 2026", second)]);
        assert_eq!(rows.height, second + HEADING_H + 250.0 * 60.0);
        let seen: Vec<usize> = rows.between(0.0, 100.0).into_iter().map(|c| c.0).collect();
        assert_eq!(seen, [0, 1]);
        let far = rows.between(9000.0, 9400.0);
        assert!(far.len() < 20 && far.iter().all(|(_, r)| r.bottom() > 8900.0 && r.top() < 9500.0));

        let first = second + HEADING_H;
        assert_eq!(rows.between(first, first)[0], (3, Rect::from_min_size(pos2(0.0, first), vec2(100.0, 50.0))));
        let hit = |a, b| rows.touched(Rect::from_two_pos(a, b)).collect::<Vec<_>>();
        assert_eq!(hit(pos2(105.0, 0.0), pos2(300.0, first + 5.0)), [1, 4], "the right column");
        assert!(hit(pos2(102.0, 0.0), pos2(108.0, 900.0)).is_empty(), "the gap between them");
    }
}
