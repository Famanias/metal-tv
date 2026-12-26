use metal_core::games::GameDetector;
use metal_core::models::{CaptureSource, WindowTarget};
use metal_daemon::targets::{
    app_name, match_saved_window, resolve_auto_candidates, resolve_capture_source,
    resolve_exe_for_pid, Resolution, WindowCandidate,
};
use metal_daemon::voice_app::Process;
use metal_daemon::wasapi::AudioPacer;
use metal_daemon::wgc::{even_dims, fit_bgra, CaptureTarget, WgcCapture};
use std::collections::HashMap;
use std::time::Duration;

fn window(hwnd: isize, title: &str, exe: &str) -> WindowTarget {
    WindowTarget {
        hwnd,
        title: title.into(),
        exe: exe.into(),
        display_label: format!("{title} — {exe}"),
        is_known_game: false,
    }
}

#[test]
fn saved_window_is_found_again_after_its_app_restarts() {
    let open = [
        window(7, "Inbox", "mail.exe"),
        window(8, "#general - Discord", "Discord.exe"),
        window(9, "#clips - Discord", "Discord.exe"),
    ];
    let find = |hwnd, title, exe| {
        match_saved_window((hwnd, title, exe), &open, |_| true).map(|w| w.hwnd)
    };
    assert_eq!(find(9, "old title", "discord.exe"), Some(9), "same window");
    assert_eq!(find(1, "#clips - Discord", "Discord.exe"), Some(9), "same title");
    assert_eq!(find(1, "gone", "Discord.exe"), Some(8), "same app");
    // Windows reuses handles: 7 now belongs to a different program.
    assert_eq!(find(7, "Game", "game.exe"), None);
    assert_eq!(find(1, "Game", ""), None);

    let hidden = match_saved_window((1, "gone", "Discord.exe"), &open, |w| w.hwnd != 8);
    assert_eq!(hidden.map(|w| w.hwnd), Some(9), "skips unusable windows");
}

#[test]
fn missing_window_waits_instead_of_recording_the_screen() {
    let source = CaptureSource::Window {
        hwnd: 0x7FFF_FFF0,
        title: "#general | Somewhere - Discord".into(),
        exe: "no-such-app-metal-tv.exe".into(),
    };
    let detector = GameDetector::from_embedded(&HashMap::new());
    assert_eq!(
        resolve_capture_source(&source, &detector),
        Resolution::Waiting("No-such-app-metal-tv to open".into())
    );
    assert!(WgcCapture::for_target(CaptureTarget::Window(0x7FFF_FFF0), 30).is_err());
}

#[test]
fn clips_are_named_after_the_app_not_its_window_title() {
    assert_eq!(app_name("Discord.exe", "#general"), "Discord");
    assert_eq!(app_name(r"C:\\Apps\\brave.exe", "Some page"), "Brave");
    assert_eq!(app_name("", "Some window"), "Some window");
}

/// Feeds a numbered signal as 10 ms packets, reading at an uneven pace like the real thread does.
#[test]
fn audio_pacer_keeps_every_sample_and_wall_clock_time() {
    let rate = 48_000;
    let mut pacer = AudioPacer::new(rate);
    let (mut out, mut sent) = (Vec::new(), 0u32);
    let mut now_us = 0u64;
    for i in 0..500u64 {
        now_us += 20_000 + (i % 7) * 400;
        while u64::from(sent) * 1_000_000 / u64::from(rate) + 10_000 <= now_us {
            let packet: Vec<f32> = (sent..sent + 480)
                .flat_map(|n| [n as f32 + 1.0, n as f32 + 1.0])
                .collect();
            pacer.push(&packet);
            sent += 480;
        }
        pacer.pull(Duration::from_micros(now_us), &mut out);
    }
    let expected = (now_us as f64 / 1e6 * f64::from(rate)) as usize;
    assert!(out.len() / 2 >= expected - 1 && out.len() / 2 <= expected);

    // After the initial silence, samples must continue without a gap or repeat.
    let left: Vec<f32> = out.iter().step_by(2).copied().skip_while(|&s| s == 0.0).collect();
    assert!(left.len() > expected - rate as usize / 10, "too much lead-in silence");
    assert_eq!(left[0], 1.0, "no audio lost at the start");
    assert!(left.windows(2).all(|w| w[1] == w[0] + 1.0), "gap in audio");
}

