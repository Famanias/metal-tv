use metal_core::brand::IPC_PIPE_NAME;
use metal_core::ipc::{decode_ndjson, encode_ndjson, IpcRequest, IpcResponse};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};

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
