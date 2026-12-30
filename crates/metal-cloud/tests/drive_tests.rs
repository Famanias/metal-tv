//! The Drive client and the sign-in against a pretend Google on this PC. Nothing here contacts
//! the real one.

use metal_cloud::drive::{md5_of, Drive, DriveError, FileKind, GoogleDrive, NewFile};
use metal_cloud::http::{send_bytes, SendError, Url};
use metal_cloud::secrets::{Secret, SecretKind, SecretStore};
use metal_cloud::signin::{sign_in_at, Google};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MB: u64 = 1024 * 1024;
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// In everything secret here, so one check finds any of it in an error.
const MARK: &str = "sEcReT";

#[derive(Default)]
struct State {
    address: String,
    /// `METHOD /path`, headers and body of every request.
    requests: Vec<(String, Vec<u8>)>,
    /// Answers given instead of the usual one: part of the request line, status, body.
    answers: Vec<(&'static str, u16, String)>,
    /// Refresh token to account number. Access tokens are `<MARK>-access-<account>-<count>`.
    accounts: BTreeMap<String, u32>,
    tokens: u32,
    /// Access tokens below this one have run out.
    oldest_token: u32,
    granted: String,
    files: BTreeMap<String, (Value, Vec<u8>)>,
    unfinished: Option<(Value, Vec<u8>)>,
    /// Hang up after this many bytes of an upload, once.
    cut_at: Option<usize>,
}

/// Credential Manager can lose entries that are written at the same time, so tests that use it take
/// turns.
fn take_turns() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

struct Pretend {
    state: Arc<Mutex<State>>,
    secrets: SecretStore,
}

impl Drop for Pretend {
    fn drop(&mut self) {
        let _ = self.secrets.delete(SecretKind::GoogleDrive);
    }
}

impl Pretend {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let state = State {
            address: format!("http://{}", listener.local_addr().unwrap()),
            accounts: BTreeMap::from([(format!("{MARK}-refresh-1"), 1), (format!("{MARK}-refresh-2"), 2)]),
            granted: format!("openid {SCOPE}"),
            ..Default::default()
        };
        let state = Arc::new(Mutex::new(state));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &shared);
            }
        });
        let secrets = SecretStore::named(&format!("MetalTV-test-{}", uuid::Uuid::new_v4()));
        Self { state, secrets }
    }

    fn signed_in() -> Self {
        let pretend = Self::new();
        pretend.use_account(1);
        pretend
    }

    fn use_account(&self, number: u32) {
        let refresh = Secret(format!("{MARK}-refresh-{number}"));
        self.secrets.save(SecretKind::GoogleDrive, &refresh).unwrap();
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn google(&self) -> Google {
        Google::pretend(&self.state().address)
    }

    /// Like starting the program again.
    fn drive(&self) -> GoogleDrive {
        GoogleDrive::at(self.google(), self.secrets.clone())
    }

    /// Requests so far whose first line has `part` in it.
    fn count(&self, part: &str) -> usize {
        self.state().requests.iter().filter(|(head, _)| head.lines().next().unwrap().contains(part)).count()
    }
}

fn answer(mut stream: TcpStream, shared: &Mutex<State>) {
    let (mut request, mut chunk) = (Vec::new(), vec![0; 64 * 1024]);
    let head_end = loop {
        if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut chunk) {
            Ok(got) if got > 0 => request.extend_from_slice(&chunk[..got]),
            _ => return,
        }
    };
    let head = String::from_utf8(request[..head_end].to_vec()).unwrap();
    let mut body = request.split_off(head_end);
    let length = header(&head, "Content-Length").map_or(0, |n| n.parse().unwrap());
    let cut = head.starts_with("PUT").then(|| shared.lock().unwrap().cut_at).flatten().filter(|at| length > *at);
    while body.len() < cut.unwrap_or(length) {
        match stream.read(&mut chunk) {
            Ok(got) if got > 0 => body.extend_from_slice(&chunk[..got]),
            _ => break,
        }
    }
    let mut state = shared.lock().unwrap();
    state.requests.push((head.clone(), if head.starts_with("PUT") { vec![] } else { body.clone() }));
    let arrived = body.len() == length;
    let (status, headers, reply) = respond(&mut state, &head, body);
    if cut.is_some() {
        state.cut_at = None;
    }
    if !arrived {
        return;
    }
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().filter_map(|l| l.split_once(": ")).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

