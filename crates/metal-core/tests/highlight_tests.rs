use metal_core::config::AppConfig;
use metal_core::highlights::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn kill(count: u32) -> GameEvent {
    GameEvent { game: Game::Cs2, moment: Moment::Kill(count) }
}

/// Settings that save these multi-kills in Counter-Strike 2.
fn saving(kills: &[u32]) -> AutoClipConfig {
    let mut config = AutoClipConfig::default();
    config.games.cs2.kills = kills.to_vec();
    config
}

/// What a fight with kills at these seconds is saved as: (from, to, label) for each clip.
fn clips(kills: &[(u64, u32)], config: &AutoClipConfig, replay: u32) -> Vec<(u64, u64, String)> {
    let start = Instant::now() + secs(1000);
    let mut highlighter = Highlighter::default();
    let mut found = Vec::new();
    for now in 0..400 {
        for (_, count) in kills.iter().filter(|(at, _)| *at == now) {
            highlighter.add(start + secs(now), &kill(*count), config);
        }
        if let Some(clip) = highlighter.due(start + secs(now), config, replay) {
            assert!(start + secs(now) - clip.from < secs(replay.into()), "still in the replay");
            found.push(((clip.from - start).as_secs(), (clip.to - start).as_secs(), clip.label));
        }
    }
    found
}

#[test]
fn a_fight_is_one_clip_named_after_its_biggest_multi_kill() {
    let config = AutoClipConfig::default();
    assert_eq!(clips(&[(100, 1), (104, 2), (110, 3)], &config, 60), [(90, 115, "Triple Kill".into())]);
    assert!(clips(&[(100, 1), (140, 1)], &config, 60).is_empty(), "single kills aren't saved");
    let every = saving(&[1, 2, 3, 4, 5]);
    assert_eq!(clips(&[(100, 1)], &every, 60), [(90, 105, "Kill".into())]);
    // The first two are long over when the third comes, so the clip doesn't show the wait.
    assert_eq!(
        clips(&[(100, 1), (102, 2), (150, 3)], &config, 60),
        [(90, 107, "Double Kill".into()), (140, 155, "Triple Kill".into())]
    );
}

#[test]
fn a_clip_is_saved_before_the_replay_loses_its_start() {
    let config = AutoClipConfig { before_secs: 30, after_secs: 20, ..saving(&[1, 2, 3, 4, 5]) };
    // `clips` checks that each one still fits.
    assert_eq!(clips(&[(100, 1)], &config, 10).len(), 1);
    let long: Vec<(u64, u32)> = (0..10).map(|i| (100 + i * 10, i as u32 + 1)).collect();
    let found = clips(&long, &config, 60);
    assert!(found.len() > 1, "{found:?}");
}

#[test]
fn the_biggest_kill_of_a_fight_decides_whether_it_is_saved() {
    let fight = |kills: u32| (0..kills).map(|i| (100 + u64::from(i) * 5, i + 1)).collect::<Vec<_>>();
    let labels = |config: &AutoClipConfig, kills: &[(u64, u32)]| {
        clips(kills, config, 60).into_iter().map(|c| c.2).collect::<Vec<_>>()
    };
    let config = saving(&[2, 5]);
    assert_eq!(labels(&config, &fight(2)), ["Double Kill"]);
    assert!(labels(&config, &fight(3)).is_empty() && labels(&config, &fight(4)).is_empty());
    assert_eq!(clips(&fight(5), &config, 60), [(90, 125, "Ace".into())], "with all of its kills");
    assert_eq!(labels(&config, &fight(6)), ["6 Kills"], "saved with the largest that can be picked");
    assert!(labels(&saving(&[]), &fight(5)).is_empty());

    // A double kill is over once the next count starts, whatever that one becomes.
    let two_rounds = [(100, 1), (103, 2), (115, 1), (118, 2), (121, 3)];
    assert_eq!(clips(&two_rounds, &config, 60), [(90, 108, "Double Kill".into())]);
    // An ace that's still going on when the double kill before it is saved keeps its first kills.
    let then_ace = [(100, 1), (103, 2), (110, 1), (120, 3), (130, 5)];
    assert_eq!(clips(&then_ace, &config, 60), [(90, 108, "Double Kill".into()), (100, 135, "Ace".into())]);
}

#[test]
fn each_game_has_its_own_choices() {
    let mut config = AutoClipConfig { enabled: true, ..Default::default() };
    assert!(config.saves(Game::Rivals, &Moment::Kill(12)) && !config.saves(Game::Rivals, &Moment::Kill(1)));
    config.games.rivals.kills = vec![7];
    assert!(config.saves(Game::Rivals, &Moment::Kill(7)) && !config.saves(Game::Rivals, &Moment::Kill(6)));
    assert!(config.saves(Game::Valorant, &Moment::Kill(2)));
    config.games.of_mut(Game::Valorant).on = false;
    assert!(!config.saves(Game::Valorant, &Moment::Kill(2)) && !config.watches(Game::Valorant));
    assert!(config.watches(Game::Cs2));
    config.enabled = false;
    assert!(!config.watches(Game::Cs2));
}

