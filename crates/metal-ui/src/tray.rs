use crate::jobs::JobQueue;
use crate::win_shell::restore_main_window;
use metal_core::brand::APP_NAME;
use std::sync::{Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub const TRAY_ICON_SIZE: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenWindow,
    SaveReplay,
    ToggleRecording,
    Quit,
}

/// Generates a crisp 32x32 RGBA bitmap of the Metal TV amber 6-blade aperture mark.
pub fn build_aperture_icon_rgba() -> Vec<u8> {
    let w = TRAY_ICON_SIZE as i32;
    let h = TRAY_ICON_SIZE as i32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;

    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * w + x) * 4) as usize;

            if dist <= 14.5 {
                // Dark circular backing (#121419)
                rgba[idx..idx + 4].copy_from_slice(&[0x12, 0x14, 0x19, 0xFF]);

                // Outer amber ring (#F59E0B)
                if (11.2..=14.2).contains(&dist) {
                    rgba[idx..idx + 4].copy_from_slice(&[0xF5, 0x9E, 0x0B, 0xFF]);
                } else if dist <= 4.0 {
                    // Center amber core
                    rgba[idx..idx + 4].copy_from_slice(&[0xF5, 0x9E, 0x0B, 0xFF]);
                } else if (4.8..=11.0).contains(&dist) {
                    // 6 angled aperture blades
                    let angle = dy.atan2(dx).rem_euclid(std::f32::consts::TAU);
                    let sector = (angle / (std::f32::consts::TAU / 6.0)).fract();
                    // Slight spiral offset with radius
                    let blade_pos = (sector + (dist - 4.8) * 0.035).fract();
                    if blade_pos < 0.22 {
                        rgba[idx..idx + 4].copy_from_slice(&[0xF1, 0xF3, 0xF5, 0xFF]);
                    }
                }
            }
        }
    }
    rgba
}

pub fn map_menu_id(
    id: &MenuId,
    open_id: &MenuId,
    save_id: &MenuId,
    record_id: &MenuId,
    quit_id: &MenuId,
) -> Option<TrayCommand> {
    if id == open_id {
        Some(TrayCommand::OpenWindow)
    } else if id == save_id {
        Some(TrayCommand::SaveReplay)
    } else if id == record_id {
        Some(TrayCommand::ToggleRecording)
    } else if id == quit_id {
        Some(TrayCommand::Quit)
    } else {
        None
    }
}

pub struct TrayHandle {
    icon: Option<TrayIcon>,
    open_id: MenuId,
    save_id: MenuId,
    record_id: MenuId,
    quit_id: MenuId,
    pending: Arc<Mutex<Vec<TrayCommand>>>,
}

impl TrayHandle {
    /// No-op tray handle for unit tests and `--clips-dir` / `--qa-screen` sessions.
    pub fn disabled() -> Self {
        Self {
            icon: None,
            open_id: MenuId::new("open"),
            save_id: MenuId::new("save"),
            record_id: MenuId::new("record"),
            quit_id: MenuId::new("quit"),
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn try_create(clip_hotkey: &str, record_hotkey: &str) -> Self {
        let with_key = |label: &str, key: &str| match key {
            "" => label.to_string(),
            key => format!("{label} ({key})"),
        };
        let open_item = MenuItem::new(format!("Open {APP_NAME}"), true, None);
        let save_item = MenuItem::new(with_key("Save Replay", clip_hotkey), true, None);
        let record_item = MenuItem::new(
            with_key("Start / Stop Recording", record_hotkey),
            true,
            None,
        );
        let quit_item = MenuItem::new(format!("Quit {APP_NAME}"), true, None);

        let open_id = open_item.id().clone();
        let save_id = save_item.id().clone();
        let record_id = record_item.id().clone();
        let quit_id = quit_item.id().clone();

        let menu = Menu::new();
        let _ = menu.append(&open_item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&save_item);
        let _ = menu.append(&record_item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&quit_item);

        let rgba = build_aperture_icon_rgba();
        let icon = Icon::from_rgba(rgba, TRAY_ICON_SIZE, TRAY_ICON_SIZE)
            .ok()
            .and_then(|ic| {
                TrayIconBuilder::new()
                    .with_tooltip(with_key(&format!("{APP_NAME} — Replay Active"), clip_hotkey))
                    .with_menu(Box::new(menu))
                    .with_icon(ic)
                    .build()
                    .ok()
            });

        Self {
            icon,
            open_id,
            save_id,
            record_id,
            quit_id,
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Registers push-based tray & menu event handlers that immediately wake `egui::Context`
    /// and restore the Win32 window even while `eframe::App::update()` is asleep in the tray.
    pub fn attach_event_handlers(&self, ctx: egui::Context, jobs: JobQueue) {
        if self.icon.is_none() {
            return;
        }

        let pending_click = Arc::clone(&self.pending);
        let ctx_click = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            let is_open = matches!(
                ev,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if is_open {
                let _ = restore_main_window(APP_NAME);
                if let Ok(mut q) = pending_click.lock() {
                    q.push(TrayCommand::OpenWindow);
                }
                ctx_click.request_repaint();
            }
        }));

        let pending_menu = Arc::clone(&self.pending);
        let open_id = self.open_id.clone();
        let save_id = self.save_id.clone();
        let record_id = self.record_id.clone();
        let quit_id = self.quit_id.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            if let Some(cmd) = map_menu_id(&ev.id, &open_id, &save_id, &record_id, &quit_id) {
                // Quitting while a job runs asks first, which needs the window.
                if cmd == TrayCommand::OpenWindow || (cmd == TrayCommand::Quit && jobs.busy()) {
                    let _ = restore_main_window(APP_NAME);
                }
                if let Ok(mut q) = pending_menu.lock() {
                    q.push(cmd);
                }
                ctx.request_repaint();
            }
        }));
    }

    pub fn push_command(&self, cmd: TrayCommand) {
        if let Ok(mut q) = self.pending.lock() {
            q.push(cmd);
        }
    }

    pub fn is_active(&self) -> bool {
        self.icon.is_some()
    }

    /// Removes the tray icon immediately (`NIM_DELETE`) so no ghost icon lingers on exit.
    pub fn remove(&mut self) {
        self.icon = None;
    }

    /// Drains any pending tray click or context-menu commands without blocking.
    pub fn poll_commands(&self) -> Vec<TrayCommand> {
        self.pending
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}
