//! Signing in to Google in the user's own browser. The app does this; the recorder only uses the
//! sign-in that was saved.

use crate::drive::{lost, read_json, refusal, DriveError};
use crate::http::{self, encode_pairs, Url};
use crate::secrets::{Secret, SecretKind, SecretStore};
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;
use uuid::Uuid;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

/// Only the files Metal TV made.
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// More than any browser sends us.
const MAX_REQUEST: usize = 64 * 1024;

/// Whether this copy was built with a Google client, without which signing in isn't possible.
pub fn is_available() -> bool {
    client().is_some()
}

/// Google's ID and "secret" for this program. Google doesn't treat a desktop program's as
/// confidential, but the repository is public, so they're passed in when building.
pub(crate) fn client() -> Option<(&'static str, &'static str)> {
    let id = option_env!("GOOGLE_PC_CLIENT_ID").filter(|v| !v.is_empty())?;
    let secret = option_env!("GOOGLE_PC_CLIENT_SECRET").filter(|v| !v.is_empty())?;
    Some((id, secret))
}

/// Where Google is, and who we are to it. Has no `Debug`, because of the client.
pub struct Google {
    client: Option<(&'static str, &'static str)>,
    sign_in_page: String,
    token: Url,
    pub(crate) api: Url,
}

impl Google {
    pub(crate) fn real() -> Self {
        let url = |text| Url::parse(text).expect("a valid address");
        Self {
            client: client(),
            sign_in_page: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: url("https://oauth2.googleapis.com/token"),
            api: url("https://www.googleapis.com"),
        }
    }

    /// A server on this PC and a made-up client, for tests.
    pub fn pretend(address: &str) -> Self {
        let api = Url::parse(address).ok().filter(Url::is_local).expect("an address on this PC");
        Self {
            client: Some(("pretend-id", "pretend-secret")),
            sign_in_page: format!("{address}/auth"),
            token: api.with_path("/token".into()),
            api,
        }
    }
}

/// Asks for tokens. `fields` is the encoded form, without the client.
pub(crate) fn token_request(google: &Google, fields: &str) -> Result<Value, DriveError> {
    let Some((id, secret)) = google.client else {
        return Err(DriveError::Failed("This copy of Metal TV can't connect to Google Drive.".into()));
    };
    let form = format!("{fields}&{}", encode_pairs(&[("client_id", id), ("client_secret", secret)]));
    let headers = [("Content-Type", "application/x-www-form-urlencoded".to_owned())];
    let reply = http::send_bytes("POST", &google.token, &headers, Some(form.as_bytes()), &mut |_| true).map_err(lost)?;
    if matches!(reply.status, 400 | 401) {
        let why: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        return Err(if why["error"] == "invalid_grant" {
            DriveError::SignedOut
        } else {
            DriveError::Failed("Google doesn't accept this copy of Metal TV. Try a newer version.".into())
        });
    }
    match reply.status {
        200..=299 => read_json(&reply),
        _ => Err(refusal(&reply)),
    }
}

