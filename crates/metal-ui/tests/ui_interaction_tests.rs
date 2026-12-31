use egui::{
    CursorIcon, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, ResizeDirection,
    ViewportCommand, ViewportId, ViewportInfo,
};
use metal_core::models::{
    AudioDeviceTarget, CaptureState, CaptureStatus, CaptureTargets, DisplayTarget, VoiceAppTarget,
    WindowTarget,
};
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::qa_seed::seed_qa_clips;
use metal_ui::startup::MIN_SIZE;
use metal_ui::theme::apply_theme;
use metal_ui::views::library::ClipTypeFilter;
use metal_ui::views::settings::{capture_source_status, selected_source_label, SettingsSection};
use metal_ui::views::titlebar::format_status_pill;
use metal_ui::window_resize::cursor_for;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tempfile::tempdir;

fn run_frame(ctx: &egui::Context, app: &mut MetalApp, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |c| {
        app.render_ui(c);
    });
}

fn click_at(ctx: &egui::Context, app: &mut MetalApp, pos: Pos2) {
    // Move -> Press -> Release (real pointer click sequence)
    run_frame(ctx, app, vec![Event::PointerMoved(pos)]);
    run_frame(
        ctx,
        app,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    run_frame(
        ctx,
        app,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
}

#[test]
fn titlebar_settings_gear_and_back_button_are_clickable() {
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let ctx = egui::Context::default();
    apply_theme(&ctx);

    // Initial layout pass
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.route, ActiveRoute::Library);

    // Click Settings gear in titlebar (right side, 4th button from right: ~x=1145, y=24)
    // Close ~1253, Max ~1219, Min ~1185, gap, Gear ~1145
    click_at(&ctx, &mut app, Pos2::new(1145.0, 24.0));
    assert_eq!(
        app.route,
        ActiveRoute::Settings,
        "Settings gear click should navigate to Settings (not be swallowed by titlebar drag)"
    );

    // Click Back to Library button in titlebar (top-left: ~x=48, y=24)
    click_at(&ctx, &mut app, Pos2::new(48.0, 24.0));
    assert_eq!(
        app.route,
        ActiveRoute::Library,
        "Back button click should return to Library"
    );
}

#[test]
fn library_clip_card_and_filters_are_clickable() {
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let ctx = egui::Context::default();
    apply_theme(&ctx);

    run_frame(&ctx, &mut app, vec![]);
    assert!(!app.clips.is_empty());

    // Click "Sessions" in the title bar
    click_at(&ctx, &mut app, Pos2::new(189.0, 25.0));
    assert_eq!(app.filter.clip_type, ClipTypeFilter::Sessions);

    click_at(&ctx, &mut app, Pos2::new(126.0, 25.0));
    assert_eq!(app.filter.clip_type, ClipTypeFilter::Clips);

    // Click "All"
    click_at(&ctx, &mut app, Pos2::new(84.0, 25.0));
    assert_eq!(app.filter.clip_type, ClipTypeFilter::All);

    // Click the first clip below the big picture
    click_at(&ctx, &mut app, Pos2::new(120.0, 560.0));
    assert!(
        matches!(app.route, ActiveRoute::Viewer(_)),
        "Clicking a clip card should open Viewer"
    );
}

#[test]
fn viewer_prep_share_and_close_are_clickable() {
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let first_id = app.clips[0].id.clone();
    app.open_clip_viewer(&first_id);

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);
    assert!(!app.show_prep_share);

    // Click the amber "Share" button (lower right: ~x=1213, y=688)
    // Open via state check after clicking across the button area
    for y in [655.0_f32, 670.0, 685.0, 700.0, 715.0] {
        if app.show_prep_share {
            break;
        }
        click_at(&ctx, &mut app, Pos2::new(1205.0, y));
    }
    assert!(
        app.show_prep_share,
        "Clicking Share in the viewer should open the Share panel"
    );
}

