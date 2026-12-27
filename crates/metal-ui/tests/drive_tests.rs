//! The app's part of uploading to Google Drive, with a pretend sign-in and recorder. Nothing here
//! contacts Google.

use chrono::Utc;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_cloud::state::{state_path, AccountState, CloudClip, CloudState};
use metal_core::config::AppConfig;
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::{CaptureStatus, ClipMetadata, DriveActivity, DriveStatus};
use metal_daemon::ipc_server::run_ipc_server;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::drive::DriveBadge;
use metal_ui::ipc_client::BackgroundDaemonClient;
use metal_ui::qa_seed::{seed_qa_clips, show_qa_drive};
use metal_ui::share::secrets::{Secret, SecretKind, SecretStore};
use metal_ui::theme::apply_theme;
use metal_ui::views::library::{DriveFilter, DRIVE_FILTER_MENU};
use metal_ui::views::settings::SettingsSection;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};

const EMAIL: &str = "player@example.com";

struct Setup {
    app: MetalApp,
    ctx: egui::Context,
    dir: TempDir,
    /// Credential Manager can undo changes that are made at the same moment.
    _turn: MutexGuard<'static, ()>,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = self.app.secrets.delete(SecretKind::GoogleDrive);
    }
}

fn setup() -> Setup {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let mut app = MetalApp::new(Some(dir.path().into()));
    app.secrets = SecretStore::named(&format!("MetalTV-test-{}", uuid::Uuid::new_v4()));
    app.drive.available = true;
    Setup { app, ctx, dir, _turn }
}

fn texts(shape: &egui::Shape, found: &mut Vec<(String, Pos2)>) {
    match shape {
        egui::Shape::Text(t) => {
            found.push((t.galley.text().to_owned(), t.visual_bounding_rect().center()));
        }
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, found)),
        _ => {}
    }
}

