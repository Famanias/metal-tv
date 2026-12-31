//! Listens to the games that say what the player does. Counter-Strike 2 and Dota 2 send their state
//! to an address on this PC, given to them in a small file in their settings folder. League of
//! Legends answers questions on this PC while a match runs. Valorant and Marvel Rivals say nothing,
//! so their kills are looked for in the picture that's being recorded. Nothing leaves the PC.

use crate::recorder::Eyes;
use crate::voice_app::running_processes;
use metal_cloud::http::{ask_local_game, Url};
use metal_core::edit::write_whole;
use metal_core::highlights::{
    state_config, state_config_paths, steam_libraries, token_in, map_in, AutoClipConfig, Game, GameEvent, LeagueReader, Maps, SightReader,
    StateReader,
};
use metal_core::sight::LOOK_EVERY;
use metal_core::steam::steam_folder;
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Written into the games' files, so changing it means that games have to be restarted.
const PORT: u16 = 31985;
/// A game's state is a few kilobytes.
const MAX_REQUEST: usize = 256 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(1);
const LEAGUE: &str = "https://127.0.0.1:2999/liveclientdata/";

type Report = Arc<dyn Fn(GameEvent) + Send + Sync>;

/// Runs while automatic clips are on for a game that reports its kills.
pub struct GameEvents {
    report: Report,
    maps: Arc<Mutex<Maps>>,
    /// The games listened to, and what stops the threads that do it.
    running: Mutex<(Vec<Game>, Arc<AtomicBool>)>,
    error: Arc<Mutex<Option<String>>>,
}

impl GameEvents {
    /// `maps` is told which map is played, for as long as the game says so.
    pub fn new(maps: Arc<Mutex<Maps>>, report: impl Fn(GameEvent) + Send + Sync + 'static) -> Self {
        Self { report: Arc::new(report), maps, running: Mutex::default(), error: Arc::default() }
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    pub fn configure(&self, config: &AutoClipConfig) {
        let wanted: Vec<Game> =
            Game::ALL.into_iter().filter(|g| g.sign().is_none() && config.watches(*g)).collect();
        let mut running = self.running.lock().unwrap();
        if wanted == running.0 {
            return;
        }
        running.1.store(true, Ordering::Relaxed);
        *self.error.lock().unwrap() = None;
        // The game says it again, if it's still listened to.
        self.maps.lock().unwrap().set(Instant::now(), None);
        let stop = Arc::new(AtomicBool::new(false));
        *running = (wanted.clone(), Arc::clone(&stop));
        let (posting, off): (Vec<Game>, Vec<Game>) = Game::POSTING.into_iter().partition(|g| wanted.contains(g));
        // Only here, not when the recorder closes: the games read the file when they start.
        remove_configs(&steam_folders(), &off);

        if wanted.contains(&Game::League) {
            let (report, stop) = (Arc::clone(&self.report), Arc::clone(&stop));
            std::thread::spawn(move || follow_league(&stop, &*report));
        }
        if posting.is_empty() {
            return;
        }
        let (report, maps, error) = (Arc::clone(&self.report), Arc::clone(&self.maps), Arc::clone(&self.error));
        std::thread::spawn(move || {
            let result = install_configs(&steam_folders(), &posting, PORT).and_then(|token| {
                let listener = listen(&stop).map_err(|e| format!("Port {PORT} can't be used: {e}"))?;
                serve(&listener, &token, &stop, &maps, &*report).map_err(|e| e.to_string())
            });
            if let Err(e) = result {
                let names = posting.iter().map(|g| g.name()).collect::<Vec<_>>().join(" and ");
                let problem = format!("{names} can't report kills. {e}");
                tracing::error!("{problem}");
                if !stop.load(Ordering::Relaxed) {
                    *error.lock().unwrap() = Some(problem);
                }
            }
        });
    }
}

/// Tries for a while, because a recorder or run that just ended may still have the port.
fn listen(stop: &AtomicBool) -> std::io::Result<TcpListener> {
    let start = Instant::now();
    loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)) {
            Err(_) if start.elapsed() < Duration::from_secs(5) && !stop.load(Ordering::Relaxed) => {
                std::thread::sleep(Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

/// Every Steam library on this PC.
fn steam_folders() -> Vec<PathBuf> {
    let Some(steam) = steam_folder() else {
        return Vec::new();
    };
    let list = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf"));
    let mut folders = steam_libraries(&list.unwrap_or_default());
    if folders.is_empty() {
        folders.push(steam);
    }
    folders
}

/// Puts the file into each of `games` that's installed, and returns the token in it. A file that's already right
/// is left alone, because a running game has read it.
pub fn install_configs(libraries: &[PathBuf], games: &[Game], port: u16) -> Result<String, String> {
    let paths: Vec<PathBuf> = libraries.iter().flat_map(|l| state_config_paths(l, games)).collect();
    let read = |path: &PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    let token = paths
        .iter()
        .find_map(|path| token_in(&read(path)).map(str::to_string))
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let text = state_config(port, &token);
    for path in paths.iter().filter(|path| read(path) != text) {
        let write = || {
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
            write_whole(path, &text)
        };
        write().map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
        tracing::info!("Wrote {}. The game reads it when it starts.", path.display());
    }
    Ok(token)
}

pub fn remove_configs(libraries: &[PathBuf], games: &[Game]) {
    for path in libraries.iter().flat_map(|l| state_config_paths(l, games)) {
        match std::fs::remove_file(&path) {
            Ok(()) => tracing::info!("Removed {}", path.display()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("Couldn't remove {}: {e}", path.display()),
        }
    }
}

/// Takes in what games send until `stop` is set.
pub fn serve(
    listener: &TcpListener,
    token: &str,
    stop: &AtomicBool,
    maps: &Mutex<Maps>,
    report: &dyn Fn(GameEvent),
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    // One for each game, as both can be open.
    let mut readers = [(730, StateReader::default()), (570, StateReader::default())];
    while !stop.load(Ordering::Relaxed) {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let state = read_request(&mut stream).and_then(|body| serde_json::from_slice::<Value>(&body).ok());
        // The game waits for this before it sends more.
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let Some(state) = state else { continue };
        if state.pointer("/auth/token").and_then(Value::as_str) != Some(token) {
            continue;
        }
        let app = state.pointer("/provider/appid").and_then(Value::as_i64);
        if app == Some(730) {
            maps.lock().unwrap().set(Instant::now(), map_in(&state));
        }
        if let Some((_, reader)) = readers.iter_mut().find(|(id, _)| Some(*id) == app) {
            if let Some(event) = reader.read(Instant::now(), &state) {
                report(event);
            }
        }
    }
    Ok(())
}

/// The body of an HTTP request. `None` if it's too long, too slow or not one.
fn read_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(250))).ok()?;
    stream.set_write_timeout(Some(REQUEST_TIME)).ok()?;
    let start = Instant::now();
    let mut data = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut body = None;
    loop {
        if body.is_none() {
            if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&data[..end]).into_owned();
                let length = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok())?
                })?;
                if length > MAX_REQUEST {
                    return None;
                }
                body = Some((end + 4, length));
            }
        }
        if let Some((from, length)) = body {
            if data.len() >= from + length {
                return Some(data[from..from + length].to_vec());
            }
        }
        if start.elapsed() > REQUEST_TIME || data.len() > MAX_REQUEST + 8192 {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return None,
        }
    }
}