#[test]
fn titlebar_click_with_drag_jitter_and_library_footer_and_settings_rail_work() {
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);

    // 1. Click the title of the first card (its lower left corner)
    click_at(&ctx, &mut app, Pos2::new(80.0, 640.0));
    assert!(
        matches!(app.route, ActiveRoute::Viewer(_)),
        "Clicking the title on a clip card should open Viewer"
    );

    // 2. Click Settings gear with 2px pointer jitter between press and release
    let p_down = Pos2::new(1145.0, 24.0);
    let p_up = Pos2::new(1147.0, 25.0);
    run_frame(&ctx, &mut app, vec![Event::PointerMoved(p_down)]);
    run_frame(
        &ctx,
        &mut app,
        vec![
            Event::PointerMoved(p_down),
            Event::PointerButton {
                pos: p_down,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    run_frame(
        &ctx,
        &mut app,
        vec![
            Event::PointerMoved(p_up),
            Event::PointerButton {
                pos: p_up,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert_eq!(
        app.route,
        ActiveRoute::Settings,
        "2px jitter on Settings gear must still click Settings"
    );

    // 3. Click left-rail "Sound" tab in Settings (~x=90, y=248)
    click_at(&ctx, &mut app, Pos2::new(90.0, 248.0));
    assert_eq!(
        app.settings_ui.active_section,
        SettingsSection::AudioTracks
    );
}

#[test]
fn settings_left_rail_tabs_switch_sections_and_browse_triggers_picker_hook() {
    let dir = tempdir().unwrap();
    let picked = dir.path().join("picked-clips");
    std::fs::create_dir_all(&picked).unwrap();

    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.config_path = dir.path().join("config.toml");
    let hook_called = Arc::new(Mutex::new(false));
    let hook_called_clone = Arc::clone(&hook_called);
    let picked_clone = picked.clone();
    app.folder_picker_hook = Some(Box::new(move |_initial| {
        *hook_called_clone.lock().unwrap() = true;
        Ok(Some(picked_clone.clone()))
    }));
    app.route = ActiveRoute::Settings;

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.settings_ui.active_section, SettingsSection::CaptureVideo);

    // Click Sound
    click_at(&ctx, &mut app, Pos2::new(90.0, 248.0));
    assert_eq!(app.settings_ui.active_section, SettingsSection::AudioTracks);

    // Click Hotkeys, then Storage, each one row further down
    click_at(&ctx, &mut app, Pos2::new(90.0, 323.0));
    assert_eq!(app.settings_ui.active_section, SettingsSection::Hotkeys);
    click_at(&ctx, &mut app, Pos2::new(90.0, 398.0));
    assert_eq!(app.settings_ui.active_section, SettingsSection::Storage);

    // Click Browse, at the right end of the Save Folder row
    let browse = find_text_center(&ctx, &mut app, "Browse").expect("Browse should render");
    click_at(&ctx, &mut app, browse);
    assert!(
        *hook_called.lock().unwrap(),
        "Clicking Browse on Storage tab must trigger folder picker hook"
    );
    assert_eq!(app.config.clips_dir, PathBuf::from(&picked));
}

#[test]
fn source_picker_renders_real_window_and_display_entries_and_status_pill() {
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.route = ActiveRoute::Settings;
    app.settings_ui.targets = CaptureTargets {
        windows: vec![WindowTarget {
            hwnd: 42,
            title: "VALORANT".to_string(),
            exe: "VALORANT-Win64-Shipping.exe".to_string(),
            display_label: "VALORANT — VALORANT-Win64-Shipping.exe".to_string(),
            is_known_game: true,
        }],
        displays: vec![DisplayTarget {
            hmonitor: 7,
            index: 1,
            device_name: r"\\.\DISPLAY1".to_string(),
            friendly_name: "DELL U2723QE".to_string(),
            width: 2560,
            height: 1440,
            is_primary: true,
            display_label: "Display 1 — DELL U2723QE (2560×1440) • Primary".to_string(),
        }],
        ..CaptureTargets::default()
    };
    app.config.capture_source = metal_core::models::CaptureSource::Window {
        hwnd: 42,
        title: "VALORANT".to_string(),
        exe: "VALORANT-Win64-Shipping.exe".to_string(),
    };

    assert_eq!(
        selected_source_label(&app.config.capture_source, &app.settings_ui.targets),
        "VALORANT — VALORANT-Win64-Shipping.exe"
    );

    // Auto-Detect shows the detected game name when a known game is open, and falls back when none is.
    assert_eq!(
        selected_source_label(
            &metal_core::models::CaptureSource::Auto,
            &app.settings_ui.targets
        ),
        "Auto-Detect • VALORANT"
    );
    assert_eq!(
        selected_source_label(
            &metal_core::models::CaptureSource::Auto,
            &CaptureTargets::default()
        ),
        "Auto-Detect Active Game Window"
    );

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);

    // Status pill checks: Offline, Conflict, Replay Active
    let offline_status = CaptureStatus::default();
    let (_, offline_txt) = format_status_pill(&offline_status, false, "F8");
    assert!(offline_txt.contains("Recorder is offline"));

    let conflict_status = CaptureStatus {
        clip_hotkey_ok: false,
        clip_hotkey_error: Some("Hot key is already registered.".to_string()),
        ..CaptureStatus::default()
    };
    let (_, conflict_txt) = format_status_pill(&conflict_status, true, "F8");
    assert_eq!(conflict_txt, "Hotkey F8 conflict");

    let active_status = CaptureStatus {
        state: CaptureState::Buffering,
        clip_hotkey_ok: true,
        active_source_label: Some("VALORANT".to_string()),
        buffer_seconds: 60,
        ..CaptureStatus::default()
    };
    let (_, active_txt) = format_status_pill(&active_status, true, "F8");
    assert!(active_txt.contains("Replay Active • F8"));
}

#[test]
fn capture_source_status_and_menu_highlight_detected_games() {
    use metal_core::config::AppConfig;
    use metal_core::models::CaptureSource;

    let targets = CaptureTargets {
        windows: vec![
            WindowTarget {
                hwnd: 20710938,
                title: "Marvel Rivals".into(),
                exe: "Marvel-Win64-Shipping.exe".into(),
                display_label: "Marvel Rivals — Marvel-Win64-Shipping.exe".into(),
                is_known_game: true,
            },
            WindowTarget {
                hwnd: 590810,
                title: "Brave".into(),
                exe: "brave.exe".into(),
                display_label: "Brave — brave.exe".into(),
                is_known_game: false,
            },
        ],
        displays: vec![DisplayTarget {
            hmonitor: 1,
            index: 1,
            device_name: r"\\.\DISPLAY1".into(),
            friendly_name: "Primary Monitor".into(),
            width: 1920,
            height: 1080,
            is_primary: true,
            display_label: "Display 1 — Primary Monitor (1920×1080) • Primary".into(),
        }],
        ..CaptureTargets::default()
    };

    let mut config = AppConfig::default();
    let buffering_auto = CaptureStatus {
        state: CaptureState::Buffering,
        clip_hotkey_ok: true,
        active_source_label: Some("Auto • Marvel Rivals".into()),
        ..CaptureStatus::default()
    };
    assert_eq!(
        capture_source_status(&config, &buffering_auto, &targets, false).1,
        "Recorder is offline"
    );
    assert_eq!(
        capture_source_status(&config, &buffering_auto, &targets, true).1,
        "Detected Marvel Rivals — replay buffer active"
    );
    // Older daemon label with exe suffix still parses cleanly.
    let legacy_auto = CaptureStatus {
        active_source_label: Some("Auto • Marvel Rivals — Marvel-Win64-Shipping.exe".into()),
        ..buffering_auto.clone()
    };
    assert_eq!(
        capture_source_status(&config, &legacy_auto, &targets, true).1,
        "Detected Marvel Rivals — replay buffer active"
    );
    // Minimized fullscreen game waiting to restore.
    let minimized = CaptureStatus {
        state: CaptureState::Idle,
        waiting_for: Some("Marvel Rivals to be restored".into()),
        ..CaptureStatus::default()
    };
    assert_eq!(
        capture_source_status(&config, &minimized, &targets, true).1,
        "Waiting for Marvel Rivals to be restored"
    );
    // Unsaved switch back to Auto while daemon still buffers another window.
    let buffering_browser = CaptureStatus {
        state: CaptureState::Buffering,
        active_source_label: Some("Brave — brave.exe".into()),
        ..CaptureStatus::default()
    };
    assert_eq!(
        capture_source_status(&config, &buffering_browser, &targets, true).1,
        "Detected Marvel Rivals — save settings to auto-capture"
    );
    // Auto-capture toggle turned off.
    config.auto_capture_games = false;
    assert_eq!(
        capture_source_status(&config, &CaptureStatus::default(), &targets, true).1,
        "Auto-capture is off — turn on Auto-Capture Detected Games below"
    );
    config.auto_capture_games = true;
    assert_eq!(
        capture_source_status(
            &config,
            &CaptureStatus::default(),
            &CaptureTargets::default(),
            true
        )
        .1,
        "Waiting for a supported game to open"
    );

    // Render Settings > Capture & Video and verify the live status, combo text, and menu sections.
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.route = ActiveRoute::Settings;
    app.config.capture_source = CaptureSource::Auto;
    app.ipc = metal_ui::ipc_client::BackgroundDaemonClient::pretending(buffering_auto);
    app.settings_ui.targets = targets;

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);

    let combo_pos = find_text_center(&ctx, &mut app, "Auto-Detect • Marvel Rivals")
        .expect("Target combo should show the detected game in Auto-Detect mode");
    assert!(
        find_text_center(&ctx, &mut app, "Detected Marvel Rivals — replay buffer active").is_some(),
        "Capture Source card should display live auto-detection status"
    );

    click_at(&ctx, &mut app, combo_pos);
    assert!(ctx.memory(|m| m.any_popup_open()), "Target dropdown should open");
    assert!(
        find_text_center(&ctx, &mut app, "DETECTED GAMES").is_some(),
        "Known running games should appear under a dedicated DETECTED GAMES section"
    );
    assert!(
        find_text_center(&ctx, &mut app, "OTHER WINDOWS").is_some(),
        "Non-game windows should appear under OTHER WINDOWS"
    );
}

#[test]
fn viewer_timeline_hover_and_click_to_seek_work() {
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let first_id = app.clips[0].id.clone();
    app.open_clip_viewer(&first_id);
    if let Some(vs) = app.viewer.as_mut() {
        vs.playing = false;
        vs.playhead_secs = 0.0;
    }

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);

    let mut timeline_y = 550.0_f32;
    for y in (440..=640).step_by(12) {
        run_frame(
            &ctx,
            &mut app,
            vec![Event::PointerMoved(Pos2::new(640.0, y as f32))],
        );
        if app.viewer.as_ref().and_then(|v| v.hover_secs).is_some() {
            timeline_y = y as f32;
            break;
        }
    }
    let hover = app.viewer.as_ref().and_then(|v| v.hover_secs);
    assert!(
        hover.is_some(),
        "Hovering timeline must set hover_secs for tooltip"
    );
    assert!(
        (app.viewer.as_ref().unwrap().playhead_secs - 0.0).abs() < 1e-6,
        "Hovering timeline must NOT mutate playhead_secs"
    );

    // Click at 50% across the timeline (x=488) -> playhead seeks to ~60s (50% of 120s clip)
    click_at(&ctx, &mut app, Pos2::new(488.0, timeline_y));
    let ph = app.viewer.as_ref().unwrap().playhead_secs;
    assert!(
        ph > 45.0 && ph < 75.0,
        "Click-to-seek at center of 120s timeline should seek near 60s, got {ph}"
    );
}

fn drag(ctx: &egui::Context, app: &mut MetalApp, path: &[Pos2]) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run_frame(ctx, app, vec![Event::PointerMoved(path[0])]);
    run_frame(ctx, app, vec![button(path[0], true)]);
    for pos in &path[1..] {
        run_frame(ctx, app, vec![Event::PointerMoved(*pos)]);
    }
    run_frame(ctx, app, vec![button(path[path.len() - 1], false)]);
}

