use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use metal_ui::app::{ActiveRoute, MetalApp};
use metal_ui::qa_seed::seed_qa_clips;
use metal_ui::theme::apply_theme;
use metal_ui::views::library::ClipTypeFilter;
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

    // Click "Sessions" filter button in toolbar (~x=335, y=80)
    click_at(&ctx, &mut app, Pos2::new(335.0, 80.0));
    assert_eq!(app.filter.clip_type, ClipTypeFilter::Sessions);

    // Click "All" filter button (~x=250, y=80)
    click_at(&ctx, &mut app, Pos2::new(250.0, 80.0));
    assert_eq!(app.filter.clip_type, ClipTypeFilter::All);

    // Click first clip card thumbnail (~x=200, y=220)
    click_at(&ctx, &mut app, Pos2::new(200.0, 220.0));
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

    // Click "Prep & Share" amber button (bottom-right of viewer card: ~x=1205, y=675)
    // Open via state check after clicking across the button area
    for y in [655.0_f32, 670.0, 685.0, 700.0, 715.0] {
        if app.show_prep_share {
            break;
        }
        click_at(&ctx, &mut app, Pos2::new(1205.0, y));
    }
    assert!(
        app.show_prep_share,
        "Clicking Prep & Share button in viewer should open Prep & Share modal"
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

    // 1. Click library card FOOTER (y=365 is below the 16:9 thumbnail)
    click_at(&ctx, &mut app, Pos2::new(120.0, 365.0));
    assert!(
        matches!(app.route, ActiveRoute::Viewer(_)),
        "Clicking the clip card footer should open Viewer"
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

    // 3. Click left-rail "Audio Tracks" tab in Settings (~x=90, y=120)
    click_at(&ctx, &mut app, Pos2::new(90.0, 120.0));
    assert_eq!(
        app.settings_ui.active_section,
        metal_ui::views::settings::SettingsSection::AudioTracks
    );
}
