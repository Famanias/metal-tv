use metal_core::brand::IPC_PIPE_NAME;
use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use metal_core::models::CaptureStatus;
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
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.pipe_name)
            .map_err(|e| format!("Daemon offline: {e}"))?;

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

/// Non-blocking background daemon poller so the `eframe` UI thread NEVER blocks on named-pipe I/O.
pub struct BackgroundDaemonClient {
    snapshot: Arc<Mutex<(bool, CaptureStatus)>>,
    tx: Sender<IpcRequest>,
}

impl Default for BackgroundDaemonClient {
    fn default() -> Self {
        Self::spawn(IPC_PIPE_NAME.to_string())
    }
}

impl BackgroundDaemonClient {
    pub fn spawn(pipe_name: String) -> Self {
        let snapshot = Arc::new(Mutex::new((false, CaptureStatus::default())));
        let snap_bg = Arc::clone(&snapshot);
        let (tx, rx): (Sender<IpcRequest>, Receiver<IpcRequest>) = mpsc::channel();

        std::thread::spawn(move || {
            let client = DaemonIpcClient::new(pipe_name);
            loop {
                // Drain any queued fire-and-forget commands (e.g. UpdateConfig)
                while let Ok(req) = rx.try_recv() {
                    let _ = client.send(&req);
                }

                // Poll status in background
                match client.send(&IpcRequest::GetStatus) {
                    Ok(IpcResponse::Status { status }) => {
                        if let Ok(mut guard) = snap_bg.lock() {
                            *guard = (true, status);
                        }
                    }
                    _ => {
                        if let Ok(mut guard) = snap_bg.lock() {
                            guard.0 = false;
                        }
                    }
                }

                // Wait up to 2s, waking immediately if a command arrives
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(req) => {
                        let _ = client.send(&req);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        Self { snapshot, tx }
    }

    pub fn snapshot(&self) -> (bool, CaptureStatus) {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| (false, CaptureStatus::default()))
    }

    pub fn send_async(&self, req: IpcRequest) {
        let _ = self.tx.send(req);
    }
}
