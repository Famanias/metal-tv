//! Automatic clips: what games say about themselves, and which moments become a clip.
//!
//! Where a game hands it out officially, that's used: Game State Integration in Counter-Strike 2 and
//! Dota 2, and Riot's Live Client Data API in League of Legends. In Valorant and Marvel Rivals, kills
//! are seen in the recorded picture (`sight.rs`). Nothing here reads a game's memory. This file only
//! decides; `metal-daemon/game_events.rs` listens and looks.

use crate::sight::{Glimpse, Sign, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The replay drops its oldest second while a clip is being asked for.
const REPLAY_MARGIN: Duration = Duration::from_secs(3);
/// How soon the next kill has to follow in games that don't count multi-kills for us.
const DOTA_STREAK: Duration = Duration::from_secs(18);
const DEATHMATCH_STREAK: Duration = Duration::from_secs(10);
/// Seen in a clip: 9.6 seconds between two kills still made a "Triple".
const RIVALS_STREAK: Duration = Duration::from_secs(11);
/// The picture doesn't say when a round starts, but the time to buy weapons keeps rounds further
/// apart than this.
const VALORANT_ROUND: Duration = Duration::from_secs(35);
const MAX_MAP_CHARS: usize = 40;
/// Far more than one long recording has.
const MOST_MAPS: usize = 100;
/// Shown before the first kill even when the replay is too short for the time that was chosen.
const LEAST_BEFORE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedAutoClip")]
pub struct AutoClipConfig {
    /// Off until chosen: it adds a small file to the folders of Counter-Strike 2 and Dota 2.
    pub enabled: bool,
    pub before_secs: u32,
    pub after_secs: u32,
    pub games: GameChoices,
}

impl Default for AutoClipConfig {
    fn default() -> Self {
        SavedAutoClip::default().into()
    }
}

impl AutoClipConfig {
    /// Whether kills in `game` are looked for at all.
    pub fn watches(&self, game: Game) -> bool {
        self.enabled && self.games.of(game).on
    }

    /// Whether a fight whose biggest moment is this one becomes a clip.
    pub fn saves(&self, game: Game, moment: &Moment) -> bool {
        let picks = self.games.of(game);
        picks.on
            && match moment {
                Moment::Kill(n) => picks.kills.contains(&(*n).clamp(1, game.most_kills())),
                Moment::Steal(what) => picks.steals.contains(what),
            }
    }
}

/// What's in the settings file. Up to 0.4.7, one smallest multi-kill was chosen for all games.
#[derive(Deserialize)]
#[serde(default)]
struct SavedAutoClip {
    enabled: bool,
    before_secs: u32,
    after_secs: u32,
    min_kills: u32,
    steals: bool,
    games: Option<GameChoices>,
}

impl Default for SavedAutoClip {
    fn default() -> Self {
        Self { enabled: false, before_secs: 10, after_secs: 5, min_kills: 2, steals: true, games: None }
    }
}

impl From<SavedAutoClip> for AutoClipConfig {
    fn from(saved: SavedAutoClip) -> Self {
        let SavedAutoClip { enabled, before_secs, after_secs, min_kills, steals, games } = saved;
        let games = games.unwrap_or_else(|| GameChoices::from_least(min_kills, steals));
        Self { enabled, before_secs, after_secs, games }
    }
}

/// Which moments of one game are saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePicks {
    pub on: bool,
    /// Sizes of multi-kills. The largest a game has a word for stands for larger ones too.
    pub kills: Vec<u32>,
    #[serde(default)]
    pub steals: Vec<Steal>,
}

