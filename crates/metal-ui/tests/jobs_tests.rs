//! The job queue with real exports, and uploads to fake servers on this PC.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, ViewportEvent, ViewportId};
use metal_core::config::{AppConfig, ToastCorner};
use metal_core::edit::{BlurBox, BlurStyle, EditList};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, ExportTarget, TrackKind};
use metal_core::share::{ShareConfig, ShareService};
use metal_core::traits::LibraryStore;
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::jobs::{Desktop, JobQueue, JobState, JobView, Then};
use metal_ui::share::secrets::{Secret, SecretStore};
use metal_ui::theme::apply_theme;
use metal_ui::tray::TrayCommand;
use metal_ui::views::details::ClipEdit;
use metal_ui::views::settings::SettingsSection;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};

const TOKEN: &str = "sEcReT-tOkEn-12345";

/// Everything the jobs would have put on the clipboard or screen. Filled by every test here, so
/// each looks for its own text.
static OUTSIDE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn fake_desktop() -> Desktop {
    Desktop {
        copy_text: |text| {
            OUTSIDE.lock().unwrap().push(format!("text {text}"));
            Ok(())
        },
        copy_files: |files| {
            OUTSIDE.lock().unwrap().extend(files.iter().map(|f| format!("file {}", f.display())));
            Ok(())
        },
        drag_files: |_| {},
        over_another_window: || false,
        recycle: |_| Err(std::io::Error::other("not in this test")),
        show_file: |file| {
            OUTSIDE.lock().unwrap().push(format!("shown {}", file.display()));
            Ok(())
        },
        toast: |_: ToastCorner, title, subtitle, _, failed| {
            OUTSIDE.lock().unwrap().push(format!("toast {title}|{subtitle}|{failed}"));
        },
        play: |_, sound| OUTSIDE.lock().unwrap().push(format!("sound {sound:?}")),
    }
}

fn happened(text: &str) -> bool {
    OUTSIDE.lock().unwrap().iter().any(|t| t.contains(text))
}

struct Setup {
    app: MetalApp,
    ctx: egui::Context,
    dir: TempDir,
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.app.jobs.cancel_all();
        let _ = self.app.secrets.delete(ShareService::Http);
    }
}

/// The app with one real clip, `secs` long, open in the viewer.
fn setup(title: &str, secs: u32) -> Setup {
    let dir = tempdir().unwrap();
    let video = dir.path().join("clip.mp4");
    let ffmpeg = metal_ffmpeg::discovery::discover_ffmpeg().expect("ffmpeg.exe required").ffmpeg;
    let made = std::process::Command::new(ffmpeg)
        .args(["-loglevel", "error", "-f", "lavfi", "-i"])
        .arg(format!("testsrc2=duration={secs}:size=1280x720:rate=60"))
        .args(["-f", "lavfi", "-i"])
        .arg(format!("sine=duration={secs}"))
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
        .arg(&video)
        .status()
        .unwrap();
    assert!(made.success());
    let clip = ClipMetadata {
        id: "clip".into(),
        title: title.into(),
        game: "VALORANT".into(),
        created_at: chrono::Utc::now(),
        duration_secs: f64::from(secs),
        file_path: video,
        tracks: vec![AudioTrack::new(TrackKind::Game, 0)],
        tags: vec!["ace".into()],
        note: "Only for me".into(),
        favorite: true,
        made_by_us: true,
        ..ClipMetadata::default()
    };
    FsLibraryStore::new(dir.path().into()).save_sidecar(&clip).unwrap();

    let mut app = MetalApp::new(Some(dir.path().into()));
    app.secrets = SecretStore::named(&format!("MetalTV-test-{}", uuid::Uuid::new_v4()));
    app.jobs = JobQueue::new(app.secrets.clone(), fake_desktop());
    app.open_clip_viewer("clip");
    let viewer = app.viewer.as_mut().unwrap();
    viewer.target = ExportTarget::Original;
    viewer.playing = false;
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    Setup { app, ctx, dir }
}