fn respond(state: &mut State, head: &str, body: Vec<u8>) -> (u16, String, String) {
    let line = head.lines().next().unwrap();
    let ok = |json: Value| (200, String::new(), json.to_string());
    if let Some(i) = state.answers.iter().position(|(part, ..)| line.contains(part)) {
        let (_, status, reply) = state.answers.remove(i);
        return (status, String::new(), reply);
    }
    if line.starts_with("POST /token") {
        let form = String::from_utf8(body).unwrap();
        assert!(form.contains("client_id=pretend-id&client_secret=pretend-secret"));
        let refresh = form.split('&').find_map(|f| f.strip_prefix("refresh_token="));
        let account = match refresh {
            Some(refresh) => state.accounts.get(refresh).copied(),
            None => Some(1),
        };
        let Some(account) = account else {
            return (400, String::new(), json!({ "error": "invalid_grant", "about": MARK }).to_string());
        };
        state.tokens += 1;
        return ok(json!({
            "access_token": format!("{MARK}-access-{account}-{}", state.tokens),
            "expires_in": 3599,
            "scope": state.granted,
            "refresh_token": format!("{MARK}-refresh-{account}"),
        }));
    }
    if line.starts_with("PUT /session?") {
        assert_eq!(header(head, "Authorization"), None, "the address is enough");
        return respond_upload(state, header(head, "Content-Range").unwrap(), body);
    }

    let token = header(head, "Authorization").and_then(|t| t.strip_prefix("Bearer ")).unwrap();
    let mut parts = token.rsplit('-');
    let count: u32 = parts.next().unwrap().parse().unwrap();
    let account = parts.next().unwrap();
    if count < state.oldest_token {
        return (401, String::new(), json!({ "error": { "message": token } }).to_string());
    }
    let address = line.split(' ').nth(1).unwrap();
    let (path, query) = address.split_once('?').unwrap();
    match (line.split(' ').next().unwrap(), path) {
        ("GET", "/drive/v3/about") => ok(json!({
            "user": { "permissionId": account, "emailAddress": "player@example.com" },
            "storageQuota": { "limit": "16106127360", "usage": "6106127360" },
        })),
        ("GET", "/drive/v3/files/generateIds") => ok(json!({ "ids": ["new-id"] })),
        ("GET", "/drive/v3/files") if query.contains("key%3D%27by%27%20and%20value%3D%27phone%27") => {
            assert!(query.contains("trashed%3Dfalse"));
            // One on a page.
            let from = query.split("pageToken=").nth(1).map_or(0, |n| n.parse().unwrap());
            let phone = |about: &Value| about["appProperties"]["by"] == "phone";
            let all: Vec<_> = state.files.iter().filter(|(_, (about, _))| phone(about)).collect();
            let files = all.iter().skip(from).take(1).map(|(id, (about, bytes))| {
                json!({ "id": id, "appProperties": about["appProperties"], "createdTime": "2026-12-30T09:00:00.000Z",
                    "size": bytes.len().to_string(), "md5Checksum": md5(bytes).to_uppercase() })
            });
            let mut page = json!({ "files": files.collect::<Vec<_>>() });
            if from + 1 < all.len() {
                page["nextPageToken"] = json!((from + 1).to_string());
            }
            ok(page)
        }
        ("GET", "/drive/v3/files") => {
            assert!(query.contains("key%3D%27metal%27%20and%20value%3D%27folder%27") && query.contains("trashed%3Dfalse"));
            let folder = state.files.iter().find(|(_, (about, _))| about["appProperties"]["metal"] == "folder");
            ok(json!({ "files": folder.map(|(id, _)| json!({ "id": id })).into_iter().collect::<Vec<_>>() }))
        }
        ("POST", "/drive/v3/files") => {
            state.files.insert("folder-id".into(), (serde_json::from_slice(&body).unwrap(), vec![]));
            ok(json!({ "id": "folder-id" }))
        }
        ("POST", "/upload/drive/v3/files") if query.contains("uploadType=resumable") => {
            state.unfinished = Some((serde_json::from_slice(&body).unwrap(), vec![]));
            // Real ones are long too.
            let location = format!("Location: {}/session?upload_id={MARK}{}\r\n", state.address, "x".repeat(300));
            (200, location, String::new())
        }
        (method, path) if path.starts_with("/upload/drive/v3/files") => {
            let boundary = header(head, "Content-Type").unwrap().split_once("boundary=").unwrap().1;
            let text = String::from_utf8(body).unwrap();
            let parts: Vec<_> = text.split(&format!("--{boundary}")).collect();
            assert_eq!(parts.len(), 4);
            let content = |part: &str| part.split_once("\r\n\r\n").unwrap().1.strip_suffix("\r\n").unwrap().to_owned();
            let about: Value = serde_json::from_str(&content(parts[1])).unwrap();
            let id = match about["id"].as_str() {
                Some(id) => id.to_owned(),
                None => path.rsplit('/').next().unwrap().to_owned(),
            };
            if (method == "POST") == state.files.contains_key(&id) {
                return (if method == "POST" { 409 } else { 404 }, String::new(), String::new());
            }
            state.files.insert(id.clone(), (about, content(parts[2]).into_bytes()));
            ok(json!({ "id": id }))
        }
        ("GET", path) if query == "alt=media" => {
            let Some((_, bytes)) = state.files.get(path.rsplit('/').next().unwrap()) else {
                return (404, String::new(), MARK.into());
            };
            let from = header(head, "Range").map(|r| r.strip_prefix("bytes=").unwrap().trim_end_matches('-'));
            let from: usize = from.map_or(0, |n| n.parse().unwrap());
            if from > 0 && from >= bytes.len() {
                return (416, String::new(), MARK.into());
            }
            (if from > 0 { 206 } else { 200 }, String::new(), String::from_utf8(bytes[from..].to_vec()).unwrap())
        }
        ("PATCH", path) => {
            let change: Value = serde_json::from_slice(&body).unwrap();
            let (about, _) = state.files.get_mut(path.rsplit('/').next().unwrap()).unwrap();
            // Only the properties named change, as Google does it.
            for (name, value) in change["appProperties"].as_object().unwrap() {
                about["appProperties"][name] = value.clone();
            }
            ok(json!({ "id": "x" }))
        }
        ("DELETE", path) => match state.files.remove(path.rsplit('/').next().unwrap()) {
            Some(_) => (204, String::new(), String::new()),
            None => (404, String::new(), MARK.into()),
        },
        ("GET", path) => match state.files.get(path.rsplit('/').next().unwrap()) {
            Some((_, bytes)) => ok(json!({ "size": bytes.len().to_string(), "md5Checksum": md5(bytes), "trashed": false })),
            None => (404, String::new(), MARK.into()),
        },
        _ => panic!("unexpected: {line}"),
    }
}