/// The picture to look for kills in.
#[derive(Clone)]
pub struct Sighting {
    pub eyes: Eyes,
    pub game: Game,
}

/// Looks for kills for as long as the recorder runs. `sighting` is empty while there's nothing to see.
pub fn watch_screen(sighting: &Mutex<Option<Sighting>>, report: &dyn Fn(GameEvent)) -> ! {
    let mut reader: Option<SightReader> = None;
    loop {
        let start = Instant::now();
        let current = sighting.lock().unwrap().clone();
        let Some(Sighting { eyes, game }) = current else {
            reader = None;
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        // Kept when only the capture starts over, or the kills still on screen would count again.
        if reader.as_ref().is_none_or(|r| r.game() != game) {
            reader = SightReader::new(game);
        }
        if let (Some(reader), Some(glimpse)) = (&mut reader, game.sign().and_then(|s| eyes.look(s))) {
            if let Some(event) = reader.read(Instant::now(), &glimpse) {
                report(event);
            }
        }
        std::thread::sleep(LOOK_EVERY.saturating_sub(start.elapsed()));
    }
}

/// Asks League of Legends twice a second while a match runs.
fn follow_league(stop: &AtomicBool, report: &dyn Fn(GameEvent)) {
    let ask = |what: &str| -> Option<Value> {
        let reply = ask_local_game(&Url::parse(&format!("{LEAGUE}{what}")).ok()?).ok()?;
        (reply.status == 200).then(|| serde_json::from_slice(&reply.body).ok())?
    };
    let is_open = || running_processes().iter().any(|p| p.exe.eq_ignore_ascii_case(Game::League.exe()));
    while !stop.load(Ordering::Relaxed) {
        if !is_open() {
            // Often enough to be there before anything happens in the match.
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        let mut reader = LeagueReader::default();
        let mut player = None;
        let mut asked = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            // The program stays open for one match. Its answers can pause while it loads.
            if asked.elapsed() > Duration::from_secs(5) {
                asked = Instant::now();
                if !is_open() {
                    break;
                }
            }
            if player.is_none() {
                player = ask("activeplayername").and_then(|name| Some(name.as_str()?.to_string()));
            }
            if let (Some(player), Some(events)) = (&player, ask("eventdata")) {
                reader.read(player, &events).into_iter().for_each(report);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}