impl Setup {
    fn frame(&mut self, events: Vec<Event>, closing: bool) -> Vec<ViewportCommand> {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
            events,
            ..Default::default()
        };
        if closing {
            input.viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
        }
        let mut out = self.ctx.run(input, |c| self.app.render_ui(c));
        out.viewport_output.remove(&ViewportId::ROOT).map(|v| v.commands).unwrap_or_default()
    }

    fn click(&mut self, pos: Pos2) -> Vec<ViewportCommand> {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)], false);
        self.frame(vec![button(true)], false);
        self.frame(vec![button(false)], false)
    }

    /// Runs frames until the newest job is as `wanted`, as the app would.
    fn wait(&mut self, wanted: impl Fn(&JobView) -> bool) -> JobView {
        let started = Instant::now();
        loop {
            self.frame(vec![], false);
            let last = self.app.jobs.list().last().cloned();
            if let Some(job) = last.as_ref().filter(|j| wanted(j)) {
                return job.clone();
            }
            assert!(started.elapsed().as_secs() < 60, "stuck at {last:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn share_to(&mut self, url: String) {
        self.app.config.share = ShareConfig {
            service: ShareService::Http,
            http_url: url,
            ..ShareConfig::default()
        };
        self.app.secrets.save(ShareService::Http, &Secret(TOKEN.into())).unwrap();
    }

    fn exports(&self) -> Vec<PathBuf> {
        let files = std::fs::read_dir(self.dir.path().join("exports")).into_iter().flatten();
        files.map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "mp4")).collect()
    }
}

fn ended(job: &JobView) -> bool {
    !job.is_active()
}

/// Answers each connection with the next status, after `read` bytes of the body.
fn server(replies: Vec<(&'static str, usize)>) -> (String, std::thread::JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/upload", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut bodies = vec![];
        for (status, limit) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let len = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap();
            let mut body = vec![0; len.parse::<usize>().unwrap().min(limit)];
            stream.read_exact(&mut body).unwrap();
            bodies.push(body);
            if !status.is_empty() {
                let link = r#"{"url":"https://clips.example/42"}"#;
                write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{link}", link.len()).unwrap();
            }
        }
        bodies
    });
    (url, thread)
}

#[test]
fn an_export_is_saved_listed_and_not_a_favorite() {
    let mut s = setup("Saved", 2);
    s.app.export_current_clip(Then::Keep);
    let job = s.wait(ended);
    assert!(matches!(&job.state, JobState::Done { link: None, .. }), "{job:?}");
    let started = Instant::now();
    while s.app.clips.len() < 2 && started.elapsed().as_secs() < 5 {
        s.frame(vec![], false);
        std::thread::sleep(Duration::from_millis(10));
    }
    let export = s.app.clips.iter().find(|c| c.id != "clip").unwrap();
    assert_eq!(export.title, "Saved (export)");
    assert!(export.made_by_us && export.tags == ["ace"]);
    assert_eq!(export.note, "", "a copy that's made to be shared leaves the note behind");
    assert!(!export.favorite, "or the storage limit could never remove it");
    assert!(!happened("Saved"), "nothing copied or announced");
}

#[test]
fn queued_exports_run_in_turn_and_never_share_a_name() {
    let mut s = setup("Twice", 2);
    s.app.export_current_clip(Then::CopyFile);
    s.app.export_current_clip(Then::CopyFile);
    s.wait(|j| ended(j) && j.id == 2);
    assert_eq!(s.exports().len(), 2);
    assert!(happened("Twice_export.mp4") && happened("Twice_export (2).mp4"));
}

