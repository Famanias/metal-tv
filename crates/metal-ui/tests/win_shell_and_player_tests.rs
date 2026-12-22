use metal_core::models::{AudioTrack, ExportTarget};
use metal_ui::audio_player::TrackMixer;
use metal_ui::views::prep_share::SharePlatform;
use metal_ui::win_shell::{copy_file_to_clipboard_hdrop, open_url, validate_https_url};
use tempfile::tempdir;

#[test]
fn mixer_applies_each_tracks_volume_and_mute() {
    let mixer = TrackMixer::new();
    let mut tracks =
        AudioTrack::from_names(&["Full Mix", "Game Audio", "Voice Chat", "Microphone"]);
    tracks[0].gain = 0.5;
    tracks[2].muted = true;
    mixer.set_tracks(&tracks);
    let run = mixer.restart();
    let old = run - 1;
    assert_eq!(mixer.push(old, &[[1.0; 8]]), None, "a run that's over can't add sound");
    mixer.push(run, &[[0.4, 0.4, 0.2, 0.1, 0.3, 0.3, 0.0, 0.0]]);
    mixer.render_stereo(&mut [0.0; 4]);
    assert_eq!(mixer.clock(), 0.0, "held until released");
    mixer.release(run);

    let mut out = [9.0_f32; 4];
    mixer.render_stereo(&mut out);
    let expected = [0.4, 0.3, 0.0, 0.0]; // game halved + voice; then silence
    assert!(out.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5), "{out:?}");
    assert!((mixer.peak(1) - 0.2).abs() < 1e-5);
    assert_eq!(mixer.peak(2), 0.0);
}

#[test]
fn clipboard_hdrop_succeeds_for_local_file() {
    let dir = tempdir().unwrap();
    let f = dir.path().join("sample.mp4");
    std::fs::write(&f, b"mp4bytes").unwrap();
    copy_file_to_clipboard_hdrop(&f).unwrap();
}

#[test]
fn https_url_validation_rejects_non_https_and_control_chars() {
    assert!(validate_https_url("https://discord.com/app").is_ok());
    assert!(validate_https_url("http://example.com").is_err());
    assert!(validate_https_url("file:///C:/Windows/System32/calc.exe").is_err());
    assert!(validate_https_url("javascript:alert(1)").is_err());
    assert!(validate_https_url("https://example.com/a b").is_err());
    assert!(open_url("http://insecure.local").is_err());
}

#[test]
fn prep_share_platform_presets_match_spec() {
    assert_eq!(SharePlatform::Discord.default_target(), ExportTarget::Discord20Mb);
    assert_eq!(SharePlatform::TikTok.default_target(), ExportTarget::CustomMb(100));
    assert_eq!(SharePlatform::Facebook.default_target(), ExportTarget::CustomMb(100));
    assert_eq!(SharePlatform::X.default_target(), ExportTarget::Discord50Mb);
    assert_eq!(SharePlatform::YouTube.default_target(), ExportTarget::Original);
}

#[test]
fn tray_aperture_icon_and_menu_mapping_work() {
    let rgba = metal_ui::tray::build_aperture_icon_rgba();
    let expected_len = (metal_ui::tray::TRAY_ICON_SIZE * metal_ui::tray::TRAY_ICON_SIZE * 4) as usize;
    assert_eq!(rgba.len(), expected_len);
    // Center pixel should be opaque amber (#F59E0B)
    let center = ((16 * 32 + 16) * 4) as usize;
    assert_eq!(rgba[center], 0xF5);
    assert_eq!(rgba[center + 1], 0x9E);
    assert_eq!(rgba[center + 2], 0x0B);
    assert_eq!(rgba[center + 3], 0xFF);

    let open_id = tray_icon::menu::MenuId::new("open");
    let save_id = tray_icon::menu::MenuId::new("save");
    let rec_id = tray_icon::menu::MenuId::new("rec");
    let quit_id = tray_icon::menu::MenuId::new("quit");
    assert_eq!(
        metal_ui::tray::map_menu_id(&open_id, &open_id, &save_id, &rec_id, &quit_id),
        Some(metal_ui::tray::TrayCommand::OpenWindow)
    );
    assert_eq!(
        metal_ui::tray::map_menu_id(&save_id, &open_id, &save_id, &rec_id, &quit_id),
        Some(metal_ui::tray::TrayCommand::SaveReplay)
    );
    assert_eq!(
        metal_ui::tray::map_menu_id(&rec_id, &open_id, &save_id, &rec_id, &quit_id),
        Some(metal_ui::tray::TrayCommand::ToggleRecording)
    );
    assert_eq!(
        metal_ui::tray::map_menu_id(&quit_id, &open_id, &save_id, &rec_id, &quit_id),
        Some(metal_ui::tray::TrayCommand::Quit)
    );
}

#[test]
fn library_enrichment_and_viewer_probe_real_mp4_without_sidecar() {
    let paths = metal_ffmpeg::discovery::discover_ffmpeg().expect("ffmpeg.exe required");
    let job = metal_ffmpeg::job_object::JobObject::new().unwrap();
    let dir = tempdir().unwrap();
    let game_dir = dir.path().join("VALORANT");
    std::fs::create_dir_all(&game_dir).unwrap();
    let mp4 = game_dir.join("test_4s.mp4");

    // Synthesize a real 4-second MP4 with no sidecar and no thumbnail
    let mut cmd = std::process::Command::new(&paths.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=4:size=320x180:rate=30",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=4:sample_rate=48000",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        &mp4.to_string_lossy(),
    ])
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    let mut child = job.spawn_hidden(&mut cmd).unwrap();
    assert!(child.wait().unwrap().success());

    let mut app = metal_ui::app::MetalApp::new(Some(dir.path().to_path_buf()));
    assert_eq!(app.clips.len(), 1);
    let clip_id = app.clips[0].id.clone();

    // Open viewer immediately — must probe real 4s duration (not 0.2s/0.5s!)
    app.open_clip_viewer(&clip_id);
    let vs = app.viewer.as_ref().expect("viewer state");
    assert!(
        vs.trim_end_secs >= 3.5,
        "viewer trim_end_secs should be ~4.0s, got {}",
        vs.trim_end_secs
    );
    let player = app.player.as_ref().expect("clip player");
    assert!(
        player.timeline().total() >= 3.5,
        "player duration_secs should be ~4.0s, got {}",
        player.timeline().total()
    );
    app.player = None;

    // Wait briefly for background thumbnail enrichment to finish
    let thumb = metal_core::library::FsLibraryStore::thumbnail_path_for(&mp4);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !thumb.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(thumb.exists(), "background enrichment must generate .thumb.jpg");
    assert!(std::fs::metadata(&thumb).unwrap().len() > 500);
}

#[test]
fn tray_command_queue_drains_all_commands_in_order() {
    let tray = metal_ui::tray::TrayHandle::disabled();
    tray.push_command(metal_ui::tray::TrayCommand::OpenWindow);
    tray.push_command(metal_ui::tray::TrayCommand::SaveReplay);
    tray.push_command(metal_ui::tray::TrayCommand::ToggleRecording);
    tray.push_command(metal_ui::tray::TrayCommand::Quit);

    let drained = tray.poll_commands();
    assert_eq!(
        drained,
        vec![
            metal_ui::tray::TrayCommand::OpenWindow,
            metal_ui::tray::TrayCommand::SaveReplay,
            metal_ui::tray::TrayCommand::ToggleRecording,
            metal_ui::tray::TrayCommand::Quit,
        ]
    );
    assert!(tray.poll_commands().is_empty());
}