#[test]
fn audio_pacer_fills_quiet_periods_with_silence() {
    let mut pacer = AudioPacer::new(48_000);
    let mut out = Vec::new();
    pacer.push(&vec![0.5; 4800 * 2]); // 100 ms, then nothing
    pacer.pull(Duration::from_millis(50), &mut out);
    pacer.pull(Duration::from_millis(300), &mut out);
    assert_eq!(out.len() / 2, 14_400);
    assert_eq!(out.iter().filter(|&&s| s != 0.0).count(), 4800 * 2);
}

fn solid(w: usize, h: usize, v: u8) -> Vec<u8> {
    vec![v; w * h * 4]
}

#[test]
fn resized_source_is_scaled_whole_with_no_leftovers() {
    let (dw, dh) = (64, 36);
    let at = |buf: &[u8], x: usize, y: usize| buf[(y * dw + x) * 4];

    // Grown: the bottom-right corner must still be in the picture.
    let mut big = solid(128, 72, 50);
    for y in 60..72 {
        for x in 110..128 {
            big[(y * 128 + x) * 4..][..4].fill(200);
        }
    }
    let mut dst = solid(dw, dh, 99);
    fit_bgra(&big, 128 * 4, (128, 72), &mut dst, (dw, dh));
    assert_eq!(at(&dst, 0, 0), 50);
    assert_eq!(at(&dst, 63, 35), 200);

    // Narrower: centred, with black bars rather than the previous picture.
    let mut dst = solid(dw, dh, 99);
    fit_bgra(&solid(18, 36, 50), 18 * 4, (18, 36), &mut dst, (dw, dh));
    assert_eq!((at(&dst, 0, 10), at(&dst, 32, 10), at(&dst, 63, 10)), (0, 50, 0));

    // Odd sizes lose a pixel to the encoder; that's a crop, not a rescale.
    let mut dst = solid(dw, dh, 99);
    fit_bgra(&solid(65, 37, 7), 65 * 4, (65, 37), &mut dst, (dw, dh));
    assert!(dst.iter().all(|&b| b == 7));
}

#[test]
fn auto_detect_never_offers_the_screen() {
    // Whatever is open on this PC, Auto-Detect yields a game's window or waits.
    let detector = GameDetector::from_embedded(&HashMap::new());
    match resolve_capture_source(&CaptureSource::Auto, &detector) {
        Resolution::Ready(source) => {
            assert!(matches!(source.target, CaptureTarget::Window(_)));
            assert!(source.game.is_some());
        }
        Resolution::Waiting(what) => {
            assert!(
                what == "a game to open" || what.ends_with(" to be restored"),
                "unexpected wait reason: {what}"
            );
        }
    }
}

fn candidate(
    hwnd: isize,
    title: &str,
    exe: &str,
    is_known_game: bool,
    (width, height): (u32, u32),
    minimized: bool,
) -> WindowCandidate {
    WindowCandidate {
        target: WindowTarget {
            hwnd,
            title: title.into(),
            exe: exe.into(),
            display_label: format!("{title} — {exe}"),
            is_known_game,
        },
        width,
        height,
        minimized,
    }
}

#[test]
fn auto_detect_prefers_foreground_then_z_order_then_largest_window_for_same_game() {
    let detector = GameDetector::from_embedded(&HashMap::new());
    let apex = candidate(10, "Apex Legends", "r5apex.exe", true, (1920, 1080), false);
    let discord = candidate(20, "Discord", "Discord.exe", false, (1280, 720), false);
    let marvel_dialog = candidate(
        30,
        "Marvel Rivals Notice",
        "Marvel-Win64-Shipping.exe",
        true,
        (400, 200),
        false,
    );
    let marvel_main = candidate(
        31,
        "Marvel Rivals",
        "Marvel-Win64-Shipping.exe",
        true,
        (1920, 1080),
        false,
    );

    // 1. Foreground game beats an alphabetically-earlier background game.
    let res = resolve_auto_candidates(
        &[apex.clone(), marvel_main.clone()],
        Some(marvel_main.target.hwnd),
        &detector,
    );
    match res {
        Resolution::Ready(src) => {
            assert_eq!(src.target, CaptureTarget::Window(31));
            assert_eq!(src.game.as_deref(), Some("Marvel Rivals"));
            assert_eq!(src.label, "Auto • Marvel Rivals");
        }
        other => panic!("expected Marvel Rivals ready, got {other:?}"),
    }

    // 2. When the user alt-tabs to Discord, Z-order keeps Marvel Rivals (front-most game)
    //    and picks its 1920x1080 viewport over a smaller dialog of the same executable.
    let res = resolve_auto_candidates(
        &[discord, marvel_dialog, marvel_main.clone(), apex],
        Some(20),
        &detector,
    );
    match res {
        Resolution::Ready(src) => {
            assert_eq!(src.target, CaptureTarget::Window(31));
            assert_eq!(src.label, "Auto • Marvel Rivals");
        }
        other => panic!("expected main Marvel Rivals viewport, got {other:?}"),
    }
}