fn open_first_clip(dir: &std::path::Path) -> (egui::Context, MetalApp) {
    seed_qa_clips(dir).unwrap();
    let mut app = MetalApp::new(Some(dir.to_path_buf()));
    let first_id = app.clips[0].id.clone();
    app.open_clip_viewer(&first_id);
    app.viewer.as_mut().unwrap().playing = false;
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);
    (ctx, app)
}

#[test]
fn deleting_a_clip_requires_confirmation() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = open_first_clip(dir.path());
    // Leaves the real Recycle Bin alone.
    app.jobs.desktop.recycle = |file| {
        let bin = file.with_extension("binned");
        std::fs::rename(file, &bin).map(|()| bin)
    };
    let file = app.clips[0].file_path.clone();
    let count = app.clips.len();
    let trash = Pos2::new(1241.0, 256.0);

    click_at(&ctx, &mut app, trash);
    assert!(app.pending_delete.is_some(), "Trash should ask first");
    assert!(file.exists(), "Nothing may be deleted before confirming");

    // A click outside the dialog cancels it.
    click_at(&ctx, &mut app, Pos2::new(60.0, 400.0));
    assert!(app.pending_delete.is_none());
    assert!(file.exists());

    click_at(&ctx, &mut app, trash);
    for y in (400..=460).step_by(10) {
        if app.pending_delete.is_none() {
            break;
        }
        click_at(&ctx, &mut app, Pos2::new(775.0, y as f32));
    }
    assert!(!file.exists(), "Confirming should delete the file: {:?}", app.notice);
    assert_eq!(app.clips.len(), count - 1);
    assert_eq!(app.route, ActiveRoute::Library);
}

#[test]
fn the_app_follows_changes_that_the_recorder_made_for_the_phone() {
    use metal_core::changes::PhoneChange;
    let dir = tempdir().unwrap();
    let (_ctx, mut app) = open_first_clip(dir.path());
    let clip = app.clips[0].clone();
    let title = Some("From the phone".to_string());
    let change = PhoneChange { at: chrono::Utc::now(), title, ..PhoneChange::default() };
    assert!(app.store.apply_phone_change(&clip.file_path, &change).unwrap());
    app.refresh_library();
    assert_eq!(app.clips[0].title, "From the phone");
    assert_eq!(app.clips[0].file_path, clip.file_path, "it's open, so the file keeps its name");

    app.route = ActiveRoute::Library;
    app.refresh_library();
    assert!(app.clips[0].file_path.ends_with("From the phone.mp4"));
    assert!(app.clips[0].file_path.exists() && !clip.file_path.exists());

    let id = app.clips[0].id.clone();
    app.open_clip_viewer(&id);
    std::fs::remove_file(&app.clips[0].file_path).unwrap();
    app.refresh_library();
    assert_eq!(app.route, ActiveRoute::Library, "the open clip was deleted on the phone");
}

#[test]
fn trim_handle_stays_grabbed_through_a_fast_drag() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = open_first_clip(dir.path());
    let y = 605.0;

    // One large jump per frame: the pointer is nowhere near the handle by the second frame.
    drag(
        &ctx,
        &mut app,
        &[Pos2::new(38.0, y), Pos2::new(300.0, y), Pos2::new(488.0, y)],
    );
    let v = app.viewer.as_ref().unwrap();
    assert!(
        v.trim_start_secs > 50.0 && v.trim_start_secs < 70.0,
        "Start handle should follow to the middle, got {}",
        v.trim_start_secs
    );
    assert!(v.drag.is_none());

    // Scrubbing across that handle must move the playhead and leave the trim alone.
    let start = v.trim_start_secs;
    drag(
        &ctx,
        &mut app,
        &[Pos2::new(800.0, y), Pos2::new(484.0, y), Pos2::new(700.0, y)],
    );
    let v = app.viewer.as_ref().unwrap();
    assert!((v.trim_start_secs - start).abs() < 1e-6);
    assert!(v.playhead_secs > 70.0);
}