impl GamePicks {
    fn from_least(game: Game, least: u32, steals: bool) -> Self {
        let steals = if steals { game.steals().to_vec() } else { Vec::new() };
        Self { on: true, kills: (least.max(1)..=game.most_kills()).collect(), steals }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameChoices {
    pub valorant: GamePicks,
    pub cs2: GamePicks,
    pub rivals: GamePicks,
    pub league: GamePicks,
    pub dota2: GamePicks,
}

impl Default for GameChoices {
    fn default() -> Self {
        Self::from_least(2, true)
    }
}

impl GameChoices {
    fn from_least(least: u32, steals: bool) -> Self {
        let picks = |game| GamePicks::from_least(game, least, steals);
        Self {
            valorant: picks(Game::Valorant),
            cs2: picks(Game::Cs2),
            rivals: picks(Game::Rivals),
            league: picks(Game::League),
            dota2: picks(Game::Dota2),
        }
    }

    pub fn of(&self, game: Game) -> &GamePicks {
        match game {
            Game::Valorant => &self.valorant,
            Game::Cs2 => &self.cs2,
            Game::Rivals => &self.rivals,
            Game::League => &self.league,
            Game::Dota2 => &self.dota2,
        }
    }

    pub fn of_mut(&mut self, game: Game) -> &mut GamePicks {
        match game {
            Game::Valorant => &mut self.valorant,
            Game::Cs2 => &mut self.cs2,
            Game::Rivals => &mut self.rivals,
            Game::League => &mut self.league,
            Game::Dota2 => &mut self.dota2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Game {
    Cs2,
    Dota2,
    League,
    Valorant,
    Rivals,
}

impl Game {
    /// In the order they're listed in Settings.
    pub const ALL: [Self; 5] = [Self::Valorant, Self::Cs2, Self::Rivals, Self::League, Self::Dota2];

    /// Games that report their kills to an address on this PC, once a file in their folder says so.
    pub const POSTING: [Self; 2] = [Self::Cs2, Self::Dota2];
    /// Games whose kills are seen in the picture.
    pub const SEEN: [Self; 2] = [Self::Valorant, Self::Rivals];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cs2 => "Counter-Strike 2",
            Self::Dota2 => "Dota 2",
            Self::League => "League of Legends",
            Self::Valorant => "Valorant",
            Self::Rivals => "Marvel Rivals",
        }
    }

    /// The largest multi-kill that has a word of its own.
    pub fn most_kills(self) -> u32 {
        if self == Self::Rivals { 7 } else { 5 }
    }

    /// What can be stolen from the other team, where the game says so.
    pub fn steals(self) -> &'static [Steal] {
        if self == Self::League { &[Steal::Dragon, Steal::Baron, Steal::Herald] } else { &[] }
    }

    pub fn sign(self) -> Option<Sign> {
        match self {
            Self::Valorant => Some(Sign::ValorantList),
            Self::Rivals => Some(Sign::RivalsBanner),
            _ => None,
        }
    }

    /// Kills further apart than this are separate moments, so a clip has no long wait in it. Rounds
    /// are slow, and a round is one story.
    fn same_fight(self) -> Duration {
        Duration::from_secs(if matches!(self, Self::Cs2 | Self::Valorant) { 25 } else { 15 })
    }

    pub fn exe(self) -> &'static str {
        match self {
            Self::Cs2 => "cs2.exe",
            Self::Dota2 => "dota2.exe",
            Self::League => "League of Legends.exe",
            Self::Valorant => "valorant-win64-shipping.exe",
            Self::Rivals => "marvel-win64-shipping.exe",
        }
    }

    /// Reported as the source of a marker.
    pub fn id(self) -> &'static str {
        match self {
            Self::Cs2 => "cs2",
            Self::Dota2 => "dota2",
            Self::League => "league",
            Self::Valorant => "valorant",
            Self::Rivals => "rivals",
        }
    }
}

/// A monster taken from the other team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Steal {
    Dragon,
    Baron,
    Herald,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moment {
    /// The player's kill, and which one of its multi-kill it was.
    Kill(u32),
    Steal(Steal),
}