#[test]
fn auto_detect_ignores_tiny_helper_windows_and_reports_minimized_game() {
    let detector = GameDetector::from_embedded(&HashMap::new());

    // A tiny 1x1 non-minimized helper window must not hijack Auto-Detect.
    let tiny = candidate(
        40,
        "Marvel Helper",
        "Marvel-Win64-Shipping.exe",
        true,
        (1, 1),
        false,
    );
    assert_eq!(
        resolve_auto_candidates(&[tiny], None, &detector),
        Resolution::Waiting("a game to open".into())
    );

    // A minimized game (e.g. Alt-Tabbed out of exclusive fullscreen) is explicitly reported.
    let minimized = candidate(
        41,
        "Marvel Rivals",
        "Marvel-Win64-Shipping.exe",
        true,
        (160, 28),
        true,
    );
    assert_eq!(
        resolve_auto_candidates(&[minimized], None, &detector),
        Resolution::Waiting("Marvel Rivals to be restored".into())
    );
}

#[test]
fn exe_lookup_falls_back_to_process_snapshot_when_open_process_is_denied() {
    let processes = vec![Process {
        pid: 34832,
        parent: 18364,
        exe: "Marvel-Win64-Shipping.exe".into(),
    }];
    assert_eq!(
        resolve_exe_for_pid(34832, None, &processes),
        "Marvel-Win64-Shipping.exe"
    );
    assert_eq!(
        resolve_exe_for_pid(
            34832,
            Some(r"C:\Games\Marvel-Win64-Shipping.exe".into()),
            &[]
        ),
        "Marvel-Win64-Shipping.exe"
    );
    assert_eq!(resolve_exe_for_pid(99999, None, &processes), "");
}

#[test]
fn even_dims_rounds_odd_dimensions_and_clamps_minimum() {
    assert_eq!(even_dims(1920, 1079), (1920, 1078));
    assert_eq!(even_dims(1920, 1080), (1920, 1080));
    assert_eq!(even_dims(1, 1), (64, 64));
}

const DRIFT_SECS: u32 = 900;

/// Fifteen minutes of 10 ms packets from a device whose clock is off by `ppm`. Uncorrected, 200 ppm
/// would put the sound 180 ms out.
/// Returns the worst backlog, how much silence was inserted, and the total length.
fn run_with_drift(ppm: f64) -> (Duration, usize, usize) {
    let rate = 48_000.0;
    let mut pacer = AudioPacer::new(48_000);
    let (mut sent, mut out) = (0usize, Vec::new());
    let (mut worst, mut silent, mut total) = (Duration::ZERO, 0, 0);
    for i in 1..=(DRIFT_SECS * 50) {
        let now = f64::from(i) * 0.02;
        while ((sent + 480) as f64) <= now * rate * (1.0 + ppm / 1e6) {
            pacer.push(&[0.1; 960]);
            sent += 480;
        }
        out.clear();
        pacer.pull(Duration::from_secs_f64(now), &mut out);
        total += out.len() / 2;
        if i > 50 {
            silent += out.iter().filter(|&&s| s == 0.0).count() / 2;
            worst = worst.max(pacer.backlog());
        }
    }
    (worst, silent, total)
}

#[test]
fn audio_stays_in_sync_with_an_imperfect_sound_device() {
    for ppm in [-200.0, 0.0, 200.0] {
        let (worst, silent, total) = run_with_drift(ppm);
        assert!(worst < Duration::from_millis(60), "{ppm} ppm: {worst:?} behind");
        assert_eq!(silent, 0, "{ppm} ppm: dropouts");
        assert!(total.abs_diff(DRIFT_SECS as usize * 48_000) <= 1);
    }
}