fn respond_upload(state: &mut State, range: &str, body: Vec<u8>) -> (u16, String, String) {
    let Some((about, bytes)) = &mut state.unfinished else {
        return (404, String::new(), String::new());
    };
    let (part, size) = range.strip_prefix("bytes ").unwrap().split_once('/').unwrap();
    if let Some((from, _)) = part.split_once('-') {
        assert_eq!(from.parse::<usize>().unwrap(), bytes.len(), "goes on where it stopped");
        bytes.extend_from_slice(&body);
        // Like Google, only whole blocks are kept of a piece that broke off.
        if bytes.len() < size.parse().unwrap() {
            bytes.truncate(bytes.len() / (256 * 1024) * (256 * 1024));
        }
    }
    if bytes.len() == size.parse::<usize>().unwrap() {
        let id = about["id"].as_str().unwrap().to_owned();
        let done = state.unfinished.take().unwrap();
        state.files.insert(id, done);
        return (200, String::new(), "{}".into());
    }
    let range = if bytes.is_empty() { String::new() } else { format!("Range: bytes=0-{}\r\n", bytes.len() - 1) };
    (308, range, String::new())
}

fn md5(bytes: &[u8]) -> String {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), bytes).unwrap();
    md5_of(file.path(), &mut || true).unwrap().unwrap()
}

