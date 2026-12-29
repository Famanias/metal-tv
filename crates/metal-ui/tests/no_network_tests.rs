//! In its own process, so no other test's requests are counted.

use metal_core::share::{ShareConfig, ShareService};
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::jobs::{Desktop, JobQueue, JobState, Then};
use metal_ui::qa_seed::{seed_qa_clips, show_qa_drive};
use metal_ui::share::http::requests_sent;
use metal_ui::share::secrets::{Secret, SecretKind, SecretStore};
use metal_ui::views::details::ClipEdit;
use metal_ui::views::settings::SettingsSection;
use std::time::Duration;

fn use_every_screen(app: &mut MetalApp, ctx: &egui::Context) {
    let frames = |app: &mut MetalApp| {
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |c| app.render_ui(c));
        }
    };
    app.refresh_library();
    app.route = ActiveRoute::Library;
    frames(app);
    app.route = ActiveRoute::Settings;
    for section in [
        SettingsSection::CaptureVideo,
        SettingsSection::AutoClips,
        SettingsSection::AudioTracks,
        SettingsSection::Hotkeys,
        SettingsSection::Storage,
        SettingsSection::Share,
    ] {
        app.settings_ui.active_section = section;
        frames(app);
    }
    let id = app.clips[0].id.clone();
    app.open_clip_viewer(&id);
    app.viewer.as_mut().unwrap().tracks.clear();
    app.show_prep_share = true;
    frames(app);
    app.edit_clip(&id, ClipEdit::Favorite(true));
    let before = app.jobs.exports_made();
    app.export_current_clip(Then::Keep);
    app.export_current_clip(Then::CopyFile);
    while app.jobs.busy() {
        std::thread::sleep(Duration::from_millis(10));
        frames(app);
    }
    app.show_prep_share = false;
    assert_eq!(app.jobs.exports_made() - before, 2, "both exports finished");
}

#[test]
fn nothing_is_requested_unless_an_upload_is_started() {
    let dir = tempfile::tempdir().unwrap();
    let clip = seed_qa_clips(dir.path()).unwrap().swap_remove(0);
    // A real video, so exports finish and only sharing being off can stop an upload.
    let ffmpeg = metal_ffmpeg::discovery::discover_ffmpeg().expect("ffmpeg.exe required").ffmpeg;
    let made = std::process::Command::new(ffmpeg)
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=1:size=320x180:rate=30"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(&clip.file_path)
        .status()
        .unwrap();
    assert!(made.success());
    let mut app = MetalApp::new(Some(dir.path().into()));
    app.secrets = SecretStore::named(&format!("MetalTV-test-{}", uuid::Uuid::new_v4()));
    let quiet = Desktop {
        copy_text: |_| Ok(()),
        copy_files: |_| Ok(()),
        drag_files: |_| {},
        over_another_window: || false,
        recycle: |_| Err(std::io::Error::other("not in this test")),
        show_file: |_| Ok(()),
        toast: |_, _, _, _, _| {},
        play: |_, _| {},
    };
    app.jobs = JobQueue::new(app.secrets.clone(), quiet);
    let ctx = egui::Context::default();
    metal_ui::theme::apply_theme(&ctx);

    assert_eq!(app.config.share.service, ShareService::Off, "off by default");
    use_every_screen(&mut app, &ctx);
    let jobs = app.jobs.list().len();
    app.share_current_clip();
    assert_eq!(app.jobs.list().len(), jobs, "an upload can't even be queued");
    // A job that got in some other way still goes nowhere.
    app.export_current_clip(Then::Share(ShareConfig::default()));
    while app.jobs.busy() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = app.jobs.list().pop().unwrap().state;
    assert_eq!(state, JobState::Failed("Sharing isn't set up".into()));
    app.jobs.dismiss(app.jobs.list().pop().unwrap().id);
    assert_eq!(requests_sent(), 0);

    // Setting it up sends nothing either. This address has no server behind it.
    app.config.share.service = ShareService::Http;
    app.config.share.http_url = "http://127.0.0.1:9/upload".into();
    app.secrets.save(ShareService::Http, &Secret("token".into())).unwrap();
    use_every_screen(&mut app, &ctx);
    let ready = app.share_problem.is_none();
    app.secrets.delete(ShareService::Http).unwrap();
    assert!(ready, "{:?}", app.share_problem);
    assert_eq!(requests_sent(), 0);

    // Nor does Google Drive, connected or not: only the recorder uploads.
    assert!(!app.drive.connected, "off by default");
    app.secrets.save(SecretKind::GoogleDrive, &Secret("made-up".into())).unwrap();
    show_qa_drive(&mut app, "uploading", &ctx);
    use_every_screen(&mut app, &ctx);
    app.route = ActiveRoute::Settings;
    app.settings_ui.active_section = SettingsSection::Share;
    for state in ["off", "signed-out", "offline"] {
        show_qa_drive(&mut app, state, &ctx);
        let _ = ctx.run(egui::RawInput::default(), |c| app.render_ui(c));
    }
    assert!(!app.drive.is_waiting(), "it signs in only when asked");
    app.secrets.delete(SecretKind::GoogleDrive).unwrap();
    assert_eq!(requests_sent(), 0);
}