impl Setup {
    /// Runs one frame, and returns every text in it with its place.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0)));
        let input = RawInput { screen_rect, events, ..Default::default() };
        let out = self.ctx.run(input, |c| self.app.render_ui(c));
        let mut found = vec![];
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
        found
    }

    fn shows(&mut self, text: &str) -> bool {
        self.frame(vec![]);
        // Titles are in capitals.
        let text = text.to_uppercase();
        self.frame(vec![]).iter().any(|(t, _)| t.to_uppercase().contains(&text))
    }

    fn expect(&mut self, text: &str) {
        let started = Instant::now();
        while !self.shows(text) {
            let there = self.frame(vec![]);
            assert!(started.elapsed().as_secs() < 10, "{text:?} isn't shown: {there:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn click_at(&mut self, pos: Pos2, button: PointerButton) {
        let event = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        self.frame(vec![]);
    }

    fn click(&mut self, text: &str) {
        self.expect(text);
        let at = self.frame(vec![]).into_iter().rfind(|(t, _)| t == text);
        self.click_at(at.unwrap_or_else(|| panic!("no {text:?} to click")).1, PointerButton::Primary);
    }

    fn open_card(&mut self) {
        self.app.route = ActiveRoute::Settings;
        self.app.settings_ui.active_section = SettingsSection::Share;
    }

    /// Opens the menu of the first clip in the library.
    fn open_menu(&mut self) {
        self.app.route = ActiveRoute::Library;
        self.frame(vec![]);
        self.click_at(Pos2::new(200.0, 220.0), PointerButton::Secondary);
        self.expect("Show in folder");
    }

    fn signed_in(&self) -> bool {
        self.app.secrets.load(SecretKind::GoogleDrive).unwrap().is_some()
    }

    /// Connects the app to a pretend recorder. Returns what the app tells it about Drive.
    fn recorder(&mut self, answer: IpcResponse, status: Arc<Mutex<DriveStatus>>) -> Receiver<IpcRequest> {
        let pipe = format!(r"\\.\pipe\metal-tv-test-{}", uuid::Uuid::new_v4().simple());
        let (tx, rx) = channel();
        let name = pipe.clone();
        std::thread::spawn(move || {
            run_ipc_server(&name, Arc::default(), |req| match req {
                IpcRequest::Ping => IpcResponse::Pong { version: env!("CARGO_PKG_VERSION").into() },
                IpcRequest::GetStatus => {
                    let drive = status.lock().unwrap().clone();
                    IpcResponse::Status {
                        status: Box::new(CaptureStatus {
                            drive,
                            daemon_elevated: metal_ui::win_shell::is_current_process_elevated(),
                            ..Default::default()
                        }),
                    }
                }
                IpcRequest::DriveChanged
                | IpcRequest::UploadClip { .. }
                | IpcRequest::UpdateConfig { .. } => {
                    let _ = tx.send(req);
                    answer.clone()
                }
                _ => IpcResponse::Ok,
            });
        });
        self.app.ipc = BackgroundDaemonClient::spawn(pipe, || Ok(()));
        rx
    }
}

fn told(rx: &Receiver<IpcRequest>) -> IpcRequest {
    rx.recv_timeout(Duration::from_secs(10)).expect("the recorder wasn't told")
}

#[test]
fn the_card_says_what_is_going_on() {
    let mut s = setup();
    s.open_card();
    for (state, shown, hidden) in [
        ("none", &["This copy of Metal TV can't connect"][..], &["Connect Google Drive"][..]),
        (
            "off",
            &["Connect Google Drive", "Every new clip is uploaded in full quality", "Only you can see it", "parts you've hidden"],
            &["Disconnect"],
        ),
        ("connecting", &["Connected", "Connecting…", "Disconnect"], &["Connect Google Drive"]),
        ("idle", &[EMAIL, "Everything is uploaded.", "stays there"], &["still to upload"]),
        ("uploading", &[EMAIL, "Uploading Final Ring Wipe (42%)", "3 clips still to upload", "9.8 GB of 15 GB used"], &[]),
        ("favorites", &["All new favorites are uploaded.", "9.8 GB of 15 GB used"], &["almost full"]),
        ("low", &["12.4 GB of 15 GB used", "almost full: 2.6 GB left, and uploads stop at 2 GB"], &["Stopped"]),
        ("no-limit", &["9.8 GB used"], &[" of ", "almost full"]),
        ("waiting", &["Waiting until your game closes."], &["Stopped"]),
        ("stopped", &["Stopped. Google Drive is almost full.", "Disconnect"], &["Connect Again"]),
        ("signed-out", &["The sign-in no longer works.", "Connect Again", "Disconnect"], &[]),
    ] {
        show_qa_drive(&mut s.app, state, &s.ctx);
        for text in shown {
            assert!(*text == "Connected" || s.shows(text), "{state} doesn't say {text:?}");
        }
        for text in hidden {
            assert!(!s.shows(text), "{state} says {text:?}");
        }
    }
    s.app.ipc = BackgroundDaemonClient::disabled();
    s.expect("The recorder isn't running");
}

#[test]
fn connecting_and_disconnecting_work_without_saving_settings() {
    let mut s = setup();
    let status = Arc::new(Mutex::new(DriveStatus::default()));
    let seen = s.recorder(IpcResponse::Ok, Arc::clone(&status));
    s.app.drive.sign_in = |_, _, _| Err("Access to Google Drive wasn't allowed.".into());
    s.open_card();
    s.click("Connect Google Drive");
    s.expect("Access to Google Drive wasn't allowed.");
    assert!(!s.app.drive.connected && !s.app.drive.is_waiting());

    s.app.drive.sign_in =
        |secrets, _, _| secrets.save(SecretKind::GoogleDrive, &Secret("made-up".into()));
    s.click("Connect Google Drive");
    assert_eq!(told(&seen), IpcRequest::DriveChanged);
    *status.lock().unwrap() =
        DriveStatus { email: Some(EMAIL.into()), activity: DriveActivity::Idle, ..Default::default() };
    s.expect(EMAIL);
    assert!(s.signed_in());
    while seen.try_recv().is_ok() {}

    s.click("Disconnect");
    assert_eq!(told(&seen), IpcRequest::DriveChanged);
    assert!(!s.signed_in());
    s.expect("Disconnected. What's on Google Drive stays there.");
    s.expect("Connect Google Drive");
    assert!(!s.app.config_path.exists(), "the settings weren't saved");
}

#[test]
fn a_sign_in_that_is_cancelled_is_not_kept() {
    let mut s = setup();
    // The user agrees in the browser just after clicking Cancel.
    s.app.drive.sign_in = |secrets, _, keep_waiting| {
        while keep_waiting() {
            std::thread::sleep(Duration::from_millis(5));
        }
        secrets.save(SecretKind::GoogleDrive, &Secret("made-up".into()))
    };
    s.open_card();
    s.click("Connect Google Drive");
    s.expect("Sign in to Google in your browser.");
    assert!(s.app.drive.is_waiting(), "the window goes on");
    s.click("Cancel");
    s.expect("Connect Google Drive");
    assert!(!s.signed_in() && !s.app.drive.connected);
    assert_eq!(s.app.drive.message, None);
}

#[test]
fn right_click_asks_the_recorder_to_upload() {
    let mut s = setup();
    let (id, path) = (s.app.clips[0].id.clone(), s.app.clips[0].file_path.clone());
    s.open_menu();
    assert!(!s.shows("Upload to Google Drive"), "not connected");
    s.click_at(Pos2::new(700.0, 560.0), PointerButton::Primary);

    // No recorder.
    s.app.drive.connected = true;
    s.open_menu();
    s.click("Upload to Google Drive");
    s.expect("The recorder can't be reached");

    let status = Arc::new(Mutex::new(DriveStatus {
        activity: DriveActivity::Waiting { why: "until your game closes".into() },
        ..Default::default()
    }));
    let seen = s.recorder(IpcResponse::Ok, Arc::clone(&status));
    s.open_menu();
    s.click("Upload to Google Drive");
    assert_eq!(told(&seen), IpcRequest::UploadClip { path });
    s.expect("Added to your Google Drive uploads.");

    // The recorder says it's done.
    let done = CloudClip { done: true, ..Default::default() };
    let account = AccountState {
        email: EMAIL.into(),
        since: Utc::now(),
        folder: None,
        clips: [(id.clone(), done)].into(),
    };
    let cloud = CloudState { current: Some("1".into()), accounts: [("1".into(), account)].into(), ..Default::default() };
    cloud.save(&state_path(&s.dir.path().join("config.toml"))).unwrap();
    status.lock().unwrap().version = 1;
    let started = Instant::now();
    while !s.app.drive.has_copy(&id) {
        assert!(started.elapsed().as_secs() < 10, "cloud.json wasn't read again");
        s.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    s.app.notice = None;
    s.open_menu();
    s.click("On Google Drive");
    assert!(seen.recv_timeout(Duration::from_millis(200)).is_err(), "it's there already");
}

#[test]
fn what_the_recorder_refuses_is_said() {
    let mut s = setup();
    s.app.drive.connected = true;
    let refused = IpcResponse::Error { message: "The file is gone".into() };
    let _seen = s.recorder(refused, Arc::default());
    s.open_menu();
    s.click("Upload to Google Drive");
    s.expect("This clip can't be uploaded: The file is gone");
}

#[test]
fn deleting_closing_and_stopping_say_what_happens_on_drive() {
    let mut s = setup();
    s.app.pending_delete = Some(s.app.clips[0].id.clone());
    s.expect("Delete this clip?");
    assert!(!s.shows("Google Drive"));
    show_qa_drive(&mut s.app, "uploading", &s.ctx);
    s.expect("The copy on Google Drive stays there.");
    // Also once disconnected: the copy is still there.
    s.app.drive.connected = false;
    s.app.drive.cloud.current = None;
    s.expect("The copy on Google Drive stays there.");
    s.app.pending_delete = Some(s.app.clips[1].id.clone());
    s.frame(vec![]);
    assert!(!s.shows("The copy on Google Drive"), "this one isn't there");
    s.app.pending_delete = None;

    s.app.ask_quit = true;
    s.expect("Still to upload to Google Drive: 3 clips. That goes on next time.");
    show_qa_drive(&mut s.app, "idle", &s.ctx);
    s.frame(vec![]);
    assert!(!s.shows("Still to upload"));
    s.app.ask_quit = false;

    // Said once, on any screen.
    s.app.notice = None;
    show_qa_drive(&mut s.app, "signed-out", &s.ctx);
    s.expect("Uploads to Google Drive stopped, because the sign-in no longer works.");
    s.app.notice = None;
    assert!(!s.shows("no longer works"));
}

#[test]
fn the_switches_are_saved_straight_away_and_alone() {
    type Read = fn(&mut AppConfig) -> &mut bool;
    let switches: [(&str, Read); 2] = [
        ("Upload Only the Videos", |c| &mut c.drive_videos_only),
        ("Upload Favorites Only", |c| &mut c.drive_favorites_only),
    ];
    for (label, switch) in switches {
        let mut s = setup();
        s.app.config.save_atomic(&s.app.config_path).unwrap();
        let before = s.app.config.clone();
        let seen = s.recorder(IpcResponse::Ok, Arc::default());
        // Being changed on the settings page, and not saved yet.
        s.app.config.fps = before.fps + 1;
        s.open_card();
        s.expect(label);
        let shown = s.frame(vec![]);
        let y = shown.iter().find(|(t, _)| t == label).unwrap().1.y;
        // The switch is at the right end of its row, wherever that is.
        for x in (600..1240).step_by(12) {
            if !*switch(&mut s.app.config) {
                s.click_at(Pos2::new(x as f32, y), PointerButton::Primary);
            }
        }
        assert!(*switch(&mut s.app.config), "{label:?} can't be clicked");

        let mut wanted = before.clone();
        *switch(&mut wanted) = true;
        assert_eq!(told(&seen), IpcRequest::UpdateConfig { config: Box::new(wanted.clone()) });
        assert_eq!(AppConfig::load_or_default(&s.app.config_path).unwrap(), wanted);
        assert_eq!(s.app.config.fps, before.fps + 1, "what's being changed stays as it is");
    }
}

#[test]
fn each_clip_says_how_it_stands_with_drive() {
    let mut s = setup();
    show_qa_drive(&mut s.app, "uploading", &s.ctx);
    s.app.route = ActiveRoute::Library;
    let badges = |s: &Setup| s.app.clips.iter().map(|c| s.app.drive.badge(c)).collect::<Vec<_>>();
    let uploading = Some(DriveBadge::Uploading { percent: 42 });
    let (done, waiting, failed) = (Some(DriveBadge::Done), Some(DriveBadge::Waiting), Some(DriveBadge::Failed));
    for grid in [true, false] {
        s.app.filter.grid_mode = grid;
        assert!(s.shows("42%"));
    }
    assert_eq!(badges(&s), [done, uploading, waiting, None, failed, waiting]);

    // A new clip waits before the recorder has listed it, unless only favorites upload.
    let mut new = ClipMetadata { id: "new".into(), made_by_us: true, created_at: Utc::now(), ..Default::default() };
    assert_eq!(s.app.drive.badge(&new), waiting);
    s.app.drive.cloud.favorites_only = true;
    assert_eq!(s.app.drive.badge(&new), None);
    new.favorite = true;
    assert_eq!(s.app.drive.badge(&new), waiting);

    // An older recorder doesn't say which clip it is.
    let activity = DriveActivity::Uploading { title: "Final Ring Wipe".into(), percent: 42, clip: String::new() };
    let drive = DriveStatus { activity, ..Default::default() };
    s.app.ipc = BackgroundDaemonClient::pretending(CaptureStatus { drive, ..Default::default() });
    s.frame(vec![]);
    assert_eq!(badges(&s)[1], waiting);

    show_qa_drive(&mut s.app, "uploading", &s.ctx);
    s.app.drive.connected = false;
    assert!(!s.shows("42%"));
}

#[test]
fn the_library_can_be_filtered_by_what_is_on_drive() {
    let mut s = setup();
    show_qa_drive(&mut s.app, "idle", &s.ctx);
    s.app.route = ActiveRoute::Library;
    let (there, other) = ("Ascent 1v4 Clutch", "Final Ring Wipe");
    let menu = egui::Id::new(DRIVE_FILTER_MENU);
    for (choice, shown) in [
        ("On Google Drive", [true, false]),
        ("Not on Google Drive", [false, true]),
        ("All Clips", [true, true]),
        ("On Google Drive", [true, false]),
    ] {
        s.ctx.memory_mut(|m| m.open_popup(menu));
        s.click(choice);
        assert_eq!([s.shows(there), s.shows(other)], shown, "{choice}");
    }

    s.app.drive.cloud.accounts.clear();
    s.click("Clear Filters");
    assert_eq!(s.app.filter.drive, DriveFilter::All);
    assert!(s.shows(there) && s.shows(other));

    s.app.filter.drive = DriveFilter::There;
    s.expect("No clips match");
    s.app.drive.connected = false;
    assert!(s.shows(there) && s.shows(other), "nothing is left hidden once it's disconnected");
    s.app.drive.connected = true;
    assert!(s.shows(there), "and it's off after connecting again");
}