/// The error, after checking that there's nothing secret in it.
fn error<T>(result: Result<T, DriveError>) -> DriveError {
    let error = result.err().expect("an error");
    let text = format!("{error:?}");
    assert!(!text.contains(MARK) && !text.contains("session") && !text.contains("player@"), "leaked: {text}");
    error
}

fn video(size: u64) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    // Never the same at two places a piece apart, so a mix-up shows.
    let bytes: Vec<u8> = (0..size / 4).flat_map(|n| (n as u32).to_le_bytes()).collect();
    file.write_all(&bytes).unwrap();
    file
}

fn new_file(kind: FileKind) -> NewFile {
    NewFile { id: "new-id".into(), name: "Ace é.mp4".into(), parent: "folder-id".into(), clip_id: "clip-1".into(), kind }
}

#[test]
fn a_broken_upload_goes_on_after_a_restart_and_is_identical() {
    let _turn = take_turns();
    let pretend = Pretend::signed_in();
    let file = video(20 * MB);
    let drive = pretend.drive();
    let address = drive.start_upload(&new_file(FileKind::Video), 20 * MB).unwrap();

    // Stopped inside the first piece.
    let stopped = drive.upload(&address, file.path(), &mut |sent| sent < 3 * MB);
    assert_eq!(error(stopped), DriveError::Cancelled);
    // The server only sees that when it reads on.
    let kept = |pretend: &Pretend| pretend.state().unfinished.as_ref().unwrap().1.len() as u64;
    let end = Instant::now() + Duration::from_secs(60);
    while kept(&pretend) == 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    let first = kept(&pretend);
    assert!((1..=4 * MB).contains(&first), "{first}");

    // The line breaks in the piece after that.
    pretend.state().cut_at = Some(5 * MB as usize);
    let broken = error(pretend.drive().upload(&address, file.path(), &mut |_| true));
    assert!(matches!(broken, DriveError::Later(_)), "{broken:?}");
    let second = kept(&pretend);
    assert!(second >= first + 4 * MB, "{second}");

    let mut progress = vec![];
    pretend
        .drive()
        .upload(&address, file.path(), &mut |sent| {
            progress.push(sent);
            true
        })
        .unwrap();
    assert_eq!((progress[0], *progress.last().unwrap()), (second, 20 * MB));
    assert!(progress.windows(2).all(|p| p[0] <= p[1]));
    let copy = pretend.drive().file("new-id").unwrap();
    assert_eq!(copy.size, 20 * MB);
    assert_eq!(Some(copy.md5), md5_of(file.path(), &mut || true).unwrap());
    let state = pretend.state();
    let (about, bytes) = &state.files["new-id"];
    assert!(*bytes == std::fs::read(file.path()).unwrap());
    assert_eq!(about["appProperties"], json!({ "metal": "clip", "by": "pc", "clip": "clip-1" }));
    assert_eq!((about["name"].as_str(), &about["parents"]), (Some("Ace é.mp4"), &json!(["folder-id"])));
    drop(state);

    // Google forgets the address once it's done.
    assert_eq!(error(drive.upload(&address, file.path(), &mut |_| true)), DriveError::Gone);
}

#[test]
fn the_access_token_is_renewed_once_and_follows_the_sign_in() {
    let _turn = take_turns();
    let pretend = Pretend::signed_in();
    let drive = pretend.drive();
    let about = drive.about().unwrap();
    assert_eq!((about.account.as_str(), about.email.as_str()), ("1", "player@example.com"));
    assert_eq!((about.used, about.limit), (6_106_127_360, Some(16_106_127_360)));
    assert_eq!(about.free(), Some(10_000_000_000));
    drive.about().unwrap();
    assert_eq!(pretend.count("/token"), 1, "kept in memory");

    pretend.state().oldest_token = 2;
    drive.about().unwrap();
    assert_eq!((pretend.count("/token"), pretend.count("/about")), (2, 4));

    // Refused again with a new one: no endless loop.
    pretend.state().oldest_token = 100;
    assert_eq!(error(drive.about()), DriveError::SignedOut);
    assert_eq!((pretend.count("/token"), pretend.count("/about")), (3, 6));
    pretend.state().oldest_token = 0;

    pretend.use_account(2);
    assert_eq!(drive.about().unwrap().account, "2");

    pretend.state().accounts.clear();
    assert_eq!(error(pretend.drive().about()), DriveError::SignedOut);

    pretend.secrets.delete(SecretKind::GoogleDrive).unwrap();
    let before = pretend.state().requests.len();
    let file = video(MB);
    let address = format!("{}/session?upload_id=1", pretend.state().address);
    assert_eq!(error(drive.about()), DriveError::SignedOut);
    assert_eq!(error(drive.upload(&address, file.path(), &mut |_| true)), DriveError::SignedOut);
    assert_eq!(pretend.state().requests.len(), before, "no request while not connected");
}

