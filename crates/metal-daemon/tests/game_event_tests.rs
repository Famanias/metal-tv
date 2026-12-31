//! Plays the part of a game that reports kills.

use metal_cloud::http::{ask_local_game, Url};
use metal_core::highlights::{state_config_paths, Game, Maps, Moment};
use metal_daemon::game_events::{install_configs, remove_configs, serve};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[test]
fn kills_sent_with_the_right_token_are_reported() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, found) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())));
    let (start, maps) = (Instant::now(), Arc::new(Mutex::new(Maps::default())));
    let server = {
        let (stop, found, maps) = (Arc::clone(&stop), Arc::clone(&found), Arc::clone(&maps));
        std::thread::spawn(move || {
            serve(&listener, "right", &stop, &maps, &|event| found.lock().unwrap().push(event.moment)).unwrap();
        })
    };
    // In two parts, as a long request arrives.
    let send = |request: &str| {
        let mut stream = TcpStream::connect(address).unwrap();
        let (first, second) = request.split_at(request.len() / 2);
        stream.write_all(first.as_bytes()).unwrap();
        stream.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let _ = stream.write_all(second.as_bytes());
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        reply
    };
    let post = |token: &str, kills: u32| {
        let body = format!(
            r#"{{"provider":{{"appid":730,"steamid":"1"}},"map":{{"mode":"competitive","name":"de_nuke"}},
            "player":{{"steamid":"1","state":{{"round_kills":{kills}}}}},"auth":{{"token":"{token}"}}}}"#
        );
        send(&format!("POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
    };
    assert!(post("right", 0).starts_with("HTTP/1.1 200 OK"));
    post("wrong", 5);
    send("not a request at all\r\n\r\n");
    post("right", 1);
    post("right", 2);
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    assert_eq!(*found.lock().unwrap(), [Moment::Kill(1), Moment::Kill(2)]);
    assert_eq!(maps.lock().unwrap().between(start, Instant::now()), Some("Nuke"));
}

#[test]
fn the_games_file_is_kept_while_it_is_right_and_removed_when_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let common = dir.path().join("steamapps").join("common");
    std::fs::create_dir_all(common.join("Counter-Strike Global Offensive/game/csgo/cfg")).unwrap();
    std::fs::create_dir_all(common.join("dota 2 beta/game/dota/cfg")).unwrap();
    let libraries = [dir.path().to_path_buf(), dir.path().join("missing")];
    let files = state_config_paths(dir.path(), &Game::POSTING);
    assert_eq!(files.len(), 2);

    let token = install_configs(&libraries, &Game::POSTING, 1000).unwrap();
    let texts = || files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect::<Vec<_>>();
    assert!(texts().iter().all(|t| t.contains(&token) && t.starts_with('"')), "and no byte order mark");
    assert_eq!(install_configs(&libraries, &Game::POSTING, 1000).unwrap(), token, "a running game knows this one");
    install_configs(&libraries, &Game::POSTING, 2000).unwrap();
    assert!(texts().iter().all(|t| t.contains(&token) && t.contains(":2000/")));

    // Only one of the games is turned off.
    remove_configs(&libraries, &[Game::Dota2]);
    assert_eq!(files.iter().map(|f| f.exists()).collect::<Vec<_>>(), [true, false]);
    install_configs(&libraries, &[Game::Cs2], 2000).unwrap();
    assert!(!files[1].exists());
    remove_configs(&libraries, &Game::POSTING);
    assert!(files.iter().all(|f| !f.exists()));
    remove_configs(&libraries, &Game::POSTING);
}

#[test]
fn only_this_pc_is_asked_without_checking_certificates() {
    assert!(ask_local_game(&Url::parse("https://example.com/").unwrap()).is_err());
}
