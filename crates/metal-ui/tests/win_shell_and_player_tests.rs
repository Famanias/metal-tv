use metal_core::models::{AudioMix, ExportTarget};
use metal_ui::audio_player::DualTrackMixer;
use metal_ui::views::prep_share::SharePlatform;
use metal_ui::win_shell::{copy_file_to_clipboard_hdrop, open_url, validate_https_url};
use tempfile::tempdir;

#[test]
fn dual_track_mixer_applies_live_gains_mutes_and_peaks() {
    let mixer = DualTrackMixer::new();
    mixer.push_interleaved_4ch(&[
        [0.4, 0.4, 0.2, 0.2],
        [0.4, 0.4, 0.2, 0.2],
    ]);
    assert_eq!(mixer.buffered_frames(), 2);

    mixer.set_mix(AudioMix {
        game_gain: 1.0,
        mic_gain: 1.0,
        game_muted: false,
        mic_muted: true,
    });
    let mut out = [0.0_f32; 4];
    mixer.render_stereo(&mut out);
    assert!((out[0] - 0.4).abs() < 1e-5);
    assert!((mixer.game_peak() - 0.4).abs() < 1e-5);
    assert!(mixer.mic_peak() < 1e-5);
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
    assert_eq!(SharePlatform::Discord.default_target(), ExportTarget::Discord25Mb);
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
