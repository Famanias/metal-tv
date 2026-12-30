use crate::app::MetalApp;
use crate::ipc_client::BackgroundDaemonClient;
use chrono::{Duration, Local, Timelike, Utc};
use metal_cloud::state::{AccountState, CloudClip, CloudState};
use metal_core::library::FsLibraryStore;
use metal_core::models::{
    AudioTrack, CaptureState, CaptureStatus, ClipMetadata, DriveActivity, DriveStatus,
    SessionEvent, WebcamStatus, WebcamTarget,
};
use metal_core::traits::LibraryStore;
use std::path::Path;

/// Seeds a deterministic set of 6 sample clips (5 clips + 1 session) with `.meta.json` sidecars
/// and 640x360 dark-styled placeholder `.thumb.jpg` images for automated visual QA.
pub fn seed_qa_clips(dir: &Path) -> Result<Vec<ClipMetadata>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let store = FsLibraryStore::new(dir.to_path_buf());

    let specs = [
        ("VALORANT", "Ascent 1v4 Clutch", 120.0, 54_100_000u64, false, [36u8, 62, 74]),
        ("Apex Legends", "Final Ring Wipe", 78.0, 31_800_000, false, [74, 42, 36]),
        ("League of Legends", "Baron Steal Pentakill", 45.0, 18_200_000, false, [42, 54, 82]),
        ("Elden Ring", "Malenia Full Session", 2538.0, 1_840_000_000, true, [76, 62, 34]),
        ("Counter-Strike 2", "Mirage AWP Ace", 114.0, 48_200_000, false, [46, 52, 62]),
        ("Sekiro", "Isshin No-Hit Phase 3", 32.0, 12_400_000, false, [38, 66, 52]),
    ];

    // The older ones are all from yesterday, so the page has the same headings at any hour.
    let now = Utc::now();
    let since_midnight = Duration::seconds(Local::now().num_seconds_from_midnight().into());
    let mut created = Vec::new();
    for (idx, (game, title, dur, size_bytes, is_session, accent)) in specs.into_iter().enumerate() {
        let game_dir = dir.join(game);
        std::fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
        let mp4 = game_dir.join(format!("qa_clip_{}.mp4", idx + 1));
        if !mp4.exists() {
            std::fs::write(&mp4, b"QA_PLACEHOLDER_MP4").map_err(|e| e.to_string())?;
        }
        let thumb = FsLibraryStore::thumbnail_path_for(&mp4);
        if !thumb.exists() {
            write_placeholder_thumb(&thumb, accent)?;
        }

        let clip = ClipMetadata {
            id: format!("qa-clip-{}", idx + 1),
            title: title.to_string(),
            game: game.to_string(),
            created_at: if idx == 0 { now } else { now - since_midnight - Duration::hours(idx as i64 * 3) },
            duration_secs: dur,
            width: 1920,
            height: 1080,
            fps: 60,
            size_bytes,
            file_path: mp4,
            thumbnail_path: Some(thumb),
            is_full_recording: is_session,
            tracks: AudioTrack::from_names(&["Full Mix", "Game Audio", "Voice Chat", "Microphone"]),
            events: [0.25, 0.7]
                .map(|at| SessionEvent {
                    at_ms: (dur * at * 1000.0) as u64,
                    kind: "bookmark".into(),
                    source: "hotkey".into(),
                    label: String::new(),
                })
                .into(),
            made_by_us: true,
            is_new: idx < 2,
            favorite: idx == 2,
            tags: if idx == 2 { vec!["clutch".into(), "ranked".into()] } else { vec![] },
            note: if idx == 2 { "Smite at 900 health. Send to Ana.".into() } else { String::new() },
            made_from: Vec::new(),
            ..ClipMetadata::default()
        };
        store.save_sidecar(&clip).map_err(|e| e.to_string())?;
        created.push(clip);
    }

    Ok(created)
}