#[test]
fn clicking_the_timeline_seeks_and_exports_keep_only_their_own_bookmarks() {
    use metal_core::edit::Segment;
    use metal_ui::editing::events_in;
    let dir = tempdir().unwrap();
    let (ctx, mut app) = open_first_clip(dir.path());
    // The first clip is 120 s with a bookmark at 30 s. The strip runs from x=32 to x=944.
    let x = 32.0 + (944.0 - 32.0) * 0.25;
    click_at(&ctx, &mut app, Pos2::new(x + 4.0, 600.0));
    assert!((app.viewer.as_ref().unwrap().playhead_secs - 30.5).abs() < 0.3);

    let clip = &app.clips[0];
    let part = |start, end| Segment::new(&clip.file_path, start, end);
    // The second part starts 5 s into the export, and the bookmark is 10 s into that part.
    let kept = events_in(&[part(0.0, 5.0), part(20.0, 60.0), Segment::new("other.mp4", 0.0, 60.0)], clip);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].at_ms, 15_000);
}

#[test]
fn a_moment_in_the_column_is_jumped_to() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = open_first_clip(dir.path());
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
        ..Default::default()
    };
    let drawn = ctx.run(input, |ctx| app.render_ui(ctx));
    let row = drawn.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text().starts_with("0:30 ") => Some(t.pos),
        _ => None,
    });
    let row = row.expect("the bookmark at 30 s is listed");
    click_at(&ctx, &mut app, row + egui::vec2(4.0, 4.0));
    assert!((app.viewer.as_ref().unwrap().playhead_secs - 30.0).abs() < 0.1);
}

#[test]
fn settings_with_a_duplicate_hotkey_are_not_saved() {
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.route = ActiveRoute::Settings;
    app.settings_ui.active_section = SettingsSection::Hotkeys;
    app.config.bookmark_hotkey = "F8".into();
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let save = |app: &mut MetalApp| {
        run_frame(&ctx, app, vec![]);
        let button = find_text_center(&ctx, app, "Save Settings").expect("Save Settings was not found");
        click_at(&ctx, app, button);
        app.settings_ui.feedback_message.take().expect("Save Settings did nothing")
    };
    assert!(save(&mut app).starts_with("Not saved: F8 is used for both"));
    assert!(!app.config_path.exists());
    app.config.bookmark_hotkey = "Ctrl+F9".into();
    assert_eq!(save(&mut app), "Settings saved and synced.");
    assert!(app.config_path.exists());
}

#[test]
fn the_status_opens_a_menu_that_changes_only_the_capture_target() {
    status_menu(false);
    status_menu(true);
}

/// With clips the status is in the bar at the top. Without any it's at the bottom.
fn status_menu(clips: bool) {
    use metal_core::{config::AppConfig, models::CaptureSource};
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.config.save_atomic(&app.config_path).unwrap();
    app.settings_ui.targets.windows = vec![WindowTarget {
        hwnd: 42,
        title: "Brave".into(),
        exe: "brave.exe".into(),
        display_label: "Brave — brave.exe".into(),
        is_known_game: false,
    }];
    // Being changed on the settings page, and not saved yet.
    let fps = app.config.fps;
    app.config.fps = fps + 1;
    if clips {
        app.clips = vec![Default::default()];
    }
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);

    let status = find_text_center(&ctx, &mut app, "Recorder is offline").expect("no status");
    assert_eq!(status.y < 48.0, clips);
    click_at(&ctx, &mut app, status);
    assert!(ctx.memory(|m| m.any_popup_open()));
    assert_eq!(app.config.capture_source, CaptureSource::Auto, "only opened so far");
    let row = find_text_center(&ctx, &mut app, "Brave — brave.exe").expect("the window isn't listed");
    assert_eq!(row.y > status.y, clips, "the menu opens into the window");
    click_at(&ctx, &mut app, row);
    let picked = CaptureSource::Window { hwnd: 42, title: "Brave".into(), exe: "brave.exe".into() };
    assert_eq!(app.config.capture_source, picked);
    assert!(!ctx.memory(|m| m.any_popup_open()), "it closes once something is picked");

    let saved = AppConfig::load_or_default(&app.config_path).unwrap();
    assert_eq!((saved.capture_source, saved.fps), (picked, fps));
    assert_eq!(app.config.fps, fps + 1, "what's being changed stays as it is");
}

#[test]
fn the_replay_can_have_any_length_within_its_limits() {
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.route = ActiveRoute::Settings;
    app.config.buffer_seconds = 95;
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);
    let type_at = |app: &mut MetalApp, field: &str, text: &str| {
        let at = find_text_center(&ctx, app, field).unwrap_or_else(|| panic!("no {field}"));
        click_at(&ctx, app, at);
        run_frame(&ctx, app, vec![]);
        run_frame(&ctx, app, vec![Event::Text(text.into())]);
        let enter = |pressed| Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run_frame(&ctx, app, vec![enter(true)]);
        run_frame(&ctx, app, vec![enter(false)]);
        app.config.buffer_seconds
    };
    assert_eq!(type_at(&mut app, "35 s", "50"), 110);
    assert_eq!(type_at(&mut app, "50 s", "7"), 67);
    app.config.buffer_seconds = 6 * 60 + 40;
    assert_eq!(type_at(&mut app, "6 min", "12"), 12 * 60 + 40);
    assert_eq!(type_at(&mut app, "12 min", "99"), 20 * 60, "the longest there is");
    assert_eq!(type_at(&mut app, "20 min", "0"), 10, "the shortest there is");
}

