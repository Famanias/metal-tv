use metal_toast::render::{
    pixmap_to_premul_bgra, render_toast, save_toast_png, ToastContent, TOAST_HEIGHT, TOAST_WIDTH,
};
use tempfile::tempdir;

#[test]
fn toast_renders_expected_dimensions_and_amber_accent() {
    let content = ToastContent {
        title: "Clip Saved".into(),
        subtitle: "1:00 • VALORANT".into(),
        hotkey: "F8".into(),
        ..ToastContent::default()
    };
    let pixmap = render_toast(&content);
    assert_eq!(pixmap.width(), TOAST_WIDTH);
    assert_eq!(pixmap.height(), TOAST_HEIGHT);

    // Verify amber accent bar on left (x=4, y=36)
    let p = pixmap.pixel(4, 36).unwrap();
    assert!(p.red() > 200 && p.green() > 120 && p.blue() < 40);

    // Verify BGRA conversion length
    let bgra = pixmap_to_premul_bgra(&pixmap);
    assert_eq!(bgra.len(), (TOAST_WIDTH * TOAST_HEIGHT * 4) as usize);

    // Verify PNG dump
    let dir = tempdir().unwrap();
    let out = dir.path().join("toast.png");
    save_toast_png(&pixmap, &out).unwrap();
    assert!(std::fs::metadata(&out).unwrap().len() > 500);
}

#[test]
fn long_or_undrawable_text_stays_clear_of_the_hotkey() {
    use metal_toast::render::{fit_text, load_system_font};
    let font = load_system_font(false).expect("Windows system font");
    assert_eq!(fit_text(&font, "0:28 • VALORANT", 12.0, 200.0), "0:28 • VALORANT");
    assert_eq!(fit_text(&font, "#\u{1F4AD}-general", 12.0, 200.0), "#-general");
    let short = fit_text(&font, &"Waiting for Something ".repeat(6), 12.0, 180.0);
    let width: f32 = short
        .chars()
        .map(|c| font.metrics(c, 12.0).advance_width)
        .sum();
    assert!(short.ends_with('…') && width <= 180.0);
}
