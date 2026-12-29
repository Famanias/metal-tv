//! Sees the player's own kills in the recorded picture, for games that don't report them.
//!
//! Each game marks them in its own way, and the marks used here need neither the player's name nor
//! a language: Valorant frames the player's kills in yellow in its list at the top right, and Marvel
//! Rivals shows a banner at the right edge. Sizes are parts of the picture's height, measured from
//! its right edge, because that's how both games place them on wider screens.

use std::time::{Duration, Instant};

/// How often a picture is needed. The shortest sign, in Marvel Rivals, lasts 0.3 seconds.
pub const LOOK_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    ValorantList,
    RivalsBanner,
}

/// Part of a picture, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Sign {
    /// The part of a picture of this size that has to be looked at.
    pub fn area(self, (width, height): (usize, usize)) -> Area {
        let (across, top, bottom) = match self {
            Self::ValorantList => (0.60, 0.055, 0.30),
            Self::RivalsBanner => (0.24, 0.475, 0.517),
        };
        let part = |of: f64| (height as f64 * of).round() as usize;
        let across = part(across).min(width);
        Area { x: width - across, y: part(top), width: across, height: part(bottom) - part(top) }
    }
}

/// The pixels of an `Area`, as BGRA without gaps between rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glimpse {
    pub bgra: Vec<u8>,
    pub width: usize,
    /// Of the whole picture.
    pub screen_height: usize,
}

type Rgb = (i32, i32, i32);

impl Glimpse {
    /// Cuts the part that `sign` needs out of a whole picture.
    pub fn cut(picture: &[u8], (width, height): (usize, usize), sign: Sign) -> Self {
        let area = sign.area((width, height));
        let rows = picture.chunks_exact(width * 4).skip(area.y).take(area.height);
        let bgra = rows.flat_map(|row| &row[area.x * 4..(area.x + area.width) * 4]).copied().collect();
        Self { bgra, width: area.width, screen_height: height }
    }

    fn rows(&self) -> usize {
        self.bgra.len() / (self.width * 4).max(1)
    }

    fn at(&self, x: usize, y: usize) -> Rgb {
        let i = (y * self.width + x) * 4;
        (self.bgra[i + 2].into(), self.bgra[i + 1].into(), self.bgra[i].into())
    }

    fn part(&self, of: f64) -> usize {
        (self.screen_height as f64 * of).round() as usize
    }

    /// The share of the pixels between `from` and `to`, measured from the right edge, that fit.
    fn share(&self, from: f64, to: f64, fits: impl Fn(Rgb) -> bool) -> f64 {
        let x = |of| self.width.saturating_sub(self.part(of));
        let (left, right) = (x(from), x(to));
        let rows = self.rows();
        let found = (0..rows).map(|y| (left..right).filter(|&x| fits(self.at(x, y))).count()).sum::<usize>();
        found as f64 / (rows * (right - left)).max(1) as f64
    }
}

/// Counts kills by following the sign from one picture to the next.
pub struct Watcher {
    sign: Sign,
    list: List,
    banner: Banner,
}

impl Watcher {
    pub fn new(sign: Sign) -> Self {
        Self { sign, list: List::default(), banner: Banner::default() }
    }

    pub fn sign(&self) -> Sign {
        self.sign
    }

    /// How many kills are new in this picture.
    pub fn look(&mut self, now: Instant, glimpse: &Glimpse) -> u32 {
        if glimpse.width == 0 || glimpse.rows() == 0 {
            return 0;
        }
        match self.sign {
            Sign::ValorantList => self.list.count(own_rows(glimpse)),
            Sign::RivalsBanner => self.banner.look(now, glimpse).into(),
        }
    }
}

/// The player's kills in Valorant's list. Each stays for some seconds, and moves up when an older
/// one goes.
#[derive(Default)]
struct List {
    shown: u32,
    /// A different number, and how many pictures in a row had it.
    changing: (u32, u32),
}

impl List {
    fn count(&mut self, rows: u32) -> u32 {
        if rows == self.shown {
            self.changing = (rows, 0);
            return 0;
        }
        let seen = if self.changing.0 == rows { self.changing.1 + 1 } else { 1 };
        self.changing = (rows, seen);
        // A row can be missed when something bright is behind it, which mustn't count as a new kill
        // once it's seen again. So rows have to be gone for longer than they have to be there.
        let needed = if rows > self.shown { 3 } else { 6 };
        if seen < needed {
            return 0;
        }
        let new = rows.saturating_sub(self.shown);
        self.shown = rows;
        new
    }
}