impl Moment {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Kill(_) => "kill",
            Self::Steal(_) => "steal",
        }
    }

    /// What the game's players call it.
    pub fn label(&self, game: Game) -> String {
        match (self, game) {
            // Marvel Rivals' own words.
            (Self::Kill(n), Game::Rivals) => match n {
                0 | 1 => "KO",
                2 => "Double",
                3 => "Triple",
                4 => "Quad",
                5 => "Penta",
                6 => "Hexa",
                _ => "Unstoppable",
            }
            .into(),
            (Self::Kill(0 | 1), _) => "Kill".into(),
            (Self::Kill(2), _) => "Double Kill".into(),
            (Self::Kill(3), _) => "Triple Kill".into(),
            (Self::Kill(4), Game::Cs2 | Game::Valorant) => "4 Kills".into(),
            (Self::Kill(4), Game::Dota2) => "Ultra Kill".into(),
            (Self::Kill(4), Game::League) => "Quadra Kill".into(),
            (Self::Kill(5), Game::Cs2 | Game::Valorant) => "Ace".into(),
            (Self::Kill(5..), Game::Dota2) => "Rampage".into(),
            (Self::Kill(5..), Game::League) => "Pentakill".into(),
            (Self::Kill(n), Game::Cs2 | Game::Valorant) => format!("{n} Kills"),
            (Self::Steal(what), _) => format!("{what:?} Steal"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameEvent {
    pub game: Game,
    pub moment: Moment,
}

/// Which part of the replay to save, and what happened in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    pub game: Game,
    pub from: Instant,
    pub to: Instant,
    pub label: String,
}

#[derive(Clone)]
struct Pending {
    game: Game,
    first: Instant,
    last: Instant,
    best: Moment,
}

impl Pending {
    /// Both as one clip, named after the biggest moment. Of two that are as big, that's the later one.
    fn with(self, other: Self) -> Self {
        // A steal is rarer than any kill but the biggest ones, and is named first.
        let rank = |p: &Self| match p.best {
            Moment::Kill(n) => n,
            Moment::Steal(_) => 4,
        };
        let (early, late) = if other.last < self.last { (other, self) } else { (self, other) };
        let (first, last) = (early.first.min(late.first), late.last);
        Self { first, last, ..if rank(&late) >= rank(&early) { late } else { early } }
    }
}

/// Waits for a fight to end, so that a triple kill is one clip and not three.
#[derive(Default)]
pub struct Highlighter {
    /// The multi-kill that may still grow. Whether it's saved depends on how big it gets.
    growing: Option<Pending>,
    /// What's saved in any case, once the fight is over.
    pending: Option<Pending>,
}

impl Highlighter {
    pub fn add(&mut self, now: Instant, event: &GameEvent, config: &AutoClipConfig) {
        let game = event.game;
        let new = Pending { game, first: now, last: now, best: event.moment.clone() };
        match event.moment {
            Moment::Kill(count) => {
                let grows = self.growing.as_ref().is_some_and(|g| {
                    g.game == game
                        && now - g.last <= game.same_fight()
                        && matches!(g.best, Moment::Kill(before) if count > before)
                });
                if !grows {
                    self.pending = self.clip(config);
                    self.growing = None;
                }
                let first = self.growing.as_ref().map_or(now, |g| g.first);
                self.growing = Some(Pending { first, ..new });
            }
            Moment::Steal(_) if config.saves(game, &event.moment) => {
                self.pending = Some(match self.pending.take() {
                    Some(pending) => pending.with(new),
                    None => new,
                });
            }
            Moment::Steal(_) => {}
        }
    }

    /// The multi-kill that may still grow, if it's saved at the size it has now.
    fn grown(&self, config: &AutoClipConfig) -> Option<&Pending> {
        self.growing.as_ref().filter(|g| config.saves(g.game, &g.best))
    }

    /// What would be saved if the fight ended now.
    fn clip(&self, config: &AutoClipConfig) -> Option<Pending> {
        match (self.pending.clone(), self.grown(config).cloned()) {
            (Some(pending), Some(grown)) => Some(pending.with(grown)),
            (pending, grown) => pending.or(grown),
        }
    }

    /// The clip to save, once the fight is over or the replay is about to lose its beginning.
    pub fn due(&mut self, now: Instant, config: &AutoClipConfig, replay_secs: u32) -> Option<Highlight> {
        let pending = self.clip(config)?;
        let (_, after) = lengths(config, replay_secs);
        let room = Duration::from_secs(replay_secs.into()).saturating_sub(REPLAY_MARGIN);
        let calm = now - pending.last >= after.max(pending.game.same_fight());
        // A long fight gives up some of the time before it, to get as many of its kills as possible.
        if !calm && now - pending.first + LEAST_BEFORE.min(room / 4) < room {
            return None;
        }
        let mut clip = self.take(config, replay_secs)?;
        clip.from = clip.from.max(now.checked_sub(room).unwrap_or(clip.from));
        Some(clip)
    }

    /// The clip that's waiting, for when the replay ends now.
    pub fn take(&mut self, config: &AutoClipConfig, replay_secs: u32) -> Option<Highlight> {
        let Pending { game, first, last, best } = self.clip(config)?;
        self.pending = None;
        // One that isn't saved yet may still grow into one that is.
        if self.grown(config).is_some() {
            self.growing = None;
        }
        let (before, after) = lengths(config, replay_secs);
        Some(Highlight {
            game,
            from: first.checked_sub(before).unwrap_or(first),
            to: last + after,
            label: best.label(game),
        })
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Time before and after a moment, cut to what a short replay can hold.
fn lengths(config: &AutoClipConfig, replay_secs: u32) -> (Duration, Duration) {
    let room = replay_secs.saturating_sub(REPLAY_MARGIN.as_secs() as u32);
    let after = config.after_secs.min(room / 2);
    let before = config.before_secs.min(room.saturating_sub(after + 1));
    (Duration::from_secs(before.into()), Duration::from_secs(after.into()))
}

/// Counts kills that follow each other quickly.
#[derive(Default)]
struct Streak {
    count: u32,
    last: Option<Instant>,
}

impl Streak {
    fn add(&mut self, now: Instant, kills: u32, within: Duration) -> u32 {
        if self.last.is_none_or(|last| now - last > within) {
            self.count = 0;
        }
        self.last = Some(now);
        self.count += kills;
        self.count
    }
}

/// Watches the picture of a game that doesn't report kills.
pub struct SightReader {
    game: Game,
    watcher: Watcher,
    streak: Streak,
}

impl SightReader {
    /// `None` for games that report their kills.
    pub fn new(game: Game) -> Option<Self> {
        Some(Self { game, watcher: Watcher::new(game.sign()?), streak: Streak::default() })
    }

    pub fn game(&self) -> Game {
        self.game
    }

    pub fn read(&mut self, now: Instant, glimpse: &Glimpse) -> Option<GameEvent> {
        let new = self.watcher.look(now, glimpse);
        if new == 0 {
            return None;
        }
        let within = if self.game == Game::Valorant { VALORANT_ROUND } else { RIVALS_STREAK };
        let count = self.streak.add(now, new, within);
        Some(GameEvent { game: self.game, moment: Moment::Kill(count) })
    }
}

/// Follows the state that Counter-Strike 2 and Dota 2 send.
#[derive(Default)]
pub struct StateReader {
    /// The last kill count seen, and what it belongs to: a match, or a kind of count.
    seen: Option<(String, u32)>,
    streak: Streak,
}

impl StateReader {
    /// A kill that's new in `state`, if there is one. The first state only says where counting starts.
    pub fn read(&mut self, now: Instant, state: &Value) -> Option<GameEvent> {
        let text = |path: &str| state.pointer(path).and_then(Value::as_str);
        let number = |path: &str| {
            let n = state.pointer(path).and_then(Value::as_i64)?;
            // Killing a teammate can take the count below zero.
            Some(u32::try_from(n).unwrap_or(0))
        };
        match state.pointer("/provider/appid").and_then(Value::as_i64)? {
            730 => {
                // Someone else's state is sent while watching them, such as after dying.
                if text("/provider/steamid")? != text("/player/steamid")? {
                    return None;
                }
                let mode = text("/map/mode").unwrap_or_default();
                // These have no rounds to count kills in.
                let endless = matches!(mode, "deathmatch" | "gungameprogressive");
                let path = if endless { "/player/match_stats/kills" } else { "/player/state/round_kills" };
                let total = number(path)?;
                let new = self.count_up(format!("{mode} {}", text("/map/name").unwrap_or_default()), total);
                let count = if endless && new > 0 {
                    self.streak.add(now, new, DEATHMATCH_STREAK)
                } else {
                    total
                };
                (new > 0).then_some(GameEvent { game: Game::Cs2, moment: Moment::Kill(count) })
            }
            570 => {
                // While watching a match there's a list of players here instead of the player's own count.
                let total = number("/player/kills")?;
                let new = self.count_up(text("/map/matchid").unwrap_or_default().to_string(), total);
                if new == 0 {
                    return None;
                }
                let count = self.streak.add(now, new, DOTA_STREAK);
                Some(GameEvent { game: Game::Dota2, moment: Moment::Kill(count) })
            }
            _ => None,
        }
    }

    /// How many kills were added. A lower count than before is a new round or match.
    fn count_up(&mut self, of: String, total: u32) -> u32 {
        let new = match &self.seen {
            Some((before, count)) if *before == of && total >= *count => total - count,
            Some((before, _)) if *before == of => total,
            _ => 0,
        };
        self.seen = Some((of, total));
        new
    }
}

/// The map in a state that Counter-Strike 2 sent, or `None` while no match is open. The other games
/// that send one have nothing worth saying there.
pub fn map_in(state: &Value) -> Option<String> {
    let app = state.pointer("/provider/appid").and_then(Value::as_i64);
    let name = state.pointer("/map/name").and_then(Value::as_str).filter(|_| app == Some(730))?;
    // A map from the workshop has its folder in front.
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    match name {
        "de_dust2" => return Some("Dust II".into()),
        "de_cbble" => return Some("Cobblestone".into()),
        _ => {}
    }
    let name = ["de_", "cs_", "ar_"].iter().find_map(|kind| name.strip_prefix(kind)).unwrap_or(name);
    let words: Vec<String> = name
        .split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars().filter(|c| !c.is_control());
            letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
        })
        .collect();
    let name: String = words.join(" ").chars().take(MAX_MAP_CHARS).collect();
    (!name.is_empty()).then_some(name)
}

/// Which map was played when, for clips that are saved later.
#[derive(Debug, Default)]
pub struct Maps {
    /// From when on, oldest first. `None` is between matches.
    changes: Vec<(Instant, Option<String>)>,
}

impl Maps {
    pub fn set(&mut self, now: Instant, map: Option<String>) {
        if self.changes.last().map_or(&None, |(_, last)| last) == &map {
            return;
        }
        if self.changes.len() >= MOST_MAPS {
            self.changes.remove(0);
        }
        self.changes.push((now, map));
    }

    /// The last map that was played between the two.
    pub fn between(&self, from: Instant, to: Instant) -> Option<&str> {
        let ends = self.changes.iter().skip(1).map(|(at, _)| Some(*at)).chain([None]);
        self.changes
            .iter()
            .zip(ends)
            .filter(|((start, _), end)| *start <= to && end.is_none_or(|end| end > from))
            .filter_map(|((_, map), _)| map.as_deref())
            .last()
    }
}

/// Follows the list of events of a League of Legends match, which has everything since its start.
#[derive(Default)]
pub struct LeagueReader {
    /// ID of the next event. `None` until the match was looked at once.
    next: Option<i64>,
}

impl LeagueReader {
    /// What `player` did since the last look. `player` is a Riot ID, with or without its `#tag`.
    pub fn read(&mut self, player: &str, list: &Value) -> Vec<GameEvent> {
        let Some(events) = list.get("Events").and_then(Value::as_array) else {
            return Vec::new();
        };
        let id = |e: &Value| e.get("EventID").and_then(Value::as_i64).unwrap_or(-1);
        let end = events.iter().map(id).max().unwrap_or(-1) + 1;
        // A shorter list is another match.
        let next = self.next.replace(end).map(|next| if end < next { 0 } else { next });
        // What happened before the recorder looked is too long ago to clip.
        let Some(next) = next else { return Vec::new() };
        if player.is_empty() {
            return Vec::new(); // Watching a match, or a recording of one.
        }

        let short = |name: &str| name.split('#').next().unwrap_or_default().trim().to_lowercase();
        let new: Vec<&Value> = events.iter().filter(|e| id(e) >= next).collect();
        let text = |e: &Value, key: &str| e.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let time = |e: &Value| e.get("EventTime").and_then(Value::as_f64).unwrap_or(0.0);
        let streak = |e: &Value| e.get("KillStreak").and_then(Value::as_u64).unwrap_or(2) as u32;
        let named = |e: &Value, name: &str| text(e, "EventName") == name;
        let mine: Vec<&Value> =
            new.into_iter().filter(|e| short(&text(e, "KillerName")) == short(player)).collect();
        // The game reports a double kill as a kill and a "Multikill" of 2 at the same time.
        let same = |a: &Value, b: &Value| (time(a) - time(b)).abs() < 0.5;
        let multi = |kill: &Value| mine.iter().find(|e| named(e, "Multikill") && same(e, kill));
        mine.iter()
            .filter_map(|e| {
                let stolen = || text(e, "Stolen").eq_ignore_ascii_case("true");
                Some(match text(e, "EventName").as_str() {
                    "ChampionKill" => Moment::Kill(multi(e).map_or(1, |m| streak(m))),
                    // Its kill was already reported, by the look before this one.
                    "Multikill" if !mine.iter().any(|k| named(k, "ChampionKill") && same(k, e)) => {
                        Moment::Kill(streak(e))
                    }
                    "DragonKill" if stolen() => Moment::Steal(Steal::Dragon),
                    "BaronKill" if stolen() => Moment::Steal(Steal::Baron),
                    "HeraldKill" if stolen() => Moment::Steal(Steal::Herald),
                    _ => return None,
                })
            })
            .map(|moment| GameEvent { game: Game::League, moment })
            .collect()
    }
}

/// The file that makes a Valve game send its state to `port` on this PC. The token keeps web pages
/// from making up kills.
pub fn state_config(port: u16, token: &str) -> String {
    format!(
        r#""Metal TV automatic clips. Turning them off in Metal TV removes this file."
{{
 "uri" "http://127.0.0.1:{port}/"
 "timeout" "1.1"
 "buffer" "0.1"
 "throttle" "0.1"
 "heartbeat" "30.0"
 "auth"
 {{
  "token" "{token}"
 }}
 "data"
 {{
  "provider" "1"
  "map" "1"
  "player_id" "1"
  "player_state" "1"
  "player_match_stats" "1"
  "player" "1"
 }}
}}
"#
    )
}

/// The token in a file made by `state_config`.
pub fn token_in(config: &str) -> Option<&str> {
    let token = config.split("\"token\"").nth(1)?.split('"').nth(1)?;
    (token.len() >= 32 && token.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(token)
}

/// The library folders in Steam's `libraryfolders.vdf`.
pub fn steam_libraries(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| line.trim().strip_prefix("\"path\""))
        .filter_map(|rest| Some(PathBuf::from(rest.trim().strip_prefix('"')?.strip_suffix('"')?.replace(r"\\", r"\"))))
        .collect()
}

/// Where `state_config` goes for each of `games` that's installed in this Steam library.
pub fn state_config_paths(library: &Path, games: &[Game]) -> Vec<PathBuf> {
    let common = library.join("steamapps").join("common");
    let name = "gamestate_integration_metaltv.cfg";
    let cs2 = common.join("Counter-Strike Global Offensive").join("game").join("csgo").join("cfg");
    let dota = common.join("dota 2 beta").join("game").join("dota").join("cfg");
    let mut found = Vec::new();
    if games.contains(&Game::Cs2) && cs2.is_dir() {
        found.push(cs2.join(name));
    }
    if games.contains(&Game::Dota2) && dota.is_dir() {
        found.push(dota.join("gamestate_integration").join(name));
    }
    found
}