/// Shows Google Drive in one of its states, with an account that doesn't exist. The first clip is
/// on Drive. While there's something left to upload, others are uploading, waiting and failed.
/// Contacts nobody.
pub fn show_qa_drive(app: &mut MetalApp, state: &str, ctx: &egui::Context) {
    let activity = match state {
        "idle" | "favorites" | "low" | "no-limit" => DriveActivity::Idle,
        "uploading" => DriveActivity::Uploading {
            title: "Final Ring Wipe".into(),
            percent: 42,
            clip: app.clips.get(1).map(|c| c.id.clone()).unwrap_or_default(),
        },
        "waiting" => DriveActivity::Waiting { why: "until your game closes".into() },
        "stopped" => DriveActivity::Stopped {
            why: "Google Drive is almost full. Free up some space, and uploads go on by themselves.".into(),
        },
        "signed-out" => DriveActivity::SignedOut,
        _ => DriveActivity::Off,
    };
    let email = "player@example.com".to_owned();
    app.drive.available = state != "none";
    app.drive.connected = !matches!(state, "none" | "off" | "browser");
    if app.drive.connected {
        app.config.drive_favorites_only = state == "favorites";
        let left = if matches!(activity, DriveActivity::Idle | DriveActivity::Off) { 0 } else { 3 };
        let done = CloudClip { done: true, ..Default::default() };
        let failed = CloudClip { failed: true, ..Default::default() };
        let waiting = CloudClip { asked: true, ..Default::default() };
        let entries = [done, waiting.clone(), waiting.clone(), CloudClip::default(), failed, waiting];
        let clips = app.clips.iter().map(|c| c.id.clone()).zip(entries).enumerate();
        // The fourth is a recording that isn't going to upload.
        let clips = clips.filter(|(i, _)| *i == 0 || left > 0 && *i != 3).map(|(_, c)| c).collect();
        let account =
            AccountState { email: email.clone(), since: Utc::now(), folder: None, clips };
        app.drive.cloud = CloudState {
            current: Some("qa".into()),
            accounts: [("qa".to_owned(), account)].into(),
            ..Default::default()
        };
        if state != "offline" {
            let gb = |n: f64| Some((n * 1024.0 * 1024.0 * 1024.0) as u64);
            let used_bytes = match state {
                "connecting" => None,
                "low" => gb(12.4),
                "stopped" => gb(13.3),
                _ => gb(9.8),
            };
            let limit_bytes = gb(15.0).filter(|_| state != "no-limit");
            let drive = DriveStatus { email: Some(email), activity, left, version: 0, used_bytes, limit_bytes, ..DriveStatus::default() };
            app.ipc = BackgroundDaemonClient::pretending(CaptureStatus {
                drive,
                clip_hotkey_ok: true,
                record_hotkey_ok: true,
                ..Default::default()
            });
        }
    }
    if state == "browser" {
        app.drive.sign_in = |_, _, keep_waiting| {
            while keep_waiting() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err("Cancelled".into())
        };
        app.drive.connect(&app.secrets, ctx);
    }
}

/// Automatic clips turned on while Valorant is open.
pub fn show_qa_auto_clips(app: &mut MetalApp) {
    app.config.auto_clip.enabled = true;
    app.ipc = BackgroundDaemonClient::pretending(CaptureStatus {
        state: CaptureState::Buffering,
        active_source_label: Some("Auto • VALORANT".into()),
        clip_hotkey_ok: true,
        record_hotkey_ok: true,
        ..Default::default()
    });
}

/// Shows the webcam in use, with cameras that don't exist. Opens none.
pub fn show_qa_webcam(app: &mut MetalApp) {
    app.settings_ui.targets.webcams = ["Example HD Webcam", "Example Virtual Camera"]
        .map(|name| WebcamTarget { id: name.into(), name: name.into() })
        .into();
    app.config.webcam_enabled = true;
    app.ipc = BackgroundDaemonClient::pretending(CaptureStatus {
        state: CaptureState::Buffering,
        active_source_label: Some("Auto • VALORANT".into()),
        clip_hotkey_ok: true,
        record_hotkey_ok: true,
        webcam: WebcamStatus::On,
        ..Default::default()
    });
}

fn write_placeholder_thumb(path: &Path, accent: [u8; 3]) -> Result<(), String> {
    let w = 320u32;
    let h = 180u32;
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        let t = y as f32 / h as f32;
        for x in 0..w {
            let s = x as f32 / w as f32;
            let idx = ((y * w + x) * 3) as usize;
            rgb[idx] = ((accent[0] as f32) * (0.4 + 0.6 * s) * (1.0 - 0.35 * t)) as u8;
            rgb[idx + 1] = ((accent[1] as f32) * (0.4 + 0.6 * s) * (1.0 - 0.35 * t)) as u8;
            rgb[idx + 2] = ((accent[2] as f32) * (0.4 + 0.6 * s) * (1.0 - 0.35 * t)) as u8;
        }
    }
    image::save_buffer(path, &rgb, w, h, image::ColorType::Rgb8).map_err(|e| e.to_string())
}
