//! A small status strip that stays on screen while the recorder runs.

use crate::render::{draw_text, load_system_font, rounded_rect_path, text_width};
use crate::window::Overlay;
use fontdue::Font;
use metal_core::config::ToastCorner;
use metal_core::ipc::{send_request, IpcRequest, IpcResponse};
use metal_core::models::{CaptureState, CaptureStatus, MicState};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};
use windows::core::w;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostThreadMessageW, TranslateMessage, MSG, WM_APP, WM_QUIT,
};

const POLL: Duration = Duration::from_millis(250);
/// How long the recorder can be unreachable before the HUD gives up on it.
const GONE_AFTER: Duration = Duration::from_secs(3);

const HEIGHT: u32 = 28;
const TEXT_PX: f32 = 12.5;
const RED: [u8; 4] = [0xEF, 0x44, 0x44, 0xFF];
const GREEN: [u8; 4] = [0x22, 0xC5, 0x5E, 0xFF];
const AMBER: [u8; 4] = [0xF5, 0x9E, 0x0B, 0xFF];
const LIGHT: [u8; 4] = [0xF1, 0xF3, 0xF5, 0xFF];
const GREY: [u8; 4] = [0x93, 0x9B, 0xA8, 0xFF];

/// Everything the HUD shows. It's only drawn again when this changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudContent {
    pub text: String,
    pub dot: [u8; 4],
    pub bookmarks: u32,
    pub mic: MicState,
}

impl From<&CaptureStatus> for HudContent {
    fn from(status: &CaptureStatus) -> Self {
        let secs = status.recording_elapsed_secs;
        let (text, dot) = match status.state {
            CaptureState::Recording => (format!("REC {}:{:02}", secs / 60, secs % 60), RED),
            CaptureState::Buffering => ("REPLAY".into(), GREEN),
            CaptureState::Error => ("NOT RECORDING".into(), RED),
            CaptureState::Idle => ("WAITING".into(), AMBER),
        };
        Self {
            text,
            dot,
            bookmarks: status.bookmarks,
            mic: status.mic,
        }
    }
}

fn paint(rgba: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    let [r, g, b, a] = rgba;
    paint.set_color(Color::from_rgba8(r, g, b, a));
    paint.anti_alias = true;
    paint
}

fn stroke_path(pixmap: &mut Pixmap, path: PathBuilder, rgba: [u8; 4]) {
    let stroke = Stroke {
        width: 1.5,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    if let Some(path) = path.finish() {
        pixmap.stroke_path(&path, &paint(rgba), &stroke, Transform::identity(), None);
    }
}

fn draw_mic(pixmap: &mut Pixmap, x: f32, mic: MicState) {
    let color = if mic == MicState::Live { GREEN } else { GREY };
    if let Some(body) = rounded_rect_path(x + 3.5, 7.0, 5.0, 8.0, 2.5) {
        let transform = Transform::identity();
        pixmap.fill_path(&body, &paint(color), FillRule::Winding, transform, None);
    }
    let mut stand = PathBuilder::new();
    stand.move_to(x + 1.0, 12.5);
    stand.quad_to(x + 1.0, 17.5, x + 6.0, 17.5);
    stand.quad_to(x + 11.0, 17.5, x + 11.0, 12.5);
    stand.move_to(x + 6.0, 17.5);
    stand.line_to(x + 6.0, 20.5);
    stroke_path(pixmap, stand, color);
    if mic == MicState::Off {
        let mut slash = PathBuilder::new();
        slash.move_to(x, 7.0);
        slash.line_to(x + 12.0, 20.5);
        stroke_path(pixmap, slash, RED);
    }
}

pub fn render_hud(content: &HudContent, font: Option<&Font>) -> Pixmap {
    let width_of = |text: &str| font.map_or(0.0, |f| text_width(f, text, TEXT_PX));
    let count = content.bookmarks.to_string();
    let text_x = 24.0;
    let marks_x = text_x + width_of(&content.text) + 12.0;
    let marks_w = if content.bookmarks > 0 { 12.0 + width_of(&count) + 12.0 } else { 0.0 };
    let mic_x = marks_x + marks_w;
    let width = (mic_x + 12.0 + 10.0).ceil();

    let mut pixmap = Pixmap::new(width as u32, HEIGHT).expect("valid pixmap size");
    let transform = Transform::identity();
    if let Some(card) = rounded_rect_path(0.5, 0.5, width - 1.0, HEIGHT as f32 - 1.0, 8.0) {
        let fill = paint([0x11, 0x13, 0x18, 0xD9]);
        pixmap.fill_path(&card, &fill, FillRule::Winding, transform, None);
        let border = paint([0x34, 0x3A, 0x46, 0xFF]);
        pixmap.stroke_path(&card, &border, &Stroke::default(), transform, None);
    }
    if let Some(dot) = PathBuilder::from_circle(14.0, 14.0, 4.0) {
        pixmap.fill_path(&dot, &paint(content.dot), FillRule::Winding, transform, None);
    }
    if content.bookmarks > 0 {
        let mut ribbon = PathBuilder::new();
        for (i, (x, y)) in [(0.0, 8.5), (7.0, 8.5), (7.0, 19.5), (3.5, 16.0), (0.0, 19.5)]
            .into_iter()
            .enumerate()
        {
            if i == 0 {
                ribbon.move_to(marks_x + x, y);
            } else {
                ribbon.line_to(marks_x + x, y);
            }
        }
        ribbon.close();
        if let Some(path) = ribbon.finish() {
            pixmap.fill_path(&path, &paint(AMBER), FillRule::Winding, transform, None);
        }
    }
    draw_mic(&mut pixmap, mic_x, content.mic);
    if let Some(font) = font {
        draw_text(&mut pixmap, font, &content.text, TEXT_PX, text_x, 18.5, LIGHT);
        if content.bookmarks > 0 {
            draw_text(&mut pixmap, font, &count, TEXT_PX, marks_x + 12.0, 18.5, LIGHT);
        }
    }
    pixmap
}

/// Asks the recorder for its status until it goes away, passing on what changed.
fn watch(pipe: &str, mut changed: impl FnMut(HudContent)) {
    let mut shown = None;
    let mut last_seen = Instant::now();
    while last_seen.elapsed() < GONE_AFTER {
        match send_request(pipe, &IpcRequest::GetStatus) {
            Ok(IpcResponse::Status { status }) => {
                last_seen = Instant::now();
                let content = HudContent::from(&*status);
                if shown.as_ref() != Some(&content) {
                    changed(content.clone());
                    shown = Some(content);
                }
            }
            // It's there, but answering someone else.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                last_seen = Instant::now();
            }
            _ => {}
        }
        std::thread::sleep(POLL);
    }
}

/// Shows the HUD until the recorder on `pipe` goes away.
pub fn run_hud(pipe: String, corner: ToastCorner) {
    let Some(overlay) = Overlay::new(w!("Metal TV Status"), corner, 12) else {
        return;
    };
    let font = load_system_font(true);
    let (tx, rx) = mpsc::channel();
    let thread = unsafe { GetCurrentThreadId() };
    let wake = move |msg| {
        let _ = unsafe { PostThreadMessageW(thread, msg, WPARAM(0), LPARAM(0)) };
    };
    std::thread::spawn(move || {
        watch(&pipe, |content| {
            let _ = tx.send(content);
            wake(WM_APP);
        });
        wake(WM_QUIT);
    });
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if let Some(content) = rx.try_iter().last() {
                overlay.show(&render_hud(&content, font.as_ref()));
            }
        }
    }
}
