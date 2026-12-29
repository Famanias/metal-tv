use crate::jobs::JobQueue;
use crate::win_shell::restore_main_window;
use metal_core::brand::APP_NAME;
use std::sync::{Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenWindow,
    SaveReplay,
    ToggleRecording,
    Quit,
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
    /// The icon is there, so the window can hide.
    pub active: bool,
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
            active: false,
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

        // The size the tray shows, so Windows doesn't have to shrink a bigger one.
        let side = unsafe { GetSystemMetrics(SM_CXSMICON) } as u32;
        let icon = Icon::from_resource(1, Some((side, side)))
            .inspect_err(|e| tracing::warn!("No tray icon: {e}"))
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
            active: icon.is_some(),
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

    /// Removes the tray icon immediately (`NIM_DELETE`) so no ghost icon lingers on exit.
    pub fn remove(&mut self) {
        self.icon = None;
        self.active = false;
    }

    /// Drains any pending tray click or context-menu commands without blocking.
    pub fn poll_commands(&self) -> Vec<TrayCommand> {
        self.pending
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}