fn scroll_at(ctx: &egui::Context, app: &mut MetalApp, pos: Pos2, delta_y: f32) {
    run_frame(ctx, app, vec![Event::PointerMoved(pos)]);
    run_frame(
        ctx,
        app,
        vec![
            Event::PointerMoved(pos),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, delta_y),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    // Let egui's smooth scroll finish settling across frames.
    for _ in 0..20 {
        run_frame(ctx, app, vec![Event::PointerMoved(pos)]);
    }
}

fn find_text_center(ctx: &egui::Context, app: &mut MetalApp, needle: &str) -> Option<Pos2> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
        ..Default::default()
    };
    let out = ctx.run(input, |c| {
        app.render_ui(c);
    });
    fn search(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
        for clipped in shapes {
            let clip = clipped.clip_rect;
            match &clipped.shape {
                egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                    let size = t.galley.size();
                    let center = Pos2::new(t.pos.x + size.x * 0.5, t.pos.y + size.y * 0.5);
                    if clip.contains(center) {
                        return Some(center);
                    }
                }
                egui::Shape::Vec(inner) => {
                    for s in inner {
                        if let egui::Shape::Text(t) = s {
                            if t.galley.text().contains(needle) {
                                let size = t.galley.size();
                                let center =
                                    Pos2::new(t.pos.x + size.x * 0.5, t.pos.y + size.y * 0.5);
                                if clip.contains(center) {
                                    return Some(center);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    search(&out.shapes, needle)
}

#[test]
fn audio_tracks_voice_app_and_microphone_pickers_select_and_save() {
    use metal_core::config::AppConfig;
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.route = ActiveRoute::Settings;
    app.settings_ui.active_section = SettingsSection::AudioTracks;
    app.settings_ui.targets = CaptureTargets {
        microphones: vec![
            AudioDeviceTarget {
                id: "mic-default".into(),
                name: "USB Condenser Mic".into(),
                is_default: true,
            },
            AudioDeviceTarget {
                id: "mic-headset".into(),
                name: "Wireless Headset Mic".into(),
                is_default: false,
            },
        ],
        voice_apps: vec![
            VoiceAppTarget {
                exe: "Discord.exe".into(),
                label: "Discord".into(),
                running: true,
            },
            VoiceAppTarget {
                exe: "Zoom.exe".into(),
                label: "Zoom".into(),
                running: false,
            },
        ],
        ..CaptureTargets::default()
    };

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);

    // Open the Voice App dropdown and select Zoom.
    let voice_combo = find_text_center(&ctx, &mut app, "Auto-Detect (Discord, TeamSpeak, ...)")
        .expect("Voice App combo should render");
    click_at(&ctx, &mut app, voice_combo);
    assert!(ctx.memory(|m| m.any_popup_open()), "Voice App dropdown should open");
    let zoom_item = find_text_center(&ctx, &mut app, "Zoom").expect("Zoom should be in dropdown");
    click_at(&ctx, &mut app, zoom_item);
    assert_eq!(app.config.voice_app.as_deref(), Some("Zoom.exe"));
    assert!(!ctx.memory(|m| m.any_popup_open()), "Voice App dropdown should close after pick");

    // Open the Input Device dropdown (it renders on the row labeled "Input Device") and pick headset mic.
    let input_row =
        find_text_center(&ctx, &mut app, "Input Device").expect("Input Device row should render");
    click_at(&ctx, &mut app, Pos2::new(1170.0, input_row.y));
    assert!(ctx.memory(|m| m.any_popup_open()), "Input Device dropdown should open");
    assert!(
        find_text_center(&ctx, &mut app, "USB Condenser Mic • Default").is_some(),
        "Default mic should show Default suffix in dropdown"
    );
    let headset_item = find_text_center(&ctx, &mut app, "Wireless Headset Mic")
        .expect("Headset mic should be in dropdown");
    click_at(&ctx, &mut app, headset_item);
    assert_eq!(app.config.mic_device_id.as_deref(), Some("mic-headset"));
    assert_eq!(app.config.mic_device_name.as_deref(), Some("Wireless Headset Mic"));

    let save_btn = find_text_center(&ctx, &mut app, "Save Settings")
        .expect("Save Settings button should always be visible");
    click_at(&ctx, &mut app, save_btn);
    let saved = AppConfig::load_or_default(&app.config_path).unwrap();
    assert_eq!(saved.voice_app.as_deref(), Some("Zoom.exe"));
    assert_eq!(saved.mic_device_id.as_deref(), Some("mic-headset"));
    assert_eq!(saved.mic_device_name.as_deref(), Some("Wireless Headset Mic"));

    // Switch back to Windows Default Input.
    let input_row =
        find_text_center(&ctx, &mut app, "Input Device").expect("Input Device row should render");
    click_at(&ctx, &mut app, Pos2::new(1170.0, input_row.y));
    assert!(ctx.memory(|m| m.any_popup_open()));
    let default_item = find_text_center(&ctx, &mut app, "Windows Default Input")
        .expect("Windows Default Input should be in dropdown");
    click_at(&ctx, &mut app, default_item);
    assert_eq!(app.config.mic_device_id, None);
    assert_eq!(app.config.mic_device_name, None);
}

#[test]
fn audio_tracks_mic_test_records_plays_back_replays_and_auto_stops() {
    use metal_ui::mic_test::{MicTestPhase, MicTester};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let started_devices: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let playback_runs: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let cap_log = Arc::clone(&started_devices);
    let play_log = Arc::clone(&playback_runs);
    app.mic_test = MicTester::with_workers(
        Arc::new(move |device_id, stop, state| {
            cap_log.lock().unwrap().push(device_id.clone());
            std::thread::spawn(move || {
                if device_id.as_deref() == Some("mic-broken") {
                    state.lock().unwrap().set_error("Selected microphone is disconnected.");
                    return;
                }
                while !stop.load(Ordering::Relaxed) {
                    state
                        .lock()
                        .unwrap()
                        .push_recorded(48_000, &[0.25; 480], Instant::now());
                    std::thread::sleep(Duration::from_millis(10));
                }
                state.lock().unwrap().mark_finished();
            })
        }),
        Arc::new(move |rec, stop, state| {
            *play_log.lock().unwrap() += 1;
            std::thread::spawn(move || {
                assert!(!rec.samples.is_empty());
                let started = Instant::now();
                while !stop.load(Ordering::Relaxed) && started.elapsed() < Duration::from_millis(80)
                {
                    state
                        .lock()
                        .unwrap()
                        .set_playback_progress(0.05, -14.0, Instant::now());
                    std::thread::sleep(Duration::from_millis(10));
                }
                state.lock().unwrap().mark_finished();
            })
        }),
    );
    app.route = ActiveRoute::Settings;
    app.settings_ui.active_section = SettingsSection::AudioTracks;
    app.settings_ui.targets = CaptureTargets {
        microphones: vec![
            AudioDeviceTarget {
                id: "mic-default".into(),
                name: "USB Condenser Mic".into(),
                is_default: true,
            },
            AudioDeviceTarget {
                id: "mic-headset".into(),
                name: "Wireless Headset Mic".into(),
                is_default: false,
            },
        ],
        ..CaptureTargets::default()
    };

    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Idle);

    let wait_until = |ctx: &egui::Context, app: &mut MetalApp, cond: fn(&MetalApp) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            run_frame(ctx, app, vec![]);
            if cond(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        run_frame(ctx, app, vec![]);
    };

    // 1. Clicking "Test Mic" starts recording on the selected input (default = None).
    let test_btn = find_text_center(&ctx, &mut app, "Test Mic").expect("Test Mic should render");
    click_at(&ctx, &mut app, test_btn);
    wait_until(&ctx, &mut app, |a| a.settings_ui.mic_test.heard_signal);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Recording);
    assert_eq!(app.mic_test.device_id(), None);
    assert!(app.settings_ui.mic_test.heard_signal);
    assert!(
        find_text_center(&ctx, &mut app, "Metal TV hears your mic").is_some(),
        "Live hearing status should appear while recording"
    );

    // 2. Clicking "Stop & Play" stops recording and immediately plays back what was recorded.
    let stop_btn =
        find_text_center(&ctx, &mut app, "Stop & Play").expect("Stop & Play should render");
    click_at(&ctx, &mut app, stop_btn);
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Playing);
    assert_eq!(*playback_runs.lock().unwrap(), 1);
    assert!(find_text_center(&ctx, &mut app, "Stop Playback").is_some());
    assert!(find_text_center(&ctx, &mut app, "Playing back your microphone test...").is_some());

    // 3. When playback completes, Play Again appears so the user can listen again.
    wait_until(&ctx, &mut app, |a| a.mic_test.phase() == MicTestPhase::Idle);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Idle);
    assert!(app.mic_test.has_recording());
    let replay_btn =
        find_text_center(&ctx, &mut app, "Play Again").expect("Play Again should render");
    click_at(&ctx, &mut app, replay_btn);
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Playing);
    assert_eq!(*playback_runs.lock().unwrap(), 2);

    // 4. Switching Input Device stops playback and clears the old microphone's recording.
    let input_row =
        find_text_center(&ctx, &mut app, "Input Device").expect("Input Device row should render");
    click_at(&ctx, &mut app, Pos2::new(1170.0, input_row.y));
    let headset_item = find_text_center(&ctx, &mut app, "Wireless Headset Mic")
        .expect("Headset mic should be in dropdown");
    click_at(&ctx, &mut app, headset_item);
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Idle);
    assert!(!app.mic_test.has_recording());
    assert!(find_text_center(&ctx, &mut app, "Play Again").is_none());

    // 5. Starting recording on the new mic and switching away from Audio Tracks stops & clears.
    let test_btn = find_text_center(&ctx, &mut app, "Test Mic").expect("Test Mic should render");
    click_at(&ctx, &mut app, test_btn);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Recording);
    assert_eq!(app.mic_test.device_id(), Some("mic-headset"));
    app.settings_ui.active_section = SettingsSection::Hotkeys;
    run_frame(&ctx, &mut app, vec![]);
    assert_eq!(app.mic_test.phase(), MicTestPhase::Idle);
    assert!(!app.mic_test.has_recording());

    // 6. Broken microphone surfaces its error clearly.
    app.settings_ui.active_section = SettingsSection::AudioTracks;
    app.config.mic_device_id = Some("mic-broken".into());
    run_frame(&ctx, &mut app, vec![]);
    let test_btn = find_text_center(&ctx, &mut app, "Test Mic").expect("Test Mic should render");
    click_at(&ctx, &mut app, test_btn);
    wait_until(&ctx, &mut app, |a| a.settings_ui.mic_test.error.is_some());
    assert_eq!(app.mic_test.phase(), MicTestPhase::Idle);
    assert!(
        find_text_center(&ctx, &mut app, "Selected microphone is disconnected.").is_some(),
        "Broken mic error should be shown in Audio Tracks"
    );

    let history = started_devices.lock().unwrap().clone();
    assert_eq!(
        history,
        vec![None, Some("mic-headset".into()), Some("mic-broken".into())]
    );
}

