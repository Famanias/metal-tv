//! The only way onto the network, for the app and the recorder: one request at a time, over Windows' own HTTP client, so
//! certificates, proxies and TLS versions follow the system. Nothing here puts an address, header
//! or server reply into an error, because webhook addresses and tokens are secrets.

use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::{Error, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const CHUNK: usize = 64 * 1024;
/// Replies are short JSON or XML. Anything longer isn't one we can use.
const MAX_REPLY: usize = 1024 * 1024;

static REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Requests started since the program opened.
pub fn requests_sent() -> u64 {
    REQUESTS.load(Ordering::Relaxed)
}

/// A checked address: `https`, or `http` to this PC only. Has no `Debug`, as it may be a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Url {
    https: bool,
    host: String,
    port: u16,
    /// Starts with `/`, or is empty.
    pub path: String,
}

impl Url {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let scheme = |s: &str| text.get(..s.len()).is_some_and(|t| t.eq_ignore_ascii_case(s));
        let (https, rest) = if scheme("https://") {
            (true, &text[8..])
        } else if scheme("http://") {
            (false, &text[7..])
        } else {
            return Err("The address must start with https://".into());
        };
        if !rest.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
            return Err("The address has a space or a character that isn't allowed".into());
        }
        // These could carry a password or token, which would then be saved in plain text.
        if rest.contains(['@', '?', '#']) {
            return Err("The address can't contain @, ? or #".into());
        }
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let port_at = authority.rfind(':').filter(|i| !authority[*i..].contains(']'));
        let (host, port) = match port_at {
            Some(i) => (&authority[..i], authority[i + 1..].parse().unwrap_or(0)),
            None => (authority, if https { 443 } else { 80 }),
        };
        let host = host.to_ascii_lowercase();
        let named = host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
        if host.is_empty() || port == 0 || !(named || host == "[::1]") {
            return Err("The address isn't valid".into());
        }
        let url = Self { https, host, port, path: path.to_owned() };
        if !https && !url.is_local() {
            return Err("The address must start with https://".into());
        }
        Ok(url)
    }

    pub fn is_local(&self) -> bool {
        matches!(self.host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// The `Host` header: the port is left out when it's the usual one.
    pub fn authority(&self) -> String {
        if self.port == if self.https { 443 } else { 80 } {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    pub fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        format!("{scheme}://{}", self.authority())
    }

    pub fn with_path(&self, path: String) -> Self {
        Self { path, ..self.clone() }
    }
}

/// A file with something before and after it. Read from disk as it's sent.
pub struct Body<'a> {
    pub before: &'a [u8],
    pub file: &'a Path,
    pub after: &'a [u8],
}

pub struct Reply {
    pub status: u16,
    pub retry_after_secs: Option<u64>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    Cancelled,
    Failed(String),
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Error> {
        if raw.is_null() {
            Err(Error::from_win32())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn explain(error: &Error, host: &str) -> SendError {
    let hr = error.code().0 as u32;
    SendError::Failed(match hr & 0xFFFF {
        ERROR_WINHTTP_NAME_NOT_RESOLVED => format!("Couldn't find {host}. Check the address and your connection."),
        ERROR_WINHTTP_CANNOT_CONNECT => format!("Couldn't connect to {host}."),
        ERROR_WINHTTP_TIMEOUT => format!("{host} stopped responding."),
        ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
        | ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED => {
            format!("Couldn't make a secure connection to {host}, so nothing was sent.")
        }
        // Errors from Windows' TLS library itself.
        _ if hr >> 16 == 0x8009 => {
            format!("Couldn't make a secure connection to {host}, so nothing was sent.")
        }
        code => format!("The connection to {host} was lost (error {code})."),
    })
}

/// Sends one request and reads the reply. `on_progress` gets the share of the body sent so far
/// and returns `false` to cancel. Redirects, cookies and Windows sign-in are all off, so a
/// request only ever goes to the address it was made for.
pub fn send(
    method: &str,
    url: &Url,
    headers: &[(&str, String)],
    body: Option<&Body>,
    on_progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Reply, SendError> {
    if headers.iter().any(|(_, v)| !v.bytes().all(|b| b.is_ascii_graphic() || b == b' ')) {
        return Err(SendError::Failed("The key or token has a character that isn't allowed".into()));
    }
    let unreadable = |e: std::io::Error| SendError::Failed(format!("Couldn't read the exported file: {e}"));
    let mut file = None;
    if let Some(body) = body {
        let opened = File::open(body.file).map_err(unreadable)?;
        let len = opened.metadata().map_err(unreadable)?.len();
        file = Some((opened, len));
    }

    let host = url.host.as_str();
    let failed = |e: Error| explain(&e, host);
    let proxy = if url.is_local() {
        WINHTTP_ACCESS_TYPE_NO_PROXY
    } else {
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
    };
    let agent = HSTRING::from(concat!("MetalTV/", env!("CARGO_PKG_VERSION")));
    let path = HSTRING::from(if url.path.is_empty() { "/" } else { &url.path });
    let flags = if url.https {
        WINHTTP_FLAG_ESCAPE_DISABLE | WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_FLAG_ESCAPE_DISABLE
    };

    REQUESTS.fetch_add(1, Ordering::Relaxed);
    unsafe {
        let session = Handle::new(WinHttpOpen(&agent, proxy, PCWSTR::null(), PCWSTR::null(), 0))
            .map_err(failed)?;
        // Resolve, connect, send one chunk, wait for the reply. Cancelling can take this long.
        WinHttpSetTimeouts(session.0, 15_000, 20_000, 30_000, 60_000).map_err(failed)?;
        let connection =
            Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), url.port, 0)).map_err(failed)?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            &HSTRING::from(method),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))
        .map_err(failed)?;
        let off = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        let handle: *const c_void = request.0;
        WinHttpSetOption(Some(handle), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes()))
            .map_err(failed)?;

        let mut lines: Vec<String> = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        if let (Some(body), Some((_, len))) = (body, &file) {
            // Sent as a header because WinHTTP's own length argument stops at 4 GB.
            let total = (body.before.len() + body.after.len()) as u64 + len;
            lines.push(format!("Content-Length: {total}\r\n"));
        }
        for line in lines {
            let line: Vec<u16> = line.encode_utf16().collect();
            let how = WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE;
            WinHttpAddRequestHeaders(request.0, &line, how).map_err(failed)?;
        }

        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        let write = |mut bytes: &[u8]| -> Result<(), Error> {
            while !bytes.is_empty() {
                let mut sent = 0;
                let from = Some(bytes.as_ptr().cast::<c_void>());
                WinHttpWriteData(request.0, from, bytes.len().min(CHUNK) as u32, &mut sent)?;
                bytes = &bytes[sent as usize..];
            }
            Ok(())
        };
        let mut lost = None;
        if let (Some(body), Some((file, len))) = (body, &mut file) {
            lost = write(body.before).err();
            let mut chunk = vec![0u8; CHUNK];
            let mut left = *len;
            while left > 0 && lost.is_none() {
                if !on_progress(1.0 - left as f32 / *len as f32) {
                    return Err(SendError::Cancelled);
                }
                let want = left.min(CHUNK as u64) as usize;
                file.read_exact(&mut chunk[..want]).map_err(unreadable)?;
                lost = write(&chunk[..want]).err();
                left -= want as u64;
            }
            if lost.is_none() {
                lost = write(body.after).err();
            }
            // Too late to cancel: the server has everything, so report what it says.
            on_progress(1.0);
        }

        // A server that refuses the file may hang up before reading it all, so look for its answer
        // even if sending failed.
        if let Err(e) = WinHttpReceiveResponse(request.0, std::ptr::null_mut()) {
            return Err(failed(lost.unwrap_or(e)));
        }
        let header = |query: u32| -> Option<String> {
            let mut text = [0u16; 64];
            let mut size = std::mem::size_of_val(&text) as u32;
            let to = text.as_mut_ptr().cast::<c_void>();
            WinHttpQueryHeaders(request.0, query, PCWSTR::null(), Some(to), &mut size, std::ptr::null_mut())
                .ok()?;
            Some(String::from_utf16_lossy(&text[..size as usize / 2]))
        };
        let status = header(WINHTTP_QUERY_STATUS_CODE)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        // In seconds, sometimes with a fraction. The date form isn't used by anything we talk to.
        let retry_after_secs = header(WINHTTP_QUERY_RETRY_AFTER)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|secs| secs.ceil() as u64);

        let mut reply = Vec::new();
        let mut chunk = vec![0u8; CHUNK];
        loop {
            let mut got = 0;
            let to = chunk.as_mut_ptr().cast::<c_void>();
            WinHttpReadData(request.0, to, CHUNK as u32, &mut got).map_err(failed)?;
            if got == 0 || reply.len() > MAX_REPLY {
                break;
            }
            reply.extend_from_slice(&chunk[..got as usize]);
        }
        Ok(Reply { status, retry_after_secs, body: reply })
    }
}
