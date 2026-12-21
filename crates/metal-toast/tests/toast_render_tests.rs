use metal_toast::render::{
    pixmap_to_premul_bgra, render_toast, save_toast_png, ToastContent, TOAST_HEIGHT, TOAST_WIDTH,
};
use tempfile::tempdir;

#[test]
fn toast_renders_expected_dimensions_and_amber_accent() {
    let content = ToastContent {
        title: "Clip Saved".into(),
        subtitle: "1:00 • VALORANT".into(),
        hotkey: "Alt+F10".into(),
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