fn run_frame_sized(
    ctx: &egui::Context,
    app: &mut MetalApp,
    size: [f32; 2],
    maximized: bool,
    events: Vec<Event>,
) -> FullOutput {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0], size[1]))),
        events,
        ..Default::default()
    };
    input.viewports.insert(
        ViewportId::ROOT,
        ViewportInfo {
            maximized: Some(maximized),
            ..Default::default()
        },
    );
    ctx.run(input, |c| {
        app.render_ui(c);
    })
}

fn viewport_commands(output: &FullOutput) -> &[ViewportCommand] {
    output
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or(&[], |v| v.commands.as_slice())
}

#[test]
fn borderless_window_resize_handles_all_corners_and_edges_unless_maximized() {
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let size = [1280.0, 760.0];

    // Warm up layout
    run_frame_sized(&ctx, &mut app, size, false, vec![]);

    let probes = [
        (Pos2::new(2.0, 2.0), ResizeDirection::NorthWest),
        (Pos2::new(1278.0, 2.0), ResizeDirection::NorthEast),
        (Pos2::new(2.0, 758.0), ResizeDirection::SouthWest),
        (Pos2::new(1278.0, 758.0), ResizeDirection::SouthEast),
        (Pos2::new(640.0, 2.0), ResizeDirection::North),
        (Pos2::new(640.0, 758.0), ResizeDirection::South),
        (Pos2::new(2.0, 380.0), ResizeDirection::West),
        (Pos2::new(1278.0, 380.0), ResizeDirection::East),
    ];

    for (pos, expected_dir) in probes {
        let hover = run_frame_sized(&ctx, &mut app, size, false, vec![Event::PointerMoved(pos)]);
        assert_eq!(
            hover.platform_output.cursor_icon,
            cursor_for(expected_dir),
            "hovering {pos:?} should show resize cursor for {expected_dir:?}"
        );
        assert!(
            !viewport_commands(&hover)
                .iter()
                .any(|c| matches!(c, ViewportCommand::BeginResize(_))),
            "hovering alone must not start a resize"
        );

        let press = run_frame_sized(
            &ctx,
            &mut app,
            size,
            false,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            viewport_commands(&press).contains(&ViewportCommand::BeginResize(expected_dir)),
            "pressing {pos:?} should emit BeginResize({expected_dir:?})"
        );

        // Release pointer before next probe
        run_frame_sized(
            &ctx,
            &mut app,
            size,
            false,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
    }

    // The big picture and the video touch the edges of the window, but don't get in the way there.
    seed_qa_clips(dir.path()).unwrap();
    app.refresh_library();
    for viewer in [false, true] {
        if viewer {
            let id = app.clips[0].id.clone();
            app.open_clip_viewer(&id);
        }
        run_frame_sized(&ctx, &mut app, size, false, vec![]);
        for (pos, direction) in [
            (Pos2::new(1278.0, 300.0), ResizeDirection::East),
            (Pos2::new(2.0, 300.0), ResizeDirection::West),
            (Pos2::new(640.0, 2.0), ResizeDirection::North),
        ] {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run_frame_sized(&ctx, &mut app, size, false, vec![Event::PointerMoved(pos)]);
            let press = run_frame_sized(&ctx, &mut app, size, false, vec![button(true)]);
            assert!(viewport_commands(&press).contains(&ViewportCommand::BeginResize(direction)), "{pos:?}");
            run_frame_sized(&ctx, &mut app, size, false, vec![button(false)]);
        }
    }

    // Maximized window must NOT emit BeginResize or resize cursors on corners/edges.
    for (pos, _) in probes {
        let out = run_frame_sized(
            &ctx,
            &mut app,
            size,
            true,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            !viewport_commands(&out)
                .iter()
                .any(|c| matches!(c, ViewportCommand::BeginResize(_))),
            "maximized window must not start resize at {pos:?}"
        );
        assert_eq!(out.platform_output.cursor_icon, CursorIcon::Default);
        run_frame_sized(
            &ctx,
            &mut app,
            size,
            true,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
    }

    // Open modal must suppress border resize so modal interaction is uninterrupted.
    app.show_storage_modal = true;
    run_frame_sized(&ctx, &mut app, size, false, vec![]);
    let corner = Pos2::new(2.0, 2.0);
    let modal_out = run_frame_sized(
        &ctx,
        &mut app,
        size,
        false,
        vec![
            Event::PointerMoved(corner),
            Event::PointerButton {
                pos: corner,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert!(
        !viewport_commands(&modal_out)
            .iter()
            .any(|c| matches!(c, ViewportCommand::BeginResize(_))),
        "open modal must suppress BeginResize"
    );
}

#[test]
fn all_views_render_cleanly_at_min_size_and_ultrawide() {
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let ctx = egui::Context::default();
    apply_theme(&ctx);

    let sizes = [MIN_SIZE, [960.0, 1040.0], [1280.0, 760.0], [2560.0, 1440.0]];

    // 1. Empty state across sizes
    for size in sizes {
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());
        assert_eq!(ctx.screen_rect().size(), egui::vec2(size[0], size[1]));
    }

    // Seed clips for Library (grid & list), Viewer (trim, edit, blur, prep & share), and Settings
    seed_qa_clips(dir.path()).unwrap();
    app.refresh_library();
    assert!(!app.clips.is_empty());

    for size in sizes {
        // Library grid view
        app.route = ActiveRoute::Library;
        app.filter.grid_mode = true;
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());

        // Library list view
        app.filter.grid_mode = false;
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());

        // Viewer: trim, edit, blur, and the Share panel
        let first_id = app.clips[0].id.clone();
        app.open_clip_viewer(&first_id);
        if let Some(vs) = app.viewer.as_mut() {
            vs.playing = false;
        }
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());

        let first_clip = app.clips[0].clone();
        if let Some(vs) = app.viewer.as_mut() {
            vs.start_editing(&first_clip);
        }
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());

        if let Some(vs) = app.viewer.as_mut() {
            vs.blur.open = true;
        }
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());

        app.show_prep_share = true;
        let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
        assert!(!out.shapes.is_empty());
        app.show_prep_share = false;

        // Settings: every section
        app.route = ActiveRoute::Settings;
        for section in [
            SettingsSection::CaptureVideo,
            SettingsSection::AutoClips,
            SettingsSection::AudioTracks,
            SettingsSection::Hotkeys,
            SettingsSection::Storage,
            SettingsSection::Share,
            SettingsSection::Updates,
        ] {
            app.settings_ui.active_section = section;
            let out = run_frame_sized(&ctx, &mut app, size, false, vec![]);
            assert!(!out.shapes.is_empty());
        }
    }
}

