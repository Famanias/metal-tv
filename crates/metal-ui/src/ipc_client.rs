use crate::updates::recorder_running;
use crate::win_shell::{is_current_process_elevated, spawn_sibling_daemon};
use metal_core::brand::IPC_PIPE_NAME;
use metal_core::ipc::{send_request, IpcRequest, IpcResponse};
use metal_core::models::{CaptureState, CaptureStatus, CaptureTargets};
use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct DaemonIpcClient {
    pipe_name: String,
}

impl Default for DaemonIpcClient {
    fn default() -> Self {
        Self::new(IPC_PIPE_NAME.to_string())
    }
}

impl DaemonIpcClient {
    pub fn new(pipe_name: String) -> Self {
        Self { pipe_name }
    }

    pub fn send(&self, req: &IpcRequest) -> Result<IpcResponse, String> {
        send_request(&self.pipe_name, req).map_err(|e| format!("Daemon offline: {e}"))
    }
}

/// Quickly checks whether `metal-daemon.exe` is already accepting IPC requests.
pub fn daemon_is_reachable() -> bool {
    let client = DaemonIpcClient::default();
    matches!(client.send(&IpcRequest::Ping), Ok(IpcResponse::Pong { .. }))
}

/// Starts the recorder that came with this app, unless one is running. One that's still saving
/// after the app was closed has to finish first.
pub fn start_recorder() {
    while recorder_running() {
        if daemon_is_reachable() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = spawn_sibling_daemon();
}

/// Tells the recorder to save what it's recording and close. Waits at most `patience`: after that
/// it finishes by itself, however long a recording takes to save.
pub fn shut_down_recorder(client: DaemonIpcClient, patience: Duration) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // The pipe is taken for a moment whenever something else asks.
        for _ in 0..20 {
            if client.send(&IpcRequest::Shutdown).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(patience);
}

/// Swaps a recorder left running by another version of the app for the one that came with this
/// app, using `start`. Returns false if it should be tried again later.
pub fn replace_other_version(
    client: &DaemonIpcClient,
    start: impl Fn() -> Result<(), String>,
) -> bool {
    replace_mismatched_recorder(client, false, start)
}

/// Ensures the running recorder matches both this app's version and elevation level (replacing a
/// standard-user recorder when the app is running as Administrator). Never interrupts a recording.
pub fn replace_mismatched_recorder(
    client: &DaemonIpcClient,
    ui_elevated: bool,
    start: impl Fn() -> Result<(), String>,
) -> bool {
    let matches_ours = || -> Option<bool> {
        let Ok(IpcResponse::Pong { version }) = client.send(&IpcRequest::Ping) else {
            return None;
        };
        if version != env!("CARGO_PKG_VERSION") {
            return Some(false);
        }
        if !ui_elevated {
            return Some(true);
        }
        match client.send(&IpcRequest::GetStatus) {
            Ok(IpcResponse::Status { status }) => Some(status.daemon_elevated),
            _ => None,
        }
    };
    match matches_ours() {
        Some(true) => return true,
        Some(false) => {}
        None => return false,
    }
    // Never cut a recording short.
    match client.send(&IpcRequest::GetStatus) {
        Ok(IpcResponse::Status { status }) if status.state != CaptureState::Recording => {}
        _ => return false,
    }
    tracing::info!("Replacing recorder to match app version and elevation");
    let _ = client.send(&IpcRequest::Shutdown);
    // The old one takes a moment to leave. Until it has, a new one just exits.
    // That can be minutes, while it saves a long clip.
    for tries in 0..130 {
        std::thread::sleep(Duration::from_secs(if tries < 10 { 1 } else { 5 }));
        if matches_ours() == Some(true) {
            return true;
        }
        let _ = start();
    }
    false
}

struct SharedDaemonState {
    online: bool,
    status: CaptureStatus,
    targets: CaptureTargets,
    targets_version: u64,
    /// The window to redraw when there's a new clip. It sleeps while nothing happens in it.
    window: Option<egui::Context>,
}

/// What the recorder answered, or why it couldn't be reached.
type Answer = Result<IpcResponse, String>;

/// Non-blocking background daemon poller so the `eframe` UI thread NEVER blocks on named-pipe I/O.
pub struct BackgroundDaemonClient {
    state: Arc<Mutex<SharedDaemonState>>,
    tx: Option<Sender<(IpcRequest, Option<Sender<Answer>>)>>,
}

impl Default for BackgroundDaemonClient {
    fn default() -> Self {
        Self::spawn(IPC_PIPE_NAME.to_string(), spawn_sibling_daemon)
    }
}

impl BackgroundDaemonClient {
    /// No-op client used in tests and `--clips-dir` / `--qa-screen` sessions so they
    /// NEVER connect to or mutate a live running `metal-daemon.exe`.
    pub fn disabled() -> Self {
        Self {
            state: Arc::new(Mutex::new(SharedDaemonState {
                online: false,
                status: CaptureStatus::default(),
                targets: CaptureTargets::default(),
                targets_version: 0,
                window: None,
            })),
            tx: None,
        }
    }

    /// Like `disabled`, but shows this status. For tests and QA screens.
    pub fn pretending(status: CaptureStatus) -> Self {
        let client = Self::disabled();
        if let Ok(mut state) = client.state.lock() {
            state.online = true;
            state.status = status;
        }
        client
    }

    pub fn is_enabled(&self) -> bool {
        self.tx.is_some()
    }

    pub fn spawn(pipe_name: String, start: fn() -> Result<(), String>) -> Self {
        let state = Arc::new(Mutex::new(SharedDaemonState {
            online: false,
            status: CaptureStatus::default(),
            targets: CaptureTargets::default(),
            targets_version: 0,
            window: None,
        }));
        let state_bg = Arc::clone(&state);
        let (tx, rx) = mpsc::channel::<(IpcRequest, Option<Sender<Answer>>)>();

        std::thread::spawn(move || {
            let client = DaemonIpcClient::new(pipe_name);
            let ui_elevated = is_current_process_elevated();
            let mut need_initial_targets = true;
            let mut version_checked = false;
            // Whether the recorder still has to hear that the Google sign-in changed.
            let untold = Cell::new(false);
            let pass_on = |req: IpcRequest, reply: Option<Sender<Answer>>| {
                let answer = client.send(&req);
                if req == IpcRequest::DriveChanged {
                    untold.set(answer.is_err());
                }
                if let Some(reply) = reply {
                    let _ = reply.send(answer.clone());
                }
                if let Ok(resp) = answer {
                    Self::apply_response(&state_bg, resp);
                }
            };

            loop {
                if !version_checked {
                    version_checked = replace_mismatched_recorder(&client, ui_elevated, start);
                }

                // Drain any queued commands (including UpdateConfig and ListTargets)
                while let Ok((req, reply)) = rx.try_recv() {
                    pass_on(req, reply);
                }

                // Poll status in background
                match client.send(&IpcRequest::GetStatus) {
                    Ok(IpcResponse::Status { status }) => {
                        Self::apply_response(&state_bg, IpcResponse::Status { status });
                        if untold.get() {
                            pass_on(IpcRequest::DriveChanged, None);
                        }
                        if need_initial_targets {
                            if let Ok(resp) = client.send(&IpcRequest::ListTargets) {
                                Self::apply_response(&state_bg, resp);
                                need_initial_targets = false;
                            }
                        }
                    }
                    _ => {
                        if let Ok(mut guard) = state_bg.lock() {
                            guard.online = false;
                        }
                        need_initial_targets = true;
                    }
                }

                // Asking takes about a millisecond, and a new clip should show at once.
                match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok((req, reply)) => pass_on(req, reply),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        Self {
            state,
            tx: Some(tx),
        }
    }

    fn apply_response(state_bg: &Arc<Mutex<SharedDaemonState>>, resp: IpcResponse) {
        match resp {
            IpcResponse::Status { status } => {
                let mut window = None;
                if let Ok(mut guard) = state_bg.lock() {
                    if guard.status.library_version != status.library_version {
                        window = guard.window.clone();
                    }
                    guard.online = true;
                    guard.status = *status;
                }
                if let Some(window) = window {
                    window.request_repaint();
                }
            }
            IpcResponse::Targets { targets } => {
                if let Ok(mut guard) = state_bg.lock() {
                    guard.online = true;
                    guard.targets = targets;
                    guard.targets_version = guard.targets_version.wrapping_add(1);
                }
            }
            _ => {}
        }
    }

    /// Redraws this window as soon as there's a new clip.
    pub fn wake(&self, window: &egui::Context) {
        if let Ok(mut guard) = self.state.lock() {
            guard.window.get_or_insert_with(|| window.clone());
        }
    }

    pub fn snapshot(&self) -> (bool, CaptureStatus) {
        self.state
            .lock()
            .map(|g| (g.online, g.status.clone()))
            .unwrap_or_else(|_| (false, CaptureStatus::default()))
    }

    pub fn targets_snapshot(&self) -> (CaptureTargets, u64) {
        self.state
            .lock()
            .map(|g| (g.targets.clone(), g.targets_version))
            .unwrap_or_else(|_| (CaptureTargets::default(), 0))
    }

    pub fn refresh_targets(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((IpcRequest::ListTargets, None));
        }
    }

    pub fn send_async(&self, req: IpcRequest) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((req, None));
        }
    }

    /// Like `send_async`, for when the answer matters.
    pub fn ask(&self, req: IpcRequest) -> Receiver<Answer> {
        let (reply, answer) = mpsc::channel();
        if let Some(tx) = &self.tx {
            let _ = tx.send((req, Some(reply)));
        }
        answer
    }
}