#[test]
fn cancelling_an_export_leaves_nothing_behind_and_it_can_run_again() {
    let mut s = setup("Cancelled", 20);
    // Encoding takes long enough to be interrupted.
    s.app.viewer.as_mut().unwrap().target = ExportTarget::Discord50Mb;
    s.app.export_current_clip(Then::Keep);
    s.app.export_current_clip(Then::Keep);
    let running = |j: &JobView| matches!(j.state, JobState::Running { fraction, .. } if fraction > 0.0);
    while !s.app.jobs.list().first().is_some_and(running) {
        std::thread::sleep(Duration::from_millis(5));
    }
    s.app.edit_clip("clip", ClipEdit::Title("Moved".into()));
    assert!(s.app.notice.take().is_some(), "the file can't move while it's being exported");
    s.app.jobs.cancel_all();
    s.wait(ended);
    while s.app.jobs.busy() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(s.app.jobs.list().iter().all(|j| j.state == JobState::Cancelled));
    assert!(s.exports().is_empty());

    s.app.viewer.as_mut().unwrap().target = ExportTarget::Original;
    let id = s.app.jobs.list()[1].id;
    s.app.jobs.retry(id, &ShareConfig::default());
    s.wait(|j| matches!(j.state, JobState::Done { .. }));
    assert_eq!(s.exports().len(), 1);
}

#[test]
fn an_interrupted_upload_is_tried_again_with_the_same_export() {
    let mut s = setup("Upload me", 3);
    let (url, server) = server(vec![("", 1000), ("201 Created", usize::MAX)]);
    s.share_to(url);
    s.app.share_current_clip();
    let job = s.wait(ended);
    let JobState::Failed(why) = &job.state else { panic!("{job:?}") };
    assert!(why.contains("was lost") && !format!("{job:?}").contains(TOKEN));
    assert!(happened("toast Upload failed|") && !happened("text https://clips.example/42"));
    let exports = s.exports();
    assert_eq!(exports.len(), 1);

    s.app.jobs.retry(job.id, &s.app.config.share.clone());
    let job = s.wait(ended);
    let JobState::Done { link: Some(link), .. } = &job.state else { panic!("{job:?}") };
    assert_eq!(link, "https://clips.example/42");
    assert!(happened("text https://clips.example/42") && happened("toast Link copied|Upload me|false"));
    assert!(happened("sound Failed") && happened("sound Uploaded"));
    assert_eq!(s.exports(), exports, "not exported twice");
    let sent = server.join().unwrap().pop().unwrap();
    assert_eq!(sent, std::fs::read(&exports[0]).unwrap(), "the export is what was uploaded");
    assert_ne!(sent, std::fs::read(s.dir.path().join("clip.mp4")).unwrap());
}

const CLOSE: Pos2 = Pos2::new(1253.0, 25.0);

/// Clicks a button of the question whether to quit. Tries each height, as the buttons move with
/// the length of the text.
fn answer(s: &mut Setup, x: f32) {
    for y in [390.0, 400.0, 410.0, 420.0, 430.0] {
        if s.app.ask_quit {
            s.click(Pos2::new(x, y));
        }
    }
    assert!(!s.app.ask_quit, "the button wasn't where it was expected");
}
const KEEP_RUNNING: f32 = 650.0;
const QUIT_ANYWAY: f32 = 780.0;

#[test]
fn the_x_hides_in_the_tray_and_quit_is_in_its_menu() {
    let mut s = setup("Idle", 1);
    s.app.tray.active = true;
    let hides = |c: &Vec<ViewportCommand>| c.last() == Some(&ViewportCommand::Visible(false));
    let notices = || OUTSIDE.lock().unwrap().iter().filter(|t| t.contains("Still running in the tray")).count();
    s.app.viewer.as_mut().unwrap().playing = true;
    assert!(hides(&s.click(CLOSE)) && !s.app.ask_quit);
    assert!(!s.app.viewer.as_ref().unwrap().playing, "nothing plays on unseen");
    // Alt+F4 does the same.
    let sent = s.frame(vec![], true);
    assert!(sent.contains(&ViewportCommand::CancelClose) && hides(&sent));
    assert_eq!(notices(), 1, "said once");
    assert!(AppConfig::load_or_default(&s.app.config_path).unwrap().tray_notice_shown);

    s.app.tray.push_command(TrayCommand::Quit);
    assert!(s.frame(vec![], false).contains(&ViewportCommand::Close));
    assert!(!s.frame(vec![], true).contains(&ViewportCommand::CancelClose), "it really closes");
}

