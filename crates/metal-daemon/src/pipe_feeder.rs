use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use thiserror::Error;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, WriteFile, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_TYPE_BYTE, PIPE_WAIT,
};

#[derive(Debug, Error)]
pub enum PipeError {
    #[error("Win32 named pipe error: {0}")]
    Win32(#[from] windows::core::Error),
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Outbound Windows named pipe server feeding raw media bytes to FFmpeg.
pub struct OutboundNamedPipe {
    handle: HANDLE,
    pub name: String,
}

unsafe impl Send for OutboundNamedPipe {}

impl OutboundNamedPipe {
    pub fn create(name: &str, out_buffer_bytes: u32) -> Result<Self, PipeError> {
        let wide = to_wide_null(name);
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_OUTBOUND,
                PIPE_TYPE_BYTE | PIPE_WAIT,
                1,
                out_buffer_bytes,
                64 * 1024,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            return Err(PipeError::Win32(windows::core::Error::from_win32()));
        }
        Ok(Self {
            handle,
            name: name.to_string(),
        })
    }

    /// Blocks until FFmpeg opens the client end of the pipe.
    pub fn wait_for_client(&self) -> Result<(), PipeError> {
        let res = unsafe { ConnectNamedPipe(self.handle, None) };
        match res {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
            Err(err) => Err(PipeError::Win32(err)),
        }
    }

    pub fn write_all(&self, mut data: &[u8]) -> Result<(), PipeError> {
        while !data.is_empty() {
            let mut written = 0u32;
            unsafe {
                WriteFile(self.handle, Some(data), Some(&mut written), None)?;
            }
            if written == 0 {
                break;
            }
            data = &data[written as usize..];
        }
        Ok(())
    }

    pub fn finish(&self) {
        unsafe {
            let _ = FlushFileBuffers(self.handle);
            let _ = DisconnectNamedPipe(self.handle);
        }
    }
}

impl Drop for OutboundNamedPipe {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Bounded drop-oldest queue for video frames so slow FFmpeg writes never stall capture.
pub struct DropOldestQueue<T> {
    inner: Mutex<(VecDeque<T>, bool)>,
    cv: Condvar,
    cap: usize,
}

impl<T> DropOldestQueue<T> {
    pub fn new(cap: usize) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new((VecDeque::with_capacity(cap), false)),
            cv: Condvar::new(),
            cap: cap.max(1),
        })
    }

    /// Returns `true` if an older item had to be dropped to make room.
    pub fn push(&self, item: T) -> bool {
        let mut guard = self.inner.lock().unwrap();
        if guard.1 {
            return false;
        }
        let dropped = guard.0.len() >= self.cap && guard.0.pop_front().is_some();
        guard.0.push_back(item);
        self.cv.notify_one();
        dropped
    }

    /// Pushes only if there's a free slot, so it never displaces anything.
    pub fn try_push(&self, item: T) -> bool {
        let mut guard = self.inner.lock().unwrap();
        if guard.1 || guard.0.len() >= self.cap {
            return false;
        }
        guard.0.push_back(item);
        self.cv.notify_one();
        true
    }

    pub fn pop(&self) -> Option<T> {
        let mut guard = self.inner.lock().unwrap();
        loop {
            if let Some(item) = guard.0.pop_front() {
                return Some(item);
            }
            if guard.1 {
                return None;
            }
            guard = self.cv.wait(guard).unwrap();
        }
    }

    /// The next item if there is one now.
    pub fn try_pop(&self) -> Option<T> {
        self.inner.lock().unwrap().0.pop_front()
    }

    pub fn close(&self) {
        let mut guard = self.inner.lock().unwrap();
        guard.1 = true;
        self.cv.notify_all();
    }
}