#[test]
fn googles_errors_mean_what_the_uploader_expects() {
    let _turn = take_turns();
    let pretend = Pretend::signed_in();
    let drive = pretend.drive();
    let reason = |reason: &str| json!({ "error": { "message": MARK, "errors": [{ "reason": reason }] } }).to_string();
    let later = |e: &DriveError| matches!(e, DriveError::Later(_));
    let failed = |e: &DriveError| matches!(e, DriveError::Failed(_));
    type Check<'a> = &'a dyn Fn(&DriveError) -> bool;
    let cases: [(u16, String, Check); 13] = [
        (403, reason("storageQuotaExceeded"), &|e| *e == DriveError::Full),
        (403, reason("userRateLimitExceeded"), &later),
        (403, reason("rateLimitExceeded"), &later),
        (403, reason("insufficientPermissions"), &|e| *e == DriveError::SignedOut),
        (403, reason("somethingElse"), &failed),
        (404, MARK.into(), &|e| *e == DriveError::Gone),
        (410, MARK.into(), &|e| *e == DriveError::Gone),
        (409, MARK.into(), &|e| *e == DriveError::Exists),
        (429, MARK.into(), &later),
        (500, MARK.into(), &later),
        (503, MARK.into(), &later),
        (400, MARK.into(), &failed),
        (200, MARK.into(), &later),
    ];
    for (status, body, check) in &cases {
        pretend.state().answers.push(("/upload/", *status, body.clone()));
        let found = error(drive.start_upload(&new_file(FileKind::Video), 1));
        assert!(check(&found), "HTTP {status} {body}: {found:?}");
    }

    // The same while sending, where Drive filling up is most likely.
    let file = video(MB);
    let address = drive.start_upload(&new_file(FileKind::Video), MB).unwrap();
    for (status, body, check) in &cases[..11] {
        pretend.state().answers.push(("PUT /session", *status, body.clone()));
        let found = error(drive.upload(&address, file.path(), &mut |_| true));
        assert!(check(&found), "HTTP {status} {body}: {found:?}");
    }

    for (status, body, check) in [
        (400, json!({ "error": "invalid_client", "about": MARK }).to_string(), &failed as Check),
        (503, MARK.into(), &later),
    ] {
        pretend.state().answers.push(("/token", status, body));
        let found = error(pretend.drive().about());
        assert!(check(&found), "HTTP {status}: {found:?}");
    }

    // Nobody is listening there.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let drive = GoogleDrive::at(Google::pretend(&format!("http://{closed}")), pretend.secrets.clone());
    assert!(later(&error(drive.about())));
}

#[test]
fn the_folder_and_small_files_are_made_once() {
    let _turn = take_turns();
    let pretend = Pretend::signed_in();
    let drive = pretend.drive();
    assert_eq!(drive.folder().unwrap(), "folder-id");
    assert_eq!(pretend.drive().folder().unwrap(), "folder-id");
    assert_eq!(pretend.count("POST /drive/v3/files"), 1);
    assert_eq!(pretend.state().files["folder-id"].0["appProperties"], json!({ "metal": "folder", "by": "pc" }));
    assert_eq!(drive.new_id().unwrap(), "new-id");

    let mut details = new_file(FileKind::Details);
    drive.put_small(&details, b"{\"title\":\"Ace\"}").unwrap();
    details.name = "Renamed.json".into();
    drive.put_small(&details, b"{}\r\n").unwrap();
    let state = pretend.state();
    let (about, bytes) = &state.files["new-id"];
    assert_eq!((state.files.len(), bytes.as_slice()), (2, &b"{}\r\n"[..]));
    assert_eq!((&about["name"], &about["appProperties"]["metal"]), (&json!("Renamed.json"), &json!("details")));
}