#[test]
fn the_x_quits_if_set_to_or_without_a_tray_icon() {
    for (tray, close_quits) in [(true, true), (false, false)] {
        let mut s = setup("Idle", 1);
        s.app.tray.active = tray;
        s.app.config.close_quits = close_quits;
        s.app.saved_config = s.app.config.clone();
        assert!(s.click(CLOSE).contains(&ViewportCommand::Close));
        assert!(!s.frame(vec![], true).contains(&ViewportCommand::CancelClose));
    }
}

#[test]
fn quitting_while_a_job_runs_asks_first() {
    let mut s = setup("Busy", 20);
    s.app.tray.active = true;
    s.app.saved_config.tray_notice_shown = true; // Another test counts the notices.
    s.app.config = s.app.saved_config.clone();
    s.app.viewer.as_mut().unwrap().target = ExportTarget::Discord50Mb;
    s.app.export_current_clip(Then::Keep);
    s.click(CLOSE);
    assert!(s.app.jobs.busy() && !s.app.ask_quit, "hiding doesn't stop it");

    s.app.tray.push_command(TrayCommand::Quit);
    assert!(s.frame(vec![], false).contains(&ViewportCommand::Visible(true)));
    assert!(s.app.ask_quit);
    answer(&mut s, KEEP_RUNNING);
    assert!(s.app.jobs.busy());
    s.app.tray.push_command(TrayCommand::Quit);
    s.frame(vec![], false);
    answer(&mut s, QUIT_ANYWAY);
    let started = Instant::now();
    while !s.frame(vec![], false).contains(&ViewportCommand::Close) {
        assert!(started.elapsed().as_secs() < 5);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!s.frame(vec![], true).contains(&ViewportCommand::CancelClose));
    assert!(s.exports().is_empty(), "the half-made export is gone");
}

#[test]
fn saving_settings_puts_the_secret_only_in_credential_manager() {
    let mut s = setup("Settings", 1);
    s.app.route = ActiveRoute::Settings;
    s.app.settings_ui.active_section = SettingsSection::Share;
    s.app.config.share.service = ShareService::Discord;
    s.frame(vec![], false);
    let webhook = format!("https://discord.com/api/webhooks/111/{TOKEN}");
    s.app.settings_ui.secret_draft = Secret(format!(" {webhook}\n"));
    assert!(!format!("{:?}{:?}", s.app.settings_ui, s.app.config).contains(TOKEN));

    // "Save Settings", in the lower right corner.
    s.click(Pos2::new(1180.0, 729.0));
    let stored = s.app.secrets.load(ShareService::Discord);
    s.app.secrets.delete(ShareService::Discord).unwrap();
    assert_eq!(stored, Ok(Some(Secret(webhook))));
    assert_eq!(s.app.settings_ui.secret_draft, Secret::default(), "the field never shows it again");
    assert!(s.app.settings_ui.secret_saved && s.app.share_problem.is_none());
    for file in std::fs::read_dir(s.dir.path()).unwrap().map(|f| f.unwrap().path()) {
        if file.is_file() {
            let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
            assert!(!text.contains(TOKEN), "{}", file.display());
        }
    }
    let config = std::fs::read_to_string(&s.app.config_path).unwrap();
    assert!(config.contains("service = \"discord\""));
}