#[test]
fn steals_are_picked_one_by_one() {
    let steal = |what| GameEvent { game: Game::League, moment: Moment::Steal(what) };
    let mut config = AutoClipConfig::default();
    config.games.league.steals = vec![Steal::Baron];
    for (what, saved) in [(Steal::Baron, Some("Baron Steal".to_string())), (Steal::Dragon, None)] {
        let mut highlighter = Highlighter::default();
        highlighter.add(Instant::now(), &steal(what), &config);
        assert_eq!(highlighter.take(&config, 60).map(|c| c.label), saved);
    }
}

fn cs2(watching: &str, mode: &str, round_kills: i64, kills: i64) -> Value {
    json!({
        "provider": {"name": "Counter-Strike: Global Offensive", "appid": 730, "steamid": "76561190000000001"},
        "map": {"mode": mode, "name": "de_mirage", "phase": "live", "round": 3},
        "player": {
            "steamid": watching,
            "state": {"health": 100, "round_kills": round_kills, "round_killhs": 0},
            "match_stats": {"kills": kills, "deaths": 1}
        }
    })
}

#[test]
fn counter_strike_counts_only_the_players_own_kills_in_a_round() {
    let me = "76561190000000001";
    let mut reader = StateReader::default();
    let now = Instant::now();
    let mut read = |state: Value| reader.read(now, &state).map(|e| e.moment);
    assert_eq!(read(cs2(me, "competitive", 1, 5)), None, "a kill from before the recorder looked");
    assert_eq!(read(cs2(me, "competitive", 1, 5)), None);
    assert_eq!(read(cs2(me, "competitive", 3, 7)), Some(Moment::Kill(3)), "two with one shot");
    assert_eq!(read(cs2("76561190000000002", "competitive", 4, 20)), None, "watching a teammate");
    assert_eq!(read(cs2(me, "competitive", 0, 7)), None, "the next round");
    assert_eq!(read(cs2(me, "competitive", 1, 8)), Some(Moment::Kill(1)));
    assert_eq!(read(cs2(me, "competitive", -1, 7)), None, "a teammate");
    assert_eq!(read(json!({"provider": {"appid": 730, "steamid": me}})), None, "the main menu");
    assert_eq!(read(json!([])), None);
}

#[test]
fn games_without_multi_kills_count_quick_ones() {
    let me = "76561190000000001";
    let start = Instant::now();
    let mut reader = StateReader::default();
    let mut read = |at, kills| {
        reader.read(start + secs(at), &cs2(me, "deathmatch", 0, kills)).map(|e| e.moment)
    };
    assert_eq!(read(0, 10), None);
    assert_eq!(read(5, 11), Some(Moment::Kill(1)));
    assert_eq!(read(9, 12), Some(Moment::Kill(2)));
    assert_eq!(read(60, 13), Some(Moment::Kill(1)));

    let mut reader = StateReader::default();
    let mut read = |at, id: &str, kills: i64| {
        let state = json!({"provider": {"appid": 570}, "map": {"matchid": id}, "player": {"kills": kills}});
        reader.read(start + secs(at), &state).map(|e| e.moment)
    };
    assert_eq!(read(0, "1", 0), None);
    assert_eq!(read(5, "1", 1), Some(Moment::Kill(1)));
    assert_eq!(read(20, "1", 2), Some(Moment::Kill(2)));
    assert_eq!(read(900, "2", 0), None);
    let watching = json!({"provider": {"appid": 570}, "player": {"team2": {"player0": {"kills": 9}}}});
    assert_eq!(StateReader::default().read(start, &watching), None);
}

#[test]
fn league_reports_multi_kills_and_steals_of_the_player_once() {
    let mut events = vec![
        json!({"EventID": 0, "EventName": "GameStart", "EventTime": 0.04}),
        json!({"EventID": 1, "EventName": "ChampionKill", "EventTime": 60.0, "KillerName": "Me", "VictimName": "Old"}),
    ];
    let mut reader = LeagueReader::default();
    let mut read = |events: &[Value]| -> Vec<Moment> {
        reader.read("Me#EUW", &json!({"Events": events})).into_iter().map(|e| e.moment).collect()
    };
    assert_eq!(read(&events), [], "from before the recorder looked");
    events.extend([
        json!({"EventID": 2, "EventName": "ChampionKill", "EventTime": 90.0, "KillerName": "Me", "VictimName": "A"}),
        json!({"EventID": 3, "EventName": "ChampionKill", "EventTime": 95.0, "KillerName": "Me", "VictimName": "B"}),
        json!({"EventID": 4, "EventName": "Multikill", "EventTime": 95.0, "KillerName": "Me", "KillStreak": 2}),
        json!({"EventID": 5, "EventName": "ChampionKill", "EventTime": 96.0, "KillerName": "Someone", "VictimName": "Me"}),
        json!({"EventID": 6, "EventName": "BaronKill", "EventTime": 97.0, "KillerName": "Me", "Stolen": "True"}),
        json!({"EventID": 7, "EventName": "DragonKill", "EventTime": 98.0, "KillerName": "Me", "Stolen": "False"}),
    ]);
    assert_eq!(read(&events), [Moment::Kill(1), Moment::Kill(2), Moment::Steal(Steal::Baron)]);
    assert_eq!(read(&events), []);
    // The multi-kill can arrive after its kill.
    events.push(json!({"EventID": 8, "EventName": "Multikill", "EventTime": 100.0, "KillerName": "Me", "KillStreak": 3}));
    assert_eq!(read(&events), [Moment::Kill(3)]);
    let next_match = [json!({"EventID": 0, "EventName": "ChampionKill", "EventTime": 9.0, "KillerName": "me"})];
    assert_eq!(read(&next_match), [Moment::Kill(1)]);
    assert!(LeagueReader::default().read("", &json!({"httpStatus": 404})).is_empty());
}