#[test]
fn what_the_phone_made_is_found_downloaded_and_claimed() {
    let _turn = take_turns();
    let pretend = Pretend::signed_in();
    let drive = pretend.drive();
    assert_eq!(drive.phone_files().unwrap(), []);
    // More than fits in a reply that's kept in memory.
    let video: Vec<u8> = (0..3 * MB / 8).flat_map(|n| format!("{n:08}").into_bytes()).collect();
    let put = |id: &str, by: &str, kind: &str, bytes: &[u8]| {
        let about = json!({ "appProperties": { "metal": kind, "by": by, "clip": "clip-1" } });
        pretend.state().files.insert(id.into(), (about, bytes.to_vec()));
    };
    put("a-video", "phone", "clip", &video);
    put("b-details", "phone", "details", b"{}");
    put("c-old", "pc", "clip", b"x");

    let found = drive.phone_files().unwrap();
    assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["a-video", "b-details"], "of all pages");
    assert_eq!((found[0].property("metal"), found[0].property("clip")), ("clip", "clip-1"));
    assert_eq!((found[0].property("missing"), found[0].size), ("", 3 * MB));
    assert_eq!(found[0].md5, md5(&video));
    assert_eq!(drive.read_small("b-details").unwrap(), b"{}");

    let folder = tempfile::tempdir().unwrap();
    let part = folder.path().join("video.part");
    let stopped = drive.download("a-video", &part, &mut |got| got < MB);
    assert_eq!(error(stopped), DriveError::Cancelled);
    let kept = std::fs::metadata(&part).unwrap().len();
    assert!((MB..2 * MB).contains(&kept), "{kept}");
    let mut progress = vec![];
    // The token has run out in the meantime.
    pretend.state().oldest_token = 2;
    drive.download("a-video", &part, &mut |got| {
        progress.push(got);
        true
    })
    .unwrap();
    assert!(progress[0] > kept, "goes on where it stopped");
    assert!(std::fs::read(&part).unwrap() == video);
    drive.download("a-video", &part, &mut |_| true).unwrap();
    assert!(std::fs::read(&part).unwrap() == video, "there's nothing after the end");

    // An answer with the whole file, although only the rest was asked for.
    std::fs::write(&part, b"start").unwrap();
    pretend.state().answers.push(("a-video", 200, "all of it".into()));
    drive.download("a-video", &part, &mut |_| true).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), b"all of it");
    pretend.state().answers.push(("a-video", 503, MARK.into()));
    assert!(matches!(error(drive.download("a-video", &part, &mut |_| true)), DriveError::Later(_)));
    assert_eq!(std::fs::read(&part).unwrap(), b"all of it", "an error isn't saved as video");

    drive.claim("a-video").unwrap();
    assert_eq!(pretend.state().files["a-video"].0["appProperties"], json!({ "metal": "clip", "by": "pc", "clip": "clip-1" }));
    drive.delete("b-details").unwrap();
    drive.delete("b-details").unwrap();
    assert_eq!(drive.phone_files().unwrap(), []);
    assert_eq!(error(drive.download("gone", &folder.path().join("x"), &mut |_| true)), DriveError::Gone);
}

#[test]
fn only_googles_addresses_have_a_query_and_long_replies_are_an_error() {
    let address = "https://example.com/upload?upload_id=1";
    assert!(Url::parse(address).is_err());
    assert_eq!(Url::with_query(address).ok().unwrap().path, "/upload?upload_id=1");
    assert_eq!(Url::with_query("https://example.com?a=1").ok().unwrap().host(), "example.com");
    assert!(Url::with_query("http://example.com/?a=1").is_err(), "still only https");

    let pretend = Pretend::new();
    pretend.state().answers.push(("/long", 200, "x".repeat(2 * MB as usize)));
    let url = Url::parse(&format!("{}/long", pretend.state().address)).unwrap();
    let Err(SendError::Failed(why)) = send_bytes("GET", &url, &[], None, &mut |_| true) else {
        panic!("a cut-off reply was taken as whole");
    };
    assert!(why.contains("too long"), "{why}");
}

