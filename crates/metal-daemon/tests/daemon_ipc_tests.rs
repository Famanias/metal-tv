use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use metal_core::models::CaptureStatus;
use metal_daemon::ipc_server::run_ipc_server;
use metal_daemon::win_events::parse_hotkey;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

fn send_ipc(pipe: &str, req: &IpcRequest) -> IpcResponse {
    let mut last_err = None;
    let mut file_opt = None;
    for _ in 0..20 {
        match OpenOptions::new().read(true).write(true).open(pipe) {
            Ok(f) => {
                file_opt = Some(f);
                break;
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    let mut file = file_opt.unwrap_or_else(|| {
        panic!("connect to named pipe {pipe} failed: {:?}", last_err)
    });
    let line = encode_ndjson(req).unwrap();
    file.write_all(line.as_bytes()).unwrap();
    file.flush().unwrap();

    let mut reader = BufReader::new(file);
    let mut resp_line = String::new();
    reader.read_line(&mut resp_line).unwrap();
    decode_ndjson(&resp_line).unwrap()
}

#[test]
fn hotkey_parser_handles_modifiers_and_fkeys() {
    let (_, vk) = parse_hotkey("Alt+F10").unwrap();
    assert_eq!(vk, 0x79); // VK_F10
    let (_, vk2) = parse_hotkey("Ctrl+Shift+F9").unwrap();
    assert_eq!(vk2, 0x78); // VK_F9
}

#[test]
fn ipc_server_roundtrips_ping_status_and_shutdown() {
    let pipe = format!(r"\\.\pipe\metal-tv-test-{}", uuid::Uuid::new_v4().simple());
    let pipe_srv = pipe.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);

    let handle = std::thread::spawn(move || {
        run_ipc_server(&pipe_srv, stop_srv, |req| match req {
            IpcRequest::Ping => IpcResponse::Pong {
                version: "0.1.0".into(),
            },
            IpcRequest::GetStatus => IpcResponse::Status {
                status: CaptureStatus::default(),
            },
            IpcRequest::Shutdown => IpcResponse::Ok,
            _ => IpcResponse::Error {
                message: "unsupported".into(),
            },
        });
    });

    std::thread::sleep(Duration::from_millis(80));

    let pong = send_ipc(&pipe, &IpcRequest::Ping);
    assert!(matches!(pong, IpcResponse::Pong { .. }));

    let st = send_ipc(&pipe, &IpcRequest::GetStatus);
    assert!(matches!(st, IpcResponse::Status { .. }));

    let ok = send_ipc(&pipe, &IpcRequest::Shutdown);
    assert_eq!(ok, IpcResponse::Ok);

    handle.join().unwrap();
}
