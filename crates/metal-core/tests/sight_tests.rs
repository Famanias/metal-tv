//! Draws what Valorant and Marvel Rivals show. The real thing has other players' names in it, so
//! recordings of it don't belong in a public repository.

use metal_core::highlights::{AutoClipConfig, Game, Highlighter, Moment, SightReader};
use metal_core::sight::{Glimpse, Sign};
use std::time::{Duration, Instant};

const YELLOW: [u8; 3] = [238, 230, 125];
const TEAL: [u8; 3] = [112, 204, 167];
const RED: [u8; 3] = [226, 76, 90];
const BLUE: [u8; 3] = [95, 220, 250];

struct Screen {
    size: (usize, usize),
    bgra: Vec<u8>,
}

impl Screen {
    fn new(size: (usize, usize), color: [u8; 3]) -> Self {
        let [r, g, b] = color;
        Self { size, bgra: [b, g, r, 255].repeat(size.0 * size.1) }
    }

    /// Fills a box given in 720ths of the height: from the right edge, and from the top.
    fn fill(&mut self, (from, to): (f64, f64), (top, bottom): (f64, f64), [r, g, b]: [u8; 3]) {
        let unit = self.size.1 as f64 / 720.0;
        let x = |right: f64| self.size.0 - (right * unit).round() as usize;
        for y in (top * unit).round() as usize..(bottom * unit).round() as usize {
            for x in x(from)..x(to) {
                self.bgra[(y * self.size.0 + x) * 4..][..3].copy_from_slice(&[b, g, r]);
            }
        }
    }

    /// A row of Valorant's kill list: who killed at the left, who died at the right.
    fn row(mut self, n: usize, killer: [u8; 3], victim: [u8; 3], frame: Option<(f64, f64)>) -> Self {
        let top = 64.0 + 26.0 * n as f64;
        self.fill((290.0, 100.0), (top, top + 22.0), killer);
        self.fill((290.0, 255.0), (top, top + 22.0), [130, 80, 70]); // Portraits.
        self.fill((100.0, 14.0), (top, top + 22.0), victim);
        self.fill((48.0, 14.0), (top, top + 22.0), [130, 80, 70]);
        if let Some(frame) = frame {
            self.fill(frame, (top, top + 2.0), YELLOW);
            self.fill(frame, (top + 20.0, top + 22.0), YELLOW);
        }
        self
    }

    fn banner(mut self, word: bool) -> Self {
        self.fill((180.0, 0.0), (340.0, 374.0), BLUE);
        self.fill((130.0, 68.0), (340.0, 374.0), [10, 10, 10]);
        if word {
            for letter in 0..5 {
                let right = 58.0 - 10.0 * f64::from(letter);
                self.fill((right, right - 4.0), (346.0, 368.0), [10, 10, 10]);
            }
        }
        self
    }
}

const MINE: Option<(f64, f64)> = Some((290.0, 190.0));

/// What's seen when each picture is shown for a second.
fn seen(game: Game, pictures: Vec<Screen>) -> Vec<Moment> {
    let mut reader = SightReader::new(game).unwrap();
    let start = Instant::now();
    let mut found = Vec::new();
    for (i, screen) in pictures.iter().enumerate() {
        let glimpse = Glimpse::cut(&screen.bgra, screen.size, game.sign().unwrap());
        for tenth in 0..10 {
            let now = start + Duration::from_millis((i * 1000 + tenth * 100) as u64);
            found.extend(reader.read(now, &glimpse).map(|e| e.moment));
        }
    }
    found
}

#[test]
fn valorant_counts_only_rows_framed_as_the_players_kill() {
    for size in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
        let wall = || Screen::new(size, [120, 95, 80]);
        let found = seen(
            Game::Valorant,
            vec![
                wall(),
                wall().row(0, RED, TEAL, None),
                wall().row(0, TEAL, RED, None),
                wall().row(0, TEAL, RED, None).row(1, TEAL, RED, MINE),
                wall().row(0, TEAL, RED, MINE), // It moved up.
                wall().row(0, TEAL, RED, MINE).row(1, TEAL, RED, MINE),
                wall().row(0, RED, TEAL, Some((100.0, 14.0))), // The player died.
                Screen::new(size, YELLOW),
                Screen::new(size, TEAL),
            ],
        );
        assert_eq!(found, [Moment::Kill(1), Moment::Kill(2)], "{size:?}");
    }
}

#[test]
fn marvel_rivals_counts_each_time_the_banner_starts_over() {
    for size in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
        let wall = || Screen::new(size, [60, 50, 70]);
        let found = seen(
            Game::Rivals,
            vec![
                wall(),
                wall().banner(false),
                wall().banner(true),
                wall().banner(true),
                wall().banner(false),
                wall().banner(true),
                wall(),
                Screen::new(size, BLUE),
                wall(),
                Screen::new(size, [255, 255, 255]),
                wall(),
            ],
        );
        assert_eq!(found, [Moment::Kill(1), Moment::Kill(2)], "{size:?}");
    }
}

#[test]
fn odd_pictures_are_no_kills() {
    for size in [(1, 1), (2, 2), (100, 40), (400, 1200)] {
        for sign in [Sign::ValorantList, Sign::RivalsBanner] {
            let screen = Screen::new(size, TEAL);
            let glimpse = Glimpse::cut(&screen.bgra, size, sign);
            let game = if sign == Sign::ValorantList { Game::Valorant } else { Game::Rivals };
            assert_eq!(SightReader::new(game).unwrap().read(Instant::now(), &glimpse), None);
        }
    }
}

/// The times are those of a real fight and a real round.
#[test]
fn a_long_streak_is_one_clip_with_the_games_own_word() {
    let start = Instant::now() + Duration::from_secs(1000);
    let clips = |game, times: &[f64]| {
        let config = AutoClipConfig::default();
        let mut highlighter = Highlighter::default();
        let mut found = Vec::new();
        for tenth in 0..1200u64 {
            let now = start + Duration::from_millis(tenth * 100);
            if let Some(n) = times.iter().position(|t| (t * 10.0).round() as u64 == tenth) {
                let moment = Moment::Kill(n as u32 + 1);
                highlighter.add(now, &metal_core::highlights::GameEvent { game, moment }, &config);
            }
            if let Some(clip) = highlighter.due(now, &config, 60) {
                assert!(now - clip.from < Duration::from_secs(60), "still in the replay");
                assert!(clip.from < start + Duration::from_secs_f64(times[0]));
                assert!(clip.to > start + Duration::from_secs_f64(*times.last().unwrap()));
                found.push(clip.label);
            }
        }
        found
    };
    let rivals = [4.6, 6.6, 16.2, 21.4, 27.1, 34.7, 39.5, 42.6, 43.8, 51.8];
    assert_eq!(clips(Game::Rivals, &rivals), ["Unstoppable"]);
    assert_eq!(clips(Game::Rivals, &rivals[..6]), ["Hexa"]);
    assert_eq!(clips(Game::Valorant, &[1.6, 12.9, 29.3, 36.4]), ["4 Kills"]);
}
