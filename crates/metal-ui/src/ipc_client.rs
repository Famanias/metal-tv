use crate::win_shell::spawn_sibling_daemon;
use metal_core::brand::IPC_PIPE_NAME;
use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use metal_core::models::{CaptureState, CaptureStatus, CaptureTargets};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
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
        let open = || OpenOptions::new().read(true).write(true).open(&self.pipe_name);
        let mut opened = open();
        // The recorder makes a new pipe after every request, so it's gone for a moment.
        for _ in 0..5 {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            opened = open();
        }
        let mut file = opened.map_err(|e| format!("Daemon offline: {e}"))?;

        let line = encode_ndjson(req).map_err(|e| e.to_string())?;
        file.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;

        let mut reader = BufReader::new(file);
        let mut resp_line = String::new();
        reader
            .read_line(&mut resp_line)
            .map_err(|e| e.to_string())?;
        decode_ndjson(&resp_line).map_err(|e| e.to_string())
    }
}

/// Quickly checks whether `metal-daemon.exe` is already accepting IPC requests.
pub fn daemon_is_reachable() -> bool {
    let client = DaemonIpcClient::default();
    matches!(client.send(&IpcRequest::Ping), Ok(IpcResponse::Pong { .. }))
}

/// Swaps a recorder left running by another version of the app for the one that came with this
/// app, using `start`. Returns false if it should be tried again later.
pub fn replace_other_version(
    client: &DaemonIpcClient,
    start: impl Fn() -> Result<(), String>,
) -> bool {
    let is_ours = |resp: &Result<IpcResponse, String>| match resp {
        Ok(IpcResponse::Pong { version }) => Some(version == env!("CARGO_PKG_VERSION")),
        _ => None,
    };
    match is_ours(&client.send(&IpcRequest::Ping)) {
        Some(true) => return true,
        Some(false) => {}
        None => return false,
    }
    // Never cut a recording short.
    match client.send(&IpcRequest::GetStatus) {
        Ok(IpcResponse::Status { status }) if status.state != CaptureState::Recording => {}
        _ => return false,
    }
    tracing::info!("Replacing a recorder from another version");
    let _ = client.send(&IpcRequest::Shutdown);
    // The old one takes a moment to leave. Until it has, a new one just exits.
    for _ in 0..10 {
        std::thread::sleep(Duration::from_secs(1));
        if is_ours(&client.send(&IpcRequest::Ping)) == Some(true) {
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
}

/// Non-blocking background daemon poller so the `eframe` UI thread NEVER blocks on named-pipe I/O.
pub struct BackgroundDaemonClient {
    state: Arc<Mutex<SharedDaemonState>>,
    tx: Option<Sender<IpcRequest>>,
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
            })),
            tx: None,
        }
    }

    pub fn spawn(pipe_name: String, start: fn() -> Result<(), String>) -> Self {
        let state = Arc::new(Mutex::new(SharedDaemonState {
            online: false,
            status: CaptureStatus::default(),
            targets: CaptureTargets::default(),
            targets_version: 0,
        }));
        let state_bg = Arc::clone(&state);
        let (tx, rx): (Sender<IpcRequest>, Receiver<IpcRequest>) = mpsc::channel();

        std::thread::spawn(move || {
            let client = DaemonIpcClient::new(pipe_name);
            let mut need_initial_targets = true;
            let mut version_checked = false;

            loop {
                if !version_checked {
                    version_checked = replace_other_version(&client, start);
                }

                // Drain any queued commands (including UpdateConfig and ListTargets)
                while let Ok(req) = rx.try_recv() {
                    if let Ok(resp) = client.send(&req) {
                        Self::apply_response(&state_bg, resp);
                    }
                }

                // Poll status in background
                match client.send(&IpcRequest::GetStatus) {
                    Ok(IpcResponse::Status { status }) => {
                        if let Ok(mut guard) = state_bg.lock() {
                            guard.online = true;
                            guard.status = status;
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

                // Wait up to 2s, waking immediately if a command arrives
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(req) => {
                        if let Ok(resp) = client.send(&req) {
                            Self::apply_response(&state_bg, resp);
                        }
                    }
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
                if let Ok(mut guard) = state_bg.lock() {
                    guard.online = true;
                    guard.status = status;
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
            let _ = tx.send(IpcRequest::ListTargets);
        }
    }

    pub fn send_async(&self, req: IpcRequest) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(req);
        }
    }
}
