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
    let every = AutoClipConfig { min_kills: 1, ..config.clone() };
    assert_eq!(clips(&[(100, 1)], &every, 60), [(90, 105, "Kill".into())]);
    // The first two are long over when the third comes, so the clip doesn't show the wait.
    assert_eq!(
        clips(&[(100, 1), (102, 2), (150, 3)], &config, 60),
        [(90, 107, "Double Kill".into()), (140, 155, "Triple Kill".into())]
    );
}

#[test]
fn a_clip_is_saved_before_the_replay_loses_its_start() {
    let config = AutoClipConfig { min_kills: 1, before_secs: 30, after_secs: 20, ..Default::default() };
    // `clips` checks that each one still fits.
    assert_eq!(clips(&[(100, 1)], &config, 10).len(), 1);
    let long: Vec<(u64, u32)> = (0..10).map(|i| (100 + i * 10, i as u32 + 1)).collect();
    let found = clips(&long, &config, 60);
    assert!(found.len() > 1, "{found:?}");
}

#[test]
fn steals_can_be_turned_off() {
    let steal = GameEvent { game: Game::League, moment: Moment::Steal("Baron") };
    for (steals, saved) in [(true, Some("Baron Steal".to_string())), (false, None)] {
        let config = AutoClipConfig { steals, ..Default::default() };
        let mut highlighter = Highlighter::default();
        highlighter.add(Instant::now(), &steal, &config);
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
    assert_eq!(read(&events), [Moment::Kill(1), Moment::Kill(2), Moment::Steal("Baron")]);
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
    assert!(state_config_paths(dir.path()).is_empty(), "no game is installed");
    let cfg = dir.path().join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    assert_eq!(state_config_paths(dir.path()), [cfg.join("gamestate_integration_metaltv.cfg")]);
}

#[test]
fn settings_from_before_automatic_clips_leave_them_off() {
    let config: AppConfig = toml::from_str("fps = 30").unwrap();
    assert!(!config.auto_clip.enabled);
}