/// Rows that measure themselves ask egui to draw a frame again. Doing that all the time would double
/// the work.
#[test]
fn every_screen_settles_after_its_first_frames() {
    let dir = tempdir().unwrap();
    seed_qa_clips(dir.path()).unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    metal_ui::qa_seed::show_qa_webcam(&mut app);
    let first = app.clips[0].id.clone();
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    for size in [MIN_SIZE, [1280.0, 760.0], [1921.0, 1081.0]] {
        let settles = |app: &mut MetalApp, screen: &str| {
            for _ in 0..4 {
                run_frame_sized(&ctx, app, size, false, vec![]);
            }
            let out = run_frame_sized(&ctx, app, size, false, vec![]).platform_output;
            assert_eq!(out.num_completed_passes, 1, "{screen} {size:?}: {:?}", out.request_discard_reasons);
        };
        app.route = ActiveRoute::Library;
        settles(&mut app, "library");
        app.open_clip_viewer(&first);
        app.viewer.as_mut().unwrap().playing = false;
        settles(&mut app, "viewer");
        app.show_prep_share = true;
        settles(&mut app, "share");
        app.show_prep_share = false;
        app.route = ActiveRoute::Settings;
        for section in [
            SettingsSection::CaptureVideo,
            SettingsSection::AutoClips,
            SettingsSection::AudioTracks,
            SettingsSection::Hotkeys,
            SettingsSection::Storage,
            SettingsSection::Share,
            SettingsSection::Updates,
        ] {
            app.settings_ui.active_section = section;
            settles(&mut app, &format!("{section:?}"));
        }
    }
}

/// The webcam's settings, scrolled into view.
fn open_webcam_settings(dir: &std::path::Path, cameras: bool) -> (egui::Context, MetalApp) {
    let mut app = MetalApp::new(Some(dir.to_path_buf()));
    metal_ui::qa_seed::show_qa_webcam(&mut app);
    if !cameras {
        app.settings_ui.targets.webcams.clear();
    }
    app.route = ActiveRoute::Settings;
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    run_frame(&ctx, &mut app, vec![]);
    scroll_at(&ctx, &mut app, Pos2::new(700.0, 500.0), -5000.0);
    (ctx, app)
}

/// The webcam's box in the small picture, without the part of the handles that sticks out.
fn webcam_box(ctx: &egui::Context) -> Rect {
    let id = egui::Id::new(metal_ui::views::webcam_card::WEBCAM_BOX);
    ctx.read_response(id).expect("the webcam's box isn't there").rect.shrink(3.5)
}

