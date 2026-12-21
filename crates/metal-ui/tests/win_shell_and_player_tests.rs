use metal_core::models::AudioMix;
use metal_ui::audio_player::DualTrackMixer;
use metal_ui::win_shell::copy_file_to_clipboard_hdrop;
use tempfile::tempdir;

#[test]
fn dual_track_mixer_applies_live_gains_mutes_and_peaks() {
    let mixer = DualTrackMixer::new();
    mixer.push_interleaved_4ch(&[
        [0.4, 0.4, 0.2, 0.2],
        [0.4, 0.4, 0.2, 0.2],
    ]);
    assert_eq!(mixer.buffered_frames(), 2);

    // Mute mic, keep game at 1.0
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
