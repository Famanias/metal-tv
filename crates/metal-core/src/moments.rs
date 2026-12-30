//! What a clip's marked moments are, and changing its bookmarks. The phone app follows the same rules
//! (`mobile/.../Moments.kt`).

use crate::models::SessionEvent;

/// The `kind` of a moment the player marked. Only these can be renamed and deleted.
pub const BOOKMARK: &str = "bookmark";
/// The `source` of a bookmark that was added in the app, not with the hotkey.
pub const FROM_APP: &str = "app";
pub const MAX_NAME_CHARS: usize = 60;

/// Which icon a moment gets, and what the filter goes by. In the order the filter lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MomentKind {
    /// Also anything that a newer version may add.
    Bookmark,
    Kill,
    /// This many kills in a row, from two on.
    Multi(u32),
    /// Five in Counter-Strike 2 and Valorant, where that's the whole team.
    Ace,
    Steal,
}

impl MomentKind {
    /// Goes by the words that `Moment::label` in `highlights.rs` saved with the event.
    pub fn of(event: &SessionEvent) -> Self {
        match event.kind.as_str() {
            "steal" => Self::Steal,
            "kill" => match event.label.as_str() {
                "Double Kill" | "Double" => Self::Multi(2),
                "Triple Kill" | "Triple" => Self::Multi(3),
                "Quadra Kill" | "Ultra Kill" | "Quad" => Self::Multi(4),
                "Pentakill" | "Rampage" | "Penta" => Self::Multi(5),
                "Hexa" => Self::Multi(6),
                "Unstoppable" => Self::Multi(7),
                "Ace" => Self::Ace,
                label => match label.strip_suffix(" Kills").and_then(|n| n.parse().ok()) {
                    Some(n) if n > 1 => Self::Multi(n),
                    _ => Self::Kill,
                },
            },
            _ => Self::Bookmark,
        }
    }

    /// All moments of this kind, as the filter calls them.
    pub fn plural(self) -> String {
        match self {
            Self::Bookmark => "Bookmarks".into(),
            Self::Kill => "Kills".into(),
            Self::Multi(n) => format!("{n}K"),
            Self::Ace => "Aces".into(),
            Self::Steal => "Steals".into(),
        }
    }
}

pub fn is_bookmark(event: &SessionEvent) -> bool {
    event.kind == BOOKMARK
}

/// What a moment is called: the bookmark's name, or the game's own words, such as `Triple Kill`.
pub fn name(event: &SessionEvent) -> &str {
    match event.label.as_str() {
        "" if is_bookmark(event) => "Bookmark",
        "" => &event.kind,
        label => label,
    }
}

/// The same, but `3K` for a multi-kill, as on its icon.
pub fn short_name(event: &SessionEvent) -> String {
    match MomentKind::of(event) {
        MomentKind::Multi(n) => format!("{n}K"),
        _ => name(event).to_owned(),
    }
}

/// On one line and not too long. Empty for a bookmark without a name.
fn tidy_name(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").chars().take(MAX_NAME_CHARS).collect()
}

/// Adds a bookmark, and returns where. Bookmarks are told apart by their time, so one that's taken
/// already moves on by a millisecond.
pub fn add_bookmark(events: &mut Vec<SessionEvent>, mut at_ms: u64, source: &str, name: &str) -> u64 {
    while events.iter().any(|e| is_bookmark(e) && e.at_ms == at_ms) {
        at_ms += 1;
    }
    let event =
        SessionEvent { at_ms, kind: BOOKMARK.into(), source: source.into(), label: tidy_name(name) };
    let after = events.iter().position(|e| e.at_ms > at_ms).unwrap_or(events.len());
    events.insert(after, event);
    at_ms
}

/// Returns whether there's such a bookmark.
pub fn rename_bookmark(events: &mut [SessionEvent], at_ms: u64, name: &str) -> bool {
    let found = events.iter_mut().find(|e| is_bookmark(e) && e.at_ms == at_ms);
    found.map(|event| event.label = tidy_name(name)).is_some()
}