#[test]
fn the_webcam_is_placed_by_dragging_and_with_the_arrow_keys() {
    use metal_core::webcam::WebcamSpot;
    let dir = tempdir().unwrap();
    let (ctx, mut app) = open_webcam_settings(dir.path(), true);
    assert_eq!(app.config.webcam_spot, WebcamSpot::default());

    // Taking hold of it changes nothing, wherever the pointer is on it.
    let start = webcam_box(&ctx);
    let grab = start.center() + egui::vec2(9.0, 5.0);
    drag(&ctx, &mut app, &[grab, grab]);
    assert_eq!(app.config.webcam_spot, WebcamSpot::default());

    let by = egui::vec2(-60.0, -40.0);
    drag(&ctx, &mut app, &[grab, grab + by * 0.5, grab + by]);
    run_frame(&ctx, &mut app, vec![]);
    let now = webcam_box(&ctx);
    assert!((now.min - start.min - by).length() < 1.0, "{start:?} {now:?}");
    let placed = app.config.webcam_spot;
    assert!(placed.x < 1.0 && placed.y < 1.0 && placed.width == 0.25);

    // The top left corner is dragged, so the bottom right one stays.
    drag(&ctx, &mut app, &[now.left_top(), now.left_top() - egui::vec2(32.0, 18.0)]);
    run_frame(&ctx, &mut app, vec![]);
    let bigger = webcam_box(&ctx);
    assert!((bigger.width() - now.width() - 32.0).abs() < 1.0);
    assert!(bigger.right_bottom().distance(now.right_bottom()) < 1.0);

    // It was just dragged, so it has the focus.
    let before = app.config.webcam_spot;
    let key = Event::Key {
        key: egui::Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    run_frame(&ctx, &mut app, vec![key]);
    assert!(app.config.webcam_spot.x > before.x);
    assert!((app.config.webcam_spot.y - before.y).abs() < 0.01);
}

#[test]
fn the_webcam_switch_needs_a_camera_only_to_turn_on() {
    let dir = tempdir().unwrap();
    let (ctx, mut app) = open_webcam_settings(dir.path(), false);
    // The switch is above the picture.
    scroll_at(&ctx, &mut app, Pos2::new(700.0, 500.0), 200.0);
    let switch = |ctx: &egui::Context, app: &mut MetalApp| {
        // Turning it off made the page shorter, which takes a frame to settle.
        run_frame(ctx, app, vec![]);
        let row = find_text_center(ctx, app, "Record Webcam").expect("no switch");
        // At the right end of its row.
        let x = (1100..1250).step_by(8).map(|x| x as f32);
        let was = app.config.webcam_enabled;
        for x in x {
            click_at(ctx, app, Pos2::new(x, row.y));
            if app.config.webcam_enabled != was {
                break;
            }
        }
    };
    assert!(find_text_center(&ctx, &mut app, "No camera found.").is_some());
    switch(&ctx, &mut app);
    assert!(!app.config.webcam_enabled, "it can always be turned off");
    run_frame(&ctx, &mut app, vec![]);
    switch(&ctx, &mut app);
    assert!(!app.config.webcam_enabled, "there's nothing to turn on");

    metal_ui::qa_seed::show_qa_webcam(&mut app);
    app.config.webcam_enabled = false;
    switch(&ctx, &mut app);
    assert!(app.config.webcam_enabled);
}

#[test]
fn a_disconnected_webcam_keeps_its_name() {
    use metal_core::{config::AppConfig, models::WebcamTarget};
    use metal_ui::views::webcam_card::selected_webcam_label;
    let mut config = AppConfig::default();
    let mut targets = CaptureTargets::default();
    assert_eq!(selected_webcam_label(&config, &targets), "First Camera Found");
    config.webcam_device_id = Some("a".into());
    config.webcam_device_name = Some("Desk Cam".into());
    assert_eq!(selected_webcam_label(&config, &targets), "Desk Cam (Disconnected)");
    targets.webcams = vec![WebcamTarget { id: "a".into(), name: "Desk Cam".into() }];
    assert_eq!(selected_webcam_label(&config, &targets), "Desk Cam");
}

#[test]
fn the_webcam_icon_shows_only_while_it_is_on_and_still_moves_the_window() {
    use metal_core::models::WebcamStatus;
    use metal_ui::ipc_client::BackgroundDaemonClient;
    let dir = tempdir().unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    ctx.style_mut(|s| s.interaction.tooltip_delay = 0.0);
    // Just left of the settings button.
    let icon = Pos2::new(1115.0, 24.0);
    for (webcam, shown) in [
        (WebcamStatus::Off, false),
        (WebcamStatus::Paused, false),
        (WebcamStatus::Starting, false),
        (WebcamStatus::Problem("It's in use".into()), false),
        (WebcamStatus::On, true),
    ] {
        app.ipc = BackgroundDaemonClient::pretending(CaptureStatus {
            webcam: webcam.clone(),
            ..Default::default()
        });
        run_frame(&ctx, &mut app, vec![Event::PointerMoved(Pos2::new(700.0, 400.0))]);
        run_frame(&ctx, &mut app, vec![Event::PointerMoved(icon)]);
        for _ in 0..3 {
            run_frame(&ctx, &mut app, vec![]);
        }
        let tip = find_text_center(&ctx, &mut app, "Webcam is on");
        assert_eq!(tip.is_some(), shown, "{webcam:?}");
    }

    let size = [1280.0, 760.0];
    let press = Event::PointerButton {
        pos: icon,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    let mut sent = vec![];
    for events in [vec![press], vec![Event::PointerMoved(icon + egui::vec2(20.0, 0.0))]] {
        let out = run_frame_sized(&ctx, &mut app, size, false, events);
        sent.extend(viewport_commands(&out).to_vec());
    }
    assert!(sent.contains(&ViewportCommand::StartDrag), "{sent:?}");
}

#[test]
fn videos_can_be_dropped_on_any_page() {
    let (dir, elsewhere) = (tempdir().unwrap(), tempdir().unwrap());
    let video = elsewhere.path().join("ace.MP4");
    std::fs::write(&video, "not really a video").unwrap();
    let mut app = MetalApp::new(Some(dir.path().to_path_buf()));
    app.route = ActiveRoute::Settings;
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let mut frame = |input: RawInput| {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0)));
        let out = ctx.run(RawInput { screen_rect, ..input }, |c| app.render_ui(c));
        let shown = out.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "DROP TO IMPORT")
        });
        (shown, app.jobs.list().into_iter().map(|j| j.title).collect::<Vec<_>>())
    };
    assert_eq!(frame(RawInput::default()), (false, vec![]));
    let over = egui::HoveredFile { path: Some(video.clone()), ..Default::default() };
    assert_eq!(frame(RawInput { hovered_files: vec![over], ..Default::default() }), (true, vec![]));
    let dropped = egui::DroppedFile { path: Some(video), ..Default::default() };
    let input = RawInput { dropped_files: vec![dropped], ..Default::default() };
    assert_eq!(frame(input), (false, vec!["ace".to_owned()]));
}

#[test]
fn an_edit_from_the_phone_shows_in_the_open_clip() {
    use metal_core::changes::{ClipEdit, Part, PhoneChange};
    use metal_core::edit::{Crop, CropShape, EditList, FrameShape};
    let dir = tempdir().unwrap();
    let (_ctx, mut app) = open_first_clip(dir.path());
    let clip = app.clips[0].clone();
    let part = |start, end| Part { clip: Some(clip.id.clone()), start, end };
    let crop = Crop { shape: CropShape::Tall, at: 1.0 };
    let edit = ClipEdit { parts: vec![part(0.0, 0.5), part(1.0, 1.5)], crop: Some(crop), ..ClipEdit::default() };
    let change = PhoneChange { at: chrono::Utc::now(), edit: Some(edit), ..PhoneChange::default() };
    assert!(app.store.apply_phone_change(&clip.file_path, &change).unwrap());
    app.refresh_library();
    let vs = app.viewer.as_ref().unwrap();
    assert_eq!((vs.edit.segments.len(), vs.frame), (2, FrameShape::Cropped(crop)));

    // Cut on this PC afterwards: that isn't lost when the library is read again.
    app.viewer.as_mut().unwrap().delete_selected();
    app.refresh_library();
    assert_eq!(app.viewer.as_ref().unwrap().edit.segments.len(), 1);
    app.open_clip_viewer(&clip.id);
    let saved = EditList::load(&clip.file_path).unwrap();
    assert_eq!((saved.segments.len(), saved.crop), (1, Some(crop)));
    assert!(!app.store.apply_phone_change(&clip.file_path, &change).unwrap(), "the PC's is newer");
}