#[test]
fn hiding_something_after_an_export_makes_a_new_one_before_it_is_uploaded() {
    use metal_core::edit::{BlurBox, BlurStyle, EditList};
    let mut s = setup("Hidden later", 2);
    let exports = s.dir.path().join("exports");
    std::fs::create_dir_all(&exports).unwrap();
    let left_by_a_crash = exports.join("old_export.part");
    std::fs::write(&left_by_a_crash, b"half").unwrap();

    let (url, server) = server(vec![("400 Bad Request", usize::MAX), ("200 OK", usize::MAX)]);
    s.share_to(url);
    s.app.share_current_clip();
    let job = s.wait(ended);
    assert!(matches!(job.state, JobState::Failed(_)), "{:?}", job.state);
    assert!(!left_by_a_crash.exists());
    let first = s.exports();
    assert_eq!(first.len(), 1);

    let whole = BlurBox { x: 0.0, y: 0.0, w: 1.0, h: 1.0, style: BlurStyle::Solid };
    let video = s.dir.path().join("clip.mp4");
    EditList { blur: vec![whole], ..EditList::default() }.save(&video).unwrap();
    s.app.jobs.retry(job.id, &s.app.config.share);
    let job = s.wait(ended);
    assert!(matches!(job.state, JobState::Done { link: Some(_), .. }), "{:?}", job.state);

    let bodies = server.join().unwrap();
    let second = s.exports().into_iter().find(|p| !first.contains(p)).expect("exported again");
    assert_eq!(bodies[1], std::fs::read(second).unwrap(), "the one with it hidden was uploaded");
    assert_ne!(bodies[0], bodies[1]);
}

#[test]
fn a_gif_is_copied_and_an_unreadable_edit_stops_everything() {
    use metal_core::edit::EditList;
    use metal_ffmpeg::animation::AnimationFormat;
    let mut s = setup("Moving", 2);
    s.app.queue_export(Then::CopyFile, Some(AnimationFormat::Gif));
    let job = s.wait(ended);
    assert!(matches!(&job.state, JobState::Done { message, .. } if message.starts_with("GIF")), "{:?}", job.state);
    assert!(happened("Moving_export.gif"));
    assert!(s.exports().is_empty(), "it isn't listed as a video");

    std::fs::write(EditList::path_for(&s.dir.path().join("clip.mp4")), "{").unwrap();
    s.app.export_current_clip(Then::CopyFile);
    let job = s.wait(ended);
    assert!(matches!(job.state, JobState::Failed(_)), "{:?}", job.state);
    assert!(!happened("Moving_export.mp4"));
}

/// Mutes the game's sound in a clip's saved edit.
fn mute(video: &Path) {
    use metal_core::edit::{EditList, TrackVolume};
    let volumes = vec![TrackVolume { kind: TrackKind::Game, gain: 1.0, muted: true }];
    EditList { volumes, ..EditList::load(video).unwrap() }.save(video).unwrap();
}

/// The loudest moment of a video, from 0 to 1.
fn loudest(video: &Path) -> f32 {
    let ffmpeg = metal_ffmpeg::discovery::discover_ffmpeg().unwrap().ffmpeg;
    let args = ["-map", "0:a:0", "-f", "f32le", "-"];
    let out = std::process::Command::new(ffmpeg).arg("-i").arg(video).args(args).output().unwrap();
    assert!(out.status.success() && out.stdout.len() > 100_000);
    let samples = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap()).abs());
    samples.fold(0.0, f32::max)
}

#[test]
fn muting_after_an_export_makes_a_new_one_before_it_is_uploaded() {
    let mut s = setup("Muted later", 2);
    let (video, joined) = (s.dir.path().join("clip.mp4"), s.dir.path().join("joined.mp4"));
    std::fs::copy(&video, &joined).unwrap();
    // Only the joined clip is in it, and still what the open clip mutes goes for it too.
    s.app.viewer.as_mut().unwrap().edit.segments = vec![metal_core::edit::Segment::new(&joined, 0.0, 2.0)];
    let bad = ("400 Bad Request", usize::MAX);
    let (url, server) = server(vec![bad, ("200 OK", usize::MAX)]);
    s.share_to(url);
    s.app.share_current_clip();
    let job = s.wait(ended);
    assert!(matches!(job.state, JobState::Failed(_)), "{:?}", job.state);
    let first = s.exports().pop().unwrap();
    assert!(loudest(&first) > 0.05);

    mute(&video);
    s.app.jobs.retry(job.id, &s.app.config.share);
    let job = s.wait(ended);
    assert!(matches!(job.state, JobState::Done { link: Some(_), .. }), "{:?}", job.state);
    let second = s.exports().into_iter().find(|p| *p != first).expect("exported again");
    assert_eq!(server.join().unwrap()[1], std::fs::read(&second).unwrap());
    assert!(loudest(&second) < 0.001);
}

