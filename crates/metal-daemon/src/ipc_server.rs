use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Runs a blocking NDJSON named-pipe server loop until `stop` is set or `Shutdown` is received.
pub fn run_ipc_server<F>(pipe_name: &str, stop: Arc<AtomicBool>, mut handler: F)
where
    F: FnMut(IpcRequest) -> IpcResponse,
{
    let wide = to_wide_null(pipe_name);
    while !stop.load(Ordering::SeqCst) {
        let handle: HANDLE = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                64 * 1024,
                64 * 1024,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }

        let connected = unsafe {
            match ConnectNamedPipe(handle, None) {
                Ok(()) => true,
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
                Err(_) => false,
            }
        };

        if connected && !stop.load(Ordering::SeqCst) {
            let mut buf = [0u8; 16 * 1024];
            let mut read_bytes = 0u32;
            let ok = unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read_bytes), None).is_ok() };
            if ok && read_bytes > 0 {
                let raw = String::from_utf8_lossy(&buf[..read_bytes as usize]);
                for line in raw.lines().filter(|l| !l.trim().is_empty()) {
                    let is_shutdown = matches!(
                        decode_ndjson::<IpcRequest>(line),
                        Ok(IpcRequest::Shutdown)
                    );
                    let resp = match decode_ndjson::<IpcRequest>(line) {
                        Ok(req) => handler(req),
                        Err(e) => IpcResponse::Error {
                            message: format!("Invalid IPC request: {e}"),
                        },
                    };
                    if let Ok(out) = encode_ndjson(&resp) {
                        let mut written = 0u32;
                        unsafe {
                            let _ = WriteFile(handle, Some(out.as_bytes()), Some(&mut written), None);
                            let _ = FlushFileBuffers(handle);
                        }
                    }
                    if is_shutdown {
                        stop.store(true, Ordering::SeqCst);
                    }
                }
            }
        }

        unsafe {
            let _ = DisconnectNamedPipe(handle);
            let _ = CloseHandle(handle);
        }
    }
}