/// Returns whether there was such a bookmark.
pub fn remove_bookmark(events: &mut Vec<SessionEvent>, at_ms: u64) -> bool {
    let before = events.len();
    events.retain(|e| !(is_bookmark(e) && e.at_ms == at_ms));
    events.len() < before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlights::{Game, Moment, Steal};

    fn event(kind: &str, at_ms: u64, label: &str) -> SessionEvent {
        SessionEvent { at_ms, kind: kind.into(), source: "test".into(), label: label.into() }
    }

    #[test]
    fn every_moment_a_game_reports_has_its_icon() {
        let of = |moment: &Moment, game| MomentKind::of(&event(moment.kind(), 0, &moment.label(game)));
        for game in Game::ALL {
            assert_eq!(of(&Moment::Kill(1), game), MomentKind::Kill);
            for n in 2..=4 {
                assert_eq!(of(&Moment::Kill(n), game), MomentKind::Multi(n), "{game:?}");
            }
            let five = match game {
                Game::Cs2 | Game::Valorant => MomentKind::Ace,
                _ => MomentKind::Multi(5),
            };
            assert_eq!(of(&Moment::Kill(5), game), five, "{game:?}");
        }
        assert_eq!(of(&Moment::Kill(6), Game::Valorant), MomentKind::Multi(6));
        assert_eq!(of(&Moment::Kill(6), Game::Rivals), MomentKind::Multi(6));
        for what in [Steal::Dragon, Steal::Baron, Steal::Herald] {
            assert_eq!(of(&Moment::Steal(what), Game::League), MomentKind::Steal);
        }
        assert_eq!(MomentKind::of(&event(BOOKMARK, 0, "Ace")), MomentKind::Bookmark, "only its name");
    }

    #[test]
    fn a_moment_has_a_long_and_a_short_name() {
        let named = |e: SessionEvent| (name(&e).to_owned(), short_name(&e));
        assert_eq!(named(event("kill", 0, "Triple Kill")), ("Triple Kill".into(), "3K".into()));
        assert_eq!(named(event("kill", 0, "Ace")), ("Ace".into(), "Ace".into()));
        assert_eq!(named(event("steal", 0, "Baron Steal")), ("Baron Steal".into(), "Baron Steal".into()));
        assert_eq!(named(event(BOOKMARK, 0, "")), ("Bookmark".into(), "Bookmark".into()));
        assert_eq!(named(event(BOOKMARK, 0, "Nice wall")), ("Nice wall".into(), "Nice wall".into()));
    }

    #[test]
    fn bookmarks_are_added_in_order_renamed_and_removed() {
        let mut events = vec![event("kill", 1000, "Kill"), event("kill", 5000, "Kill")];
        assert_eq!(add_bookmark(&mut events, 3000, FROM_APP, ""), 3000);
        assert_eq!(add_bookmark(&mut events, 3000, FROM_APP, ""), 3001, "no two at the same time");
        assert_eq!(add_bookmark(&mut events, 5000, FROM_APP, ""), 5000, "a kill can be there too");
        assert_eq!(events.iter().map(|e| e.at_ms).collect::<Vec<_>>(), [1000, 3000, 3001, 5000, 5000]);

        assert!(rename_bookmark(&mut events, 3001, "  nice\n wall  "));
        assert_eq!(events[2].label, "nice wall");
        assert!(rename_bookmark(&mut events, 3001, &"x".repeat(200)));
        assert_eq!(events[2].label.len(), MAX_NAME_CHARS);
        assert!(!rename_bookmark(&mut events, 1000, "mine"), "a kill keeps its name");

        assert!(remove_bookmark(&mut events, 5000));
        assert!(!remove_bookmark(&mut events, 1000), "a kill stays");
        assert_eq!(events.iter().map(|e| e.at_ms).collect::<Vec<_>>(), [1000, 3000, 3001, 5000]);
    }
}