#[test]
fn a_clip_muted_and_copied_at_once_goes_out_silent_the_first_time() {
    let mut s = setup("Quick", 2);
    let clip = s.app.clips[0].clone();
    s.app.export_current_clip(Then::Keep);
    s.wait(ended);
    let loud = s.exports().pop().unwrap();
    assert_eq!(s.app.shareable_file(&clip), Some(clip.file_path.clone()));

    // Not saved yet: neither the original nor the export from before may be shown.
    s.app.viewer.as_mut().unwrap().tracks[0].muted = true;
    assert_eq!(s.app.shareable_file(&clip), None);
    s.app.export_current_clip(Then::CopyFile);
    mute(&clip.file_path);
    let job = s.wait(|j| ended(j) && j.id == 2);
    assert!(matches!(job.state, JobState::Done { .. }), "{:?}", job.state);
    s.frame(vec![], false);
    let shown = s.app.shareable_file(&clip).expect("the silent export");
    assert!(shown != loud && loudest(&shown) < 0.001);
    assert!(happened(&format!("file {}", shown.display())));

    // Turned up again here, but the saved edit still mutes it.
    s.app.viewer.as_mut().unwrap().tracks[0].muted = false;
    assert_eq!(s.app.shareable_file(&clip), Some(shown));
}

#[test]
fn an_export_from_before_a_joined_clip_was_muted_is_not_shown_or_copied() {
    let mut s = setup("Joined", 2);
    let (clip, joined) = (s.app.clips[0].clone(), s.dir.path().join("joined.mp4"));
    std::fs::copy(&clip.file_path, &joined).unwrap();
    let vs = s.app.viewer.as_mut().unwrap();
    vs.edit.segments = [&clip.file_path, &joined].map(|v| metal_core::edit::Segment::new(v, 0.0, 2.0)).into();
    // At 0%, so only an export can be shared.
    vs.tracks.push(AudioTrack { gain: 0.0, ..AudioTrack::new(TrackKind::Mic, 1) });
    s.app.export_current_clip(Then::Keep);
    s.wait(ended);
    s.frame(vec![], false);
    assert!(s.app.shareable_file(&clip).is_some());
    mute(&joined);
    assert_eq!(s.app.shareable_file(&clip), None);
}

#[test]
fn an_upload_is_not_tried_again_once_its_clip_was_renamed() {
    let mut s = setup("Before", 2);
    let (url, server) = server(vec![("400 Bad Request", usize::MAX)]);
    s.share_to(url);
    s.app.share_current_clip();
    let job = s.wait(ended);
    server.join().unwrap();
    // Its edit moves along, so there's no telling any more what the export has to leave out.
    assert!(s.app.edit_clip("clip", ClipEdit::Title("After".into())));
    s.app.jobs.retry(job.id, &s.app.config.share);
    let job = s.wait(ended);
    assert!(matches!(&job.state, JobState::Failed(why) if why.contains("renamed")), "{:?}", job.state);
}

#[test]
fn an_older_export_cannot_be_shared_once_its_clip_is_muted() {
    use metal_core::edit::EditList;
    let mut s = setup("Older", 2);
    let clip = s.app.clips[0].file_path.clone();
    s.app.export_current_clip(Then::Keep);
    s.wait(ended);
    s.app.refresh_library();
    let export = s.app.clips.iter().find(|c| c.title == "Older (export)").unwrap().clone();
    let open = |s: &mut Setup| {
        s.app.open_clip_viewer(&export.id);
        let vs = s.app.viewer.as_mut().unwrap();
        (vs.target, vs.playing) = (ExportTarget::Original, false);
    };
    open(&mut s);
    assert_eq!(s.app.shareable_file(&export), Some(export.file_path.clone()));

    // Exported again it still has the sound, so that doesn't get around it.
    s.app.export_current_clip(Then::Keep);
    s.wait(ended);
    mute(&clip);
    assert_eq!(s.app.shareable_file(&export), None);
    s.app.export_current_clip(Then::CopyFile);
    let job = s.wait(|j| j.id == 3 && ended(j));
    assert!(matches!(&job.state, JobState::Failed(why) if why.contains("older export")), "{:?}", job.state);
    let again = s.exports().into_iter().filter(|f| FsLibraryStore::private_since(f).is_some()).count();
    assert_eq!(again, 2, "the export of the export follows the clip too");

    EditList::default().save(&clip).unwrap();
    s.app.export_current_clip(Then::CopyFile);
    let job = s.wait(|j| j.id == 4 && ended(j));
    assert!(matches!(job.state, JobState::Done { .. }), "{:?}", job.state);
}