#[test]
fn state_config_goes_into_installed_games_and_keeps_its_token() {
    let token = "0123456789abcdef0123456789abcdef";
    let text = state_config(31985, token);
    assert!(text.contains(r#""uri" "http://127.0.0.1:31985/""#));
    assert_eq!(token_in(&text), Some(token));
    assert_eq!(token_in("\"token\" \"short\""), None);
    assert_eq!(token_in(""), None);

    let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Steam\"\n\t\t\"label\"\t\"\"\n\t}\n}";
    assert_eq!(steam_libraries(vdf), [std::path::PathBuf::from(r"C:\Steam")]);

    let dir = tempfile::tempdir().unwrap();
    assert!(state_config_paths(dir.path(), &Game::POSTING).is_empty(), "no game is installed");
    let cfg = dir.path().join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    assert!(state_config_paths(dir.path(), &[Game::Dota2]).is_empty());
    assert_eq!(state_config_paths(dir.path(), &Game::POSTING), [cfg.join("gamestate_integration_metaltv.cfg")]);
}

#[test]
fn settings_from_before_automatic_clips_leave_them_off() {
    let config: AppConfig = toml::from_str("fps = 30").unwrap();
    assert!(!config.auto_clip.enabled);
}

#[test]
fn the_smallest_multi_kill_chosen_in_0_4_7_becomes_the_choices_of_each_game() {
    let old = "[auto_clip]\nenabled = true\nmin_kills = 3\nsteals = false\nbefore_secs = 20\nafter_secs = 6";
    let config = toml::from_str::<AppConfig>(old).unwrap().auto_clip;
    assert_eq!((config.enabled, config.before_secs, config.after_secs), (true, 20, 6));
    assert_eq!(config.games.valorant.kills, [3, 4, 5]);
    assert_eq!(config.games.rivals.kills, [3, 4, 5, 6, 7]);
    assert!(config.games.league.steals.is_empty() && Game::ALL.iter().all(|g| config.watches(*g)));

    let mut new = AppConfig { auto_clip: config, ..Default::default() };
    new.auto_clip.games.dota2.on = false;
    new.auto_clip.games.cs2.kills = vec![];
    new.auto_clip.games.league.steals = vec![Steal::Herald];
    let text = toml::to_string_pretty(&new).unwrap();
    assert_eq!(toml::from_str::<AppConfig>(&text).unwrap().auto_clip, new.auto_clip);
    // A game that came later has its own defaults.
    let one = "[auto_clip.games.cs2]\non = false\nkills = []";
    let games = toml::from_str::<AppConfig>(one).unwrap().auto_clip.games;
    assert!(!games.cs2.on && games.rivals.kills == [2, 3, 4, 5, 6, 7]);
}

#[test]
fn a_clip_gets_the_last_map_it_shows() {
    let named = |name: &str| map_in(&json!({"provider": {"appid": 730}, "map": {"name": name}}));
    assert_eq!(map_in(&cs2("", "competitive", 0, 0)).as_deref(), Some("Mirage"));
    assert_eq!(named("de_dust2").as_deref(), Some("Dust II"));
    assert_eq!(named("cs_office").as_deref(), Some("Office"));
    assert_eq!(named("workshop/3070284539/de_old_town").as_deref(), Some("Old Town"));
    assert_eq!(named("de_"), None);
    assert_eq!(map_in(&json!({"provider": {"appid": 730}})), None, "the main menu");
    assert_eq!(map_in(&json!({"provider": {"appid": 570}, "map": {"name": "start"}})), None, "Dota 2");

    let start = Instant::now();
    let mut maps = Maps::default();
    assert_eq!(maps.between(start, start + secs(10)), None);
    for (at, map) in [(100, Some("Nuke")), (150, Some("Nuke")), (200, None), (300, Some("Mirage"))] {
        maps.set(start + secs(at), map.map(str::to_string));
    }
    let between = |from, to| maps.between(start + secs(from), start + secs(to)).map(str::to_string);
    assert_eq!(between(0, 50), None);
    assert_eq!(between(180, 210).as_deref(), Some("Nuke"), "saved just after the match");
    assert_eq!(between(210, 290), None);
    assert_eq!(between(150, 310).as_deref(), Some("Mirage"));
    assert_eq!(between(500, 510).as_deref(), Some("Mirage"), "still going on");
}