#[test]
fn md5_is_right_and_can_be_stopped() {
    assert_eq!(md5(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(md5(b""), "d41d8cd98f00b204e9800998ecf8427e");
    let file = video(MB);
    assert_eq!(md5_of(file.path(), &mut || false).unwrap(), None);
    assert!(md5_of(&file.path().with_extension("missing"), &mut || true).is_err());
}

fn visit(back: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(back.strip_prefix("http://").unwrap()).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

/// Signs in with a browser that asks for `paths`, with `STATE` filled in. Returns the result and
/// the last page.
fn sign_in_with(pretend: &Pretend, paths: &'static [&'static str]) -> (Result<(), String>, String) {
    let browser = Mutex::new(None);
    let open = |address: &str| {
        let query = address.split_once("/auth?").unwrap().1;
        let field = |name: &str| {
            let pair = query.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap();
            pair.replace("%3A", ":").replace("%2F", "/").replace("%20", " ")
        };
        assert_eq!((field("scope").as_str(), field("access_type").as_str()), (SCOPE, "offline"));
        assert_eq!(field("prompt"), "select_account consent");
        assert_eq!((field("code_challenge_method").as_str(), field("code_challenge").len()), ("S256", 43));
        let (back, state) = (field("redirect_uri"), field("state"));
        *browser.lock().unwrap() = Some(std::thread::spawn(move || {
            // Browsers open spare connections and send nothing on them.
            let _silent = TcpStream::connect(back.strip_prefix("http://").unwrap()).unwrap();
            paths.iter().fold(String::new(), |_, path| visit(&back, &path.replace("STATE", &state)))
        }));
        Ok(())
    };
    let end = Instant::now() + Duration::from_secs(90);
    let result = sign_in_at(&pretend.google(), &pretend.secrets, &open, &|| Instant::now() < end);
    let page = browser.lock().unwrap().take().unwrap().join().unwrap();
    for text in [&page, result.as_ref().err().unwrap_or(&String::new())] {
        assert!(!text.contains(MARK), "leaked: {text}");
    }
    (result, page)
}

#[test]
fn signing_in_ignores_everything_but_googles_answer() {
    let _turn = take_turns();
    let pretend = Pretend::new();
    let (result, page) = sign_in_with(
        &pretend,
        &["/favicon.ico", "/?state=wrong&code=stolen", "/?code=stolen", "/?state=STATE&code=4%2Fgood&scope=x"],
    );
    result.unwrap();
    assert!(page.contains("Connected") && page.contains("go back to Metal TV"), "{page}");
    let saved = pretend.secrets.load(SecretKind::GoogleDrive).unwrap().unwrap();
    assert_eq!(saved.0, format!("{MARK}-refresh-1"));
    let state = pretend.state();
    assert_eq!(state.requests.len(), 1, "only the right answer was used");
    let form = String::from_utf8(state.requests[0].1.clone()).unwrap();
    assert!(form.contains("&code=4%2Fgood") && form.contains("code_verifier=") && !form.contains("stolen"), "{form}");
}

#[test]
fn a_sign_in_without_access_saves_nothing() {
    let _turn = take_turns();
    let refused = Pretend::new();
    let (result, page) = sign_in_with(&refused, &["/?error=access_denied&state=STATE"]);
    assert!(result.unwrap_err().contains("wasn't given") && page.contains("Not connected"));
    assert_eq!(refused.state().requests.len(), 0);

    let unticked = Pretend::new();
    unticked.state().granted = "openid".into();
    let (result, _) = sign_in_with(&unticked, &["/?state=STATE&code=good"]);
    assert!(result.unwrap_err().contains("tick the box"));

    let too_late = Pretend::new();
    too_late.state().answers.push(("/token", 400, json!({ "error": "invalid_grant", "about": MARK }).to_string()));
    let (result, _) = sign_in_with(&too_late, &["/?state=STATE&code=old"]);
    assert!(result.unwrap_err().contains("Try again"));

    let cancelled = Pretend::new();
    let result = sign_in_at(&cancelled.google(), &cancelled.secrets, &|_| Ok(()), &|| false);
    assert!(result.unwrap_err().contains("cancelled"));

    for pretend in [refused, unticked, too_late, cancelled] {
        assert_eq!(pretend.secrets.load(SecretKind::GoogleDrive).unwrap(), None);
    }
}