#[test]
fn videos_from_elsewhere_are_copied_into_the_library() {
    let mut s = setup("Here already", 1);
    let elsewhere = tempdir().unwrap();
    let ffmpeg = metal_ffmpeg::discovery::discover_ffmpeg().unwrap().ffmpeg;
    let make = |name: &str, how: &[&str]| {
        let file = elsewhere.path().join(name);
        let made = std::process::Command::new(&ffmpeg)
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=duration=2:size=321x241:rate=30"])
            .args(["-f", "lavfi", "-i", "sine=duration=2"])
            .args(how)
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success(), "{name}");
        file
    };
    // An old kind of video with an odd size and raw sound has to be converted. The other only
    // gets another container, with both of its sound tracks.
    let old = make("Été 東京.avi", &["-c:v", "mjpeg", "-c:a", "pcm_s16le"]);
    let two = ["-vf", "crop=320:240", "-map", "0", "-map", "1", "-map", "1", "-c:v", "libx264", "-c:a", "aac"];
    let new = make("Ace.mkv", &two);
    let text = elsewhere.path().join("notes.txt");
    std::fs::write(&text, "no video").unwrap();
    let before = std::fs::read(&old).unwrap();

    s.app.import(vec![old.clone(), new, text, s.dir.path().join("clip.mp4")]);
    assert!(s.app.notice.as_deref().unwrap().starts_with("2 of 4 files"), "{:?}", s.app.notice);
    let start = std::time::Instant::now();
    while s.app.jobs.busy() {
        assert!(start.elapsed().as_secs() < 60, "{:?}", s.app.jobs.list());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let states: Vec<_> = s.app.jobs.list().into_iter().map(|j| j.state).collect();
    assert!(states.iter().all(|j| matches!(j, JobState::Done { .. })), "{states:?}");

    s.app.refresh_library();
    let found = |title: &str| s.app.clips.iter().find(|c| c.title == title).unwrap().clone();
    let (old_copy, new_copy) = (found("Été 東京"), found("Ace"));
    assert_eq!((old_copy.width, old_copy.height, old_copy.tracks.len()), (320, 240, 1));
    assert_eq!((new_copy.width, new_copy.height, new_copy.tracks.len()), (320, 240, 2));
    for clip in [&old_copy, &new_copy] {
        assert_eq!(clip.game, "Imported");
        assert!((clip.duration_secs - 2.0).abs() < 0.2, "{}", clip.duration_secs);
        assert!(!clip.made_by_us, "the storage limit never deletes it");
        assert!(clip.file_path.starts_with(s.dir.path().join("Imported")));
    }
    assert_eq!(std::fs::read(&old).unwrap(), before, "the original isn't touched");

    // What a clip hides isn't in the video itself, so a copy would show it.
    let hidden = BlurBox { x: 0.0, y: 0.0, w: 0.5, h: 0.5, style: BlurStyle::Solid };
    EditList { blur: vec![hidden], ..EditList::default() }.save(&old).unwrap();
    s.app.import(vec![old]);
    while s.app.jobs.busy() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let last = s.app.jobs.list().pop().unwrap();
    assert!(matches!(&last.state, JobState::Failed(why) if why.contains("hidden")), "{:?}", last.state);
}