/// Rows of Valorant's list with a yellow frame that starts at their left, where the killer is.
fn own_rows(glimpse: &Glimpse) -> u32 {
    let yellow = |(r, g, b): Rgb| r > 165 && g > 160 && r.min(g) - b > 45 && (r - g).abs() < 45;
    let ally = |(r, g, b): Rgb| g > 165 && b > 125 && g - r > 55 && g > b;
    let shortest = glimpse.part(0.030);
    let gap = glimpse.part(0.012);
    // Where the frame's line starts and ends in each row of pixels.
    let lines: Vec<Option<(usize, usize)>> = (0..glimpse.rows())
        .map(|y| {
            let mut best: Option<(usize, usize)> = None;
            let mut run: Option<(usize, usize, usize)> = None;
            for x in 0..glimpse.width {
                if !yellow(glimpse.at(x, y)) {
                    continue;
                }
                run = match run {
                    Some((start, end, n)) if x - end <= gap => Some((start, x, n + 1)),
                    _ => Some((x, x, 1)),
                };
                if let Some((start, end, n)) = run {
                    let long = end - start >= shortest && n * 2 > end - start;
                    if long && best.is_none_or(|(s, e)| end - start > e - s) {
                        best = Some((start, end));
                    }
                }
            }
            best
        })
        .collect();

    // The other line can be fainter: it fades out to the right, and video compression blurs it.
    let faint = |(r, g, b): Rgb| r > 130 && g > 120 && r.min(g) - b > 22 && (r - g).abs() < 50;
    let has_line = |y: usize, left: usize| {
        let right = (left + shortest).min(glimpse.width);
        (left..right).filter(|&x| faint(glimpse.at(x, y))).count() * 2 >= right - left
    };
    let is_row = |top: usize, bottom: usize, left: usize| {
        // Behind the name, the row has the color of the player's team. In the player's death it has
        // the enemy's color there.
        let teal = (left..glimpse.width)
            .filter(|&x| ally(glimpse.at(x, top + (bottom - top) / 4)) || ally(glimpse.at(x, (top + bottom) / 2)));
        let teal: Vec<usize> = teal.collect();
        teal.len() >= glimpse.part(0.035)
            && teal[0] - left < glimpse.part(0.30)
            // A frame at the right end is around the one who died.
            && glimpse.width - left > glimpse.part(0.20)
            && !yellow_inside(glimpse, left, top, bottom, faint)
    };
    let (least, most) = (glimpse.part(0.0265), glimpse.part(0.0325));
    // Middles of the rows found, as both lines of one find it.
    let mut found: Vec<usize> = Vec::new();
    // Rows have a gap between them, so the bottom of one can't be the top of the next.
    let apart = glimpse.part(0.033);
    for (y, line) in lines.iter().enumerate() {
        let Some((left, _)) = *line else { continue };
        for tall in least..=most {
            let below = (y + tall < lines.len()).then_some((y, y + tall, y + tall));
            let above = y.checked_sub(tall).map(|top| (top, y, top));
            for (top, bottom, other) in below.into_iter().chain(above) {
                let middle = (top + bottom) / 2;
                if found.iter().all(|m| m.abs_diff(middle) >= apart)
                    && has_line(other, left)
                    && is_row(top, bottom, left)
                {
                    found.push(middle);
                }
            }
        }
    }
    found.len() as u32
}

/// Yellow all the way through is a sign or a wall behind the list, and not a frame.
fn yellow_inside(glimpse: &Glimpse, left: usize, top: usize, bottom: usize, yellow: impl Fn(Rgb) -> bool) -> bool {
    let right = (left + glimpse.part(0.10)).min(glimpse.width);
    let inside = top + (bottom - top) / 4..bottom - (bottom - top) / 4;
    let all = inside.len() * (right - left);
    let found = inside.map(|y| (left..right).filter(|&x| yellow(glimpse.at(x, y))).count()).sum::<usize>();
    found * 4 > all
}

/// Marvel Rivals' banner. For each kill it starts over: blank for a moment, then with its word.
#[derive(Default)]
struct Banner {
    /// Since when it's blank, or was.
    blank: Option<Instant>,
}

impl Banner {
    fn look(&mut self, now: Instant, glimpse: &Glimpse) -> bool {
        let blue = |(r, g, b): Rgb| b > 200 && g > 170 && r < 150 && b - r > 90;
        let ink = |(r, g, b): Rgb| r + g + b < 200;
        // The word's place, and the banner's tail to the left of the hero's sign.
        let (word, word_ink) = (glimpse.share(0.088, 0.005, blue), glimpse.share(0.088, 0.005, ink));
        if word > 0.4 && word_ink < 0.02 {
            self.blank.get_or_insert(now);
            return false;
        }
        // Between the two, sparks can cover it.
        let Some(since) = self.blank.filter(|since| now - *since < Duration::from_millis(1500)) else {
            self.blank = None;
            return false;
        };
        let tail = glimpse.share(0.233, 0.185, blue);
        let has_word = word > 0.15 && (0.04..0.45).contains(&word_ink) && tail > 0.08;
        if has_word && now > since {
            self.blank = None;
        }
        has_word
    }
}