fn base64url(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let bits = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..=three.len() {
            out.push(LETTERS[(bits >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// What Google is shown first of `verifier`, which only we can send with the code (PKCE).
fn challenge(verifier: &str) -> String {
    let mut hash = [0; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, verifier.as_bytes(), &mut hash) };
    assert!(status.is_ok(), "SHA-256 is part of Windows");
    base64url(&hash)
}

/// Opens Google's page and waits until the user is done there, then saves the sign-in. Runs until
/// then, or until `keep_waiting` returns `false`. The error is for the user.
pub fn sign_in(
    secrets: &SecretStore,
    open_browser: &dyn Fn(&str) -> Result<(), String>,
    keep_waiting: &dyn Fn() -> bool,
) -> Result<(), String> {
    sign_in_at(&Google::real(), secrets, open_browser, keep_waiting)
}

/// `sign_in` with other addresses, for tests.
pub fn sign_in_at(
    google: &Google,
    secrets: &SecretStore,
    open_browser: &dyn Fn(&str) -> Result<(), String>,
    keep_waiting: &dyn Fn() -> bool,
) -> Result<(), String> {
    let Some((id, _)) = google.client else {
        return Err("This copy of Metal TV can't connect to Google Drive.".into());
    };
    let random = || format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let (state, verifier) = (random(), random());
    let cannot_listen = |e: std::io::Error| format!("Couldn't wait for the browser: {e}");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(cannot_listen)?;
    listener.set_nonblocking(true).map_err(cannot_listen)?;
    let back = format!("http://127.0.0.1:{}", listener.local_addr().map_err(cannot_listen)?.port());
    let query = encode_pairs(&[
        ("client_id", id),
        ("redirect_uri", &back),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("state", &state),
        ("code_challenge", &challenge(&verifier)),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "select_account consent"),
    ]);
    open_browser(&format!("{}?{query}", google.sign_in_page))?;

    let (mut browser, answer) = wait_for_answer(&listener, &state, keep_waiting)?;
    let result = answer.and_then(|code| {
        let fields = [("grant_type", "authorization_code"), ("redirect_uri", &back), ("code_verifier", &verifier)];
        // The code is still encoded as it was in the address.
        let refresh = trade(google, &format!("{}&code={code}", encode_pairs(&fields)))?;
        if !keep_waiting() {
            return Err("Connecting was cancelled.".into());
        }
        secrets.save(SecretKind::GoogleDrive, &refresh)
    });
    match &result {
        Ok(()) => show(&mut browser, "200 OK", "Connected", "You can close this tab and go back to Metal TV."),
        Err(why) => show(&mut browser, "200 OK", "Not connected", &format!("{why} Go back to Metal TV.")),
    }
    result
}

/// The code for the sign-in, for the token that keeps the user signed in.
fn trade(google: &Google, fields: &str) -> Result<Secret, String> {
    let reply = token_request(google, fields).map_err(|e| match e {
        DriveError::Later(why) | DriveError::Failed(why) => why,
        _ => "Google didn't accept the sign-in. Try again.".to_owned(),
    })?;
    // On Google's page, the user can sign in without giving access.
    if !reply["scope"].as_str().unwrap_or_default().split(' ').any(|s| s == SCOPE) {
        return Err("Metal TV didn't get access to Google Drive. Try again and tick the box for it.".into());
    }
    match reply["refresh_token"].as_str() {
        Some(token) if !token.is_empty() => Ok(Secret(token.into())),
        _ => Err("Google didn't complete the sign-in. Try again.".into()),
    }
}

/// Waits for the browser to come back from Google with our `state`. Everything else gets a short
/// answer, and a connection that stays silent holds up nothing.
fn wait_for_answer(
    listener: &TcpListener,
    state: &str,
    keep_waiting: &dyn Fn() -> bool,
) -> Result<(TcpStream, Result<String, String>), String> {
    let mut open: Vec<(TcpStream, Vec<u8>)> = Vec::new();
    while keep_waiting() {
        while let Ok((stream, _)) = listener.accept() {
            if stream.set_nonblocking(true).is_ok() {
                open.push((stream, Vec::new()));
            }
        }
        for (mut stream, mut request) in std::mem::take(&mut open) {
            let mut chunk = [0; 4096];
            let waiting = loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break false,
                    Ok(got) => request.extend_from_slice(&chunk[..got]),
                    Err(e) => break e.kind() == ErrorKind::WouldBlock,
                }
                if request.len() > MAX_REQUEST {
                    break false;
                }
            };
            if !request.windows(4).any(|w| w == b"\r\n\r\n") {
                if waiting {
                    open.push((stream, request));
                }
                continue;
            }
            let request = String::from_utf8_lossy(&request);
            let address = request.split(' ').nth(1).unwrap_or_default();
            let query = address.split_once('?').map_or("", |(_, query)| query);
            let field = |name: &str| {
                query.split('&').filter_map(|pair| pair.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
            };
            if field("state") == Some(state) {
                match (field("code"), field("error")) {
                    (Some(code), _) => return Ok((stream, Ok(code.to_owned()))),
                    (_, Some("access_denied")) => {
                        return Ok((stream, Err("Access to Google Drive wasn't given.".into())))
                    }
                    _ => return Ok((stream, Err("Google couldn't sign you in. Try again.".into()))),
                }
            }
            show(&mut stream, "404 Not Found", "Nothing here", "Go back to Metal TV.");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("Connecting was cancelled.".into())
}

/// Answers the browser with a small page. If that fails, the app still shows how it went.
fn show(browser: &mut TcpStream, status: &str, title: &str, text: &str) {
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\"><title>Metal TV</title><body style=\"font:18px system-ui;max-width:32em;margin:15vh auto;padding:0 1em\"><h1>{title}</h1><p>{text}</p></body></html>"
    );
    let _ = browser.set_nonblocking(false);
    let _ = browser.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = write!(
        browser,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn challenge_matches_the_example_in_the_standard() {
        // RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(super::challenge(verifier), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }
}
