//! What uploading needs from the user's Google Drive. The app only ever asks for `drive.file`, so
//! it sees the files Metal TV made and nothing else.

use crate::http::{self, encode_pairs, percent_encode, Reply, SendError, Url};
use crate::secrets::{Secret, SecretKind, SecretStore};
use crate::signin::{token_request, Google};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Security::Cryptography::*;

/// The folder on Drive that everything goes in.
pub const FOLDER_NAME: &str = "Metal TV";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveError {
    /// `on_progress` said to stop. What was sent so far is kept, and the upload can go on later.
    Cancelled,
    /// The sign-in no longer works. Only signing in again helps.
    SignedOut,
    /// Google says there's no room left.
    Full,
    /// The file or the unfinished upload isn't there any more.
    Gone,
    /// A file with this ID was already made.
    Exists,
    /// Worth trying again: no connection, or Google is busy. The text is for the user.
    Later(String),
    /// Trying again won't help. The text is for the user.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// Google's own ID for the account, which stays the same if the address changes.
    pub account: String,
    pub email: String,
    /// Bytes used, also by Gmail and Google Photos.
    pub used: u64,
    /// `None` if the account has no limit.
    pub limit: Option<u64>,
}

impl About {
    /// Bytes left. `None` if the account has no limit.
    pub fn free(&self) -> Option<u64> {
        self.limit.map(|limit| limit.saturating_sub(self.used))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Video,
    /// Title, tags, note, edits and so on, as JSON.
    Details,
    /// The small preview picture, with hidden parts covered.
    Picture,
}

/// A file to make on Drive. Its ID is asked for and saved first, so trying again after a lost
/// reply gives `Exists` instead of a second copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    pub id: String,
    pub name: String,
    pub parent: String,
    /// `ClipMetadata::id` of the clip this belongs to.
    pub clip_id: String,
    pub kind: FileKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub size: u64,
    /// Lowercase hex.
    pub md5: String,
    pub trashed: bool,
}

/// A file that the phone app made and the PC hasn't dealt with yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoneFile {
    pub id: String,
    /// `appProperties`, as anyone with access to them could have written them. `metal` says what the
    /// file is: `clip`, `details` and `picture` as in `FileKind`, or `change`. `clip` is the ID of
    /// the clip it's about, which a change needn't have.
    pub properties: BTreeMap<String, String>,
    /// As Drive writes it, so it can be sorted: `2026-12-30T09:13:52.000Z`.
    pub created: String,
    /// 0 for a file without contents.
    pub size: u64,
    /// Lowercase hex, or empty for a file without contents.
    pub md5: String,
}

impl PhoneFile {
    pub fn property(&self, name: &str) -> &str {
        self.properties.get(name).map_or("", String::as_str)
    }
}

/// The one implementation is `GoogleDrive`; tests of the upload queue use a pretend one.
pub trait Drive {
    fn about(&self) -> Result<About, DriveError>;
    /// The `FOLDER_NAME` folder this app made, or a new one.
    fn folder(&self) -> Result<String, DriveError>;
    fn new_id(&self) -> Result<String, DriveError>;
    /// `Gone` if it was deleted for good.
    fn file(&self, id: &str) -> Result<RemoteFile, DriveError>;
    /// Starts an upload and returns its address, which works like a password: never log it.
    fn start_upload(&self, file: &NewFile, size: u64) -> Result<String, DriveError>;
    /// Sends what's still missing of `path` to an address from `start_upload`, also after the
    /// program was closed. `on_progress` gets the bytes Google has so far and returns `false` to
    /// stop. On a line that hangs, stopping can take until the request times out (a minute).
    fn upload(
        &self,
        address: &str,
        path: &Path,
        on_progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), DriveError>;
    /// Makes a small file, or replaces its contents if it's already there.
    fn put_small(&self, file: &NewFile, contents: &[u8]) -> Result<(), DriveError>;

    /// Every file marked `by=phone` that isn't in the trash, oldest first. All of them or an error.
    fn phone_files(&self) -> Result<Vec<PhoneFile>, DriveError>;
    /// The contents of a file of less than 1 MB.
    fn read_small(&self, id: &str) -> Result<Vec<u8>, DriveError>;
    /// Gets a file into `path`, going on after what's there already. `on_progress` gets the bytes
    /// that are there so far and returns `false` to stop. The caller compares size and MD5.
    fn download(&self, id: &str, path: &Path, on_progress: &mut dyn FnMut(u64) -> bool) -> Result<(), DriveError>;
    /// Marks a phone's file as the PC's, so `phone_files` leaves it out from now on.
    fn claim(&self, id: &str) -> Result<(), DriveError>;
    /// Deletes a file for good, past the trash. Not an error if it's gone already.
    fn delete(&self, id: &str) -> Result<(), DriveError>;
}

const FOLDER_TYPE: &str = "application/vnd.google-apps.folder";
/// Sent at a time. Google wants a multiple of 256 KB.
const PIECE: u64 = 8 * 1024 * 1024;

/// An access token, which lasts about an hour, and the sign-in it was made with.
struct Access {
    refresh: Secret,
    token: String,
    until: Instant,
}

/// Without a saved sign-in, everything returns `SignedOut` and no request is made.
pub struct GoogleDrive {
    google: Google,
    secrets: SecretStore,
    access: Mutex<Option<Access>>,
}

impl GoogleDrive {
    pub fn new(secrets: SecretStore) -> Self {
        Self::at(Google::real(), secrets)
    }

    /// With other addresses, for tests.
    pub fn at(google: Google, secrets: SecretStore) -> Self {
        Self { google, secrets, access: Mutex::new(None) }
    }

    fn sign_in(&self) -> Result<Secret, DriveError> {
        let saved = self.secrets.load(SecretKind::GoogleDrive).map_err(DriveError::Later)?;
        saved.filter(|s| !s.0.is_empty()).ok_or(DriveError::SignedOut)
    }

    /// An access token other than `refused`. The sign-in is looked up each time, because the app
    /// can change it, also to another account.
    fn access(&self, refused: Option<&str>) -> Result<String, DriveError> {
        let refresh = self.sign_in()?;
        let mut kept = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(a) = &*kept {
            if a.refresh == refresh && Instant::now() < a.until && refused != Some(&a.token) {
                return Ok(a.token.clone());
            }
        }
        let fields = [("grant_type", "refresh_token"), ("refresh_token", &refresh.0)];
        let reply = token_request(&self.google, &encode_pairs(&fields))?;
        let token = text(&reply["access_token"])?;
        // A minute early, so it doesn't run out on the way.
        let lasts = reply["expires_in"].as_u64().unwrap_or(0).clamp(60, 24 * 3600) - 60;
        let until = Instant::now() + Duration::from_secs(lasts);
        *kept = Some(Access { refresh, token: token.clone(), until });
        Ok(token)
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, String)],
        body: Option<&[u8]>,
    ) -> Result<Reply, DriveError> {
        let url = self.google.api.with_path(path.to_owned());
        let send = |token: &str| {
            let mut headers = headers.to_vec();
            headers.push(("Authorization", format!("Bearer {token}")));
            http::send_bytes(method, &url, &headers, body, &mut |_| true).map_err(lost)
        };
        let token = self.access(None)?;
        let mut reply = send(&token)?;
        if reply.status == 401 {
            reply = send(&self.access(Some(&token))?)?;
        }
        match reply.status {
            200..=299 => Ok(reply),
            _ => Err(refusal(&reply)),
        }
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, DriveError> {
        read_json(&self.call("GET", &format!("/drive/v3/{path}?{}", encode_pairs(query)), &[], None)?)
    }

    /// `POST` makes the file, `PATCH` replaces its name and contents.
    fn send_small(&self, method: &str, path: &str, about: &Value, file: &NewFile, contents: &[u8]) -> Result<(), DriveError> {
        let boundary = format!("metaltv-{}", uuid::Uuid::new_v4().simple());
        let mut body = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n--{boundary}\r\nContent-Type: {}\r\n\r\n",
            file.kind.media_type()
        )
        .into_bytes();
        body.extend_from_slice(contents);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let headers = [("Content-Type", format!("multipart/related; boundary={boundary}"))];
        let path = format!("/upload/drive/v3/files{path}?uploadType=multipart&fields=id");
        self.call(method, &path, &headers, Some(&body)).map(drop)
    }
}

impl FileKind {
    /// The phone finds files by this.
    fn property(self) -> &'static str {
        match self {
            Self::Video => "clip",
            Self::Details => "details",
            Self::Picture => "picture",
        }
    }

    fn media_type(self) -> &'static str {
        match self {
            Self::Video => "video/mp4",
            Self::Details => "application/json",
            Self::Picture => "image/jpeg",
        }
    }
}

/// Keeps what comes in a file, from `at` on.
struct Part<'a> {
    file: File,
    at: u64,
    /// Only what comes after `at` was asked for, and nothing has come yet.
    resuming: bool,
    on_progress: &'a mut dyn FnMut(u64) -> bool,
    /// Why saving stopped. Kept here, because the network code only knows its own errors.
    stopped: Option<DriveError>,
}

impl Part<'_> {
    fn save(&mut self, status: u16, piece: &[u8]) -> Result<(), DriveError> {
        let unwritable = |e: std::io::Error| DriveError::Later(format!("A download can't be saved: {e}."));
        if std::mem::take(&mut self.resuming) && status == 200 {
            // It's the whole file after all.
            self.file.set_len(0).and_then(|()| self.file.rewind()).map_err(unwritable)?;
            self.at = 0;
        }
        self.file.write_all(piece).map_err(unwritable)?;
        self.at += piece.len() as u64;
        if (self.on_progress)(self.at) { Ok(()) } else { Err(DriveError::Cancelled) }
    }
}

fn describe(file: &NewFile) -> Value {
    json!({
        "name": file.name,
        "mimeType": file.kind.media_type(),
        "appProperties": { "metal": file.kind.property(), "by": "pc", "clip": file.clip_id },
    })
}

fn describe_new(file: &NewFile) -> Value {
    let mut about = describe(file);
    about["id"] = json!(file.id);
    about["parents"] = json!([file.parent]);
    about
}

pub(crate) fn lost(error: SendError) -> DriveError {
    match error {
        SendError::Cancelled => DriveError::Cancelled,
        SendError::Failed(why) | SendError::Unconfirmed(why) => DriveError::Later(why),
    }
}

fn unusable() -> DriveError {
    DriveError::Later("Google sent an answer that can't be used.".into())
}

pub(crate) fn read_json(reply: &Reply) -> Result<Value, DriveError> {
    serde_json::from_slice(&reply.body).map_err(|_| unusable())
}

fn text(value: &Value) -> Result<String, DriveError> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(unusable)
}

/// Google sends 64-bit numbers as text.
fn number(value: &Value) -> Option<u64> {
    value.as_str()?.parse().ok()
}

/// In our own words, because Google's answer can repeat what it was sent.
pub(crate) fn refusal(reply: &Reply) -> DriveError {
    let busy = || DriveError::Later("Google is busy.".into());
    match reply.status {
        401 => DriveError::SignedOut,
        403 => {
            let json: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            match json["error"]["errors"][0]["reason"].as_str().unwrap_or_default() {
                "storageQuotaExceeded" => DriveError::Full,
                "rateLimitExceeded" | "userRateLimitExceeded" | "dailyLimitExceeded" => busy(),
                // Signed in, but without access to Drive.
                "insufficientPermissions" => DriveError::SignedOut,
                _ => DriveError::Failed("Google Drive doesn't allow this.".into()),
            }
        }
        404 | 410 => DriveError::Gone,
        409 => DriveError::Exists,
        408 | 429 | 500..=599 => busy(),
        status => DriveError::Failed(format!("Google Drive refused this (HTTP {status}).")),
    }
}

/// Where to go on, from the reply to an unfinished upload. `None` if Google has everything.
fn go_on_at(reply: &Reply) -> Result<Option<u64>, DriveError> {
    match (reply.status, &reply.range) {
        (200..=299, _) => Ok(None),
        // Without a range, Google has nothing yet.
        (308, None) => Ok(Some(0)),
        (308, Some(range)) => {
            let last = range.strip_prefix("bytes=0-").and_then(|n| n.trim().parse::<u64>().ok());
            Ok(Some(last.and_then(|n| n.checked_add(1)).ok_or_else(unusable)?))
        }
        // The address itself is the key here, not the sign-in.
        (401, _) => Err(DriveError::Gone),
        _ => Err(refusal(reply)),
    }
}

impl Drive for GoogleDrive {
    fn about(&self) -> Result<About, DriveError> {
        let fields = "user(permissionId,emailAddress),storageQuota(limit,usage)";
        let about = self.get("about", &[("fields", fields)])?;
        Ok(About {
            account: text(&about["user"]["permissionId"])?,
            email: text(&about["user"]["emailAddress"])?,
            used: number(&about["storageQuota"]["usage"]).unwrap_or(0),
            limit: number(&about["storageQuota"]["limit"]),
        })
    }

    fn folder(&self) -> Result<String, DriveError> {
        let q = format!(
            "appProperties has {{ key='metal' and value='folder' }} and mimeType='{FOLDER_TYPE}' and trashed=false"
        );
        // The oldest, so the answer stays the same if there are two.
        let query = [("q", q.as_str()), ("orderBy", "createdTime"), ("pageSize", "1"), ("fields", "files(id)")];
        let found = self.get("files", &query)?;
        let files = found["files"].as_array().ok_or_else(unusable)?;
        if let Some(folder) = files.first() {
            return text(&folder["id"]);
        }
        let folder = json!({
            "name": FOLDER_NAME,
            "mimeType": FOLDER_TYPE,
            "appProperties": { "metal": "folder", "by": "pc" },
        });
        let headers = [("Content-Type", "application/json; charset=UTF-8".to_owned())];
        let reply = self.call("POST", "/drive/v3/files?fields=id", &headers, Some(folder.to_string().as_bytes()))?;
        text(&read_json(&reply)?["id"])
    }

    fn new_id(&self) -> Result<String, DriveError> {
        let ids = self.get("files/generateIds", &[("count", "1"), ("space", "drive"), ("fields", "ids")])?;
        text(&ids["ids"][0])
    }

    fn file(&self, id: &str) -> Result<RemoteFile, DriveError> {
        let path = format!("files/{}", percent_encode(id));
        let file = self.get(&path, &[("fields", "size,md5Checksum,trashed")])?;
        Ok(RemoteFile {
            size: number(&file["size"]).ok_or_else(unusable)?,
            md5: text(&file["md5Checksum"])?.to_ascii_lowercase(),
            trashed: file["trashed"].as_bool().ok_or_else(unusable)?,
        })
    }

    fn start_upload(&self, file: &NewFile, size: u64) -> Result<String, DriveError> {
        let headers = [
            ("Content-Type", "application/json; charset=UTF-8".to_owned()),
            ("X-Upload-Content-Type", file.kind.media_type().to_owned()),
            ("X-Upload-Content-Length", size.to_string()),
        ];
        let path = "/upload/drive/v3/files?uploadType=resumable&fields=id";
        let about = describe_new(file).to_string();
        let reply = self.call("POST", path, &headers, Some(about.as_bytes()))?;
        reply.location.filter(|address| Url::with_query(address).is_ok()).ok_or_else(unusable)
    }

    fn upload(
        &self,
        address: &str,
        path: &Path,
        on_progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), DriveError> {
        // The address works without a token, but signed out means no requests at all.
        self.sign_in()?;
        let url = Url::with_query(address).map_err(|_| DriveError::Gone)?;
        let unreadable = |e: std::io::Error| DriveError::Failed(format!("Couldn't read the file: {e}"));
        let mut file = File::open(path).map_err(unreadable)?;
        let size = file.metadata().map_err(unreadable)?.len();
        if size == 0 {
            return Err(DriveError::Failed("The file is empty.".into()));
        }
        let ask = [("Content-Range", format!("bytes */{size}"))];
        let reply = http::send_bytes("PUT", &url, &ask, Some(&[]), &mut |_| true).map_err(lost)?;
        if reply.status == 400 {
            // Started for a file of another size.
            return Err(DriveError::Gone);
        }
        let Some(mut at) = go_on_at(&reply)? else {
            on_progress(size);
            return Ok(());
        };
        let mut piece = Vec::new();
        while at < size {
            if !on_progress(at) {
                return Err(DriveError::Cancelled);
            }
            piece.resize(PIECE.min(size - at) as usize, 0);
            file.seek(SeekFrom::Start(at)).map_err(unreadable)?;
            file.read_exact(&mut piece).map_err(unreadable)?;
            let last = at + piece.len() as u64 - 1;
            let range = [("Content-Range", format!("bytes {at}-{last}/{size}"))];
            let reply =
                http::send_bytes("PUT", &url, &range, Some(&piece), &mut |sent| on_progress(at + sent)).map_err(lost)?;
            match go_on_at(&reply)? {
                None => return Ok(()),
                Some(next) if next > at => at = next,
                Some(_) => break,
            }
        }
        // Google has it all but didn't finish, or took nothing of the last piece.
        Err(unusable())
    }

    fn put_small(&self, file: &NewFile, contents: &[u8]) -> Result<(), DriveError> {
        match self.send_small("POST", "", &describe_new(file), file, contents) {
            Err(DriveError::Exists) => {
                let path = format!("/{}", percent_encode(&file.id));
                self.send_small("PATCH", &path, &describe(file), file, contents)
            }
            done => done,
        }
    }

    fn phone_files(&self) -> Result<Vec<PhoneFile>, DriveError> {
        let q = "appProperties has { key='by' and value='phone' } and trashed=false";
        let fields = "nextPageToken,files(id,appProperties,createdTime,size,md5Checksum)";
        let (mut found, mut page) = (Vec::new(), String::new());
        loop {
            let mut query = vec![("q", q), ("orderBy", "createdTime"), ("pageSize", "1000"), ("fields", fields)];
            if !page.is_empty() {
                query.push(("pageToken", &page));
            }
            let answer = self.get("files", &query)?;
            for file in answer["files"].as_array().ok_or_else(unusable)? {
                let properties = file["appProperties"].as_object().into_iter().flatten();
                found.push(PhoneFile {
                    id: text(&file["id"])?,
                    properties: properties.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect(),
                    created: file["createdTime"].as_str().unwrap_or_default().to_owned(),
                    size: number(&file["size"]).unwrap_or(0),
                    md5: file["md5Checksum"].as_str().unwrap_or_default().to_ascii_lowercase(),
                });
            }
            match answer["nextPageToken"].as_str() {
                Some(next) if !next.is_empty() && next != page => page = next.to_owned(),
                _ => return Ok(found),
            }
        }
    }

    fn read_small(&self, id: &str) -> Result<Vec<u8>, DriveError> {
        let path = format!("/drive/v3/files/{}?alt=media", percent_encode(id));
        Ok(self.call("GET", &path, &[], None)?.body)
    }

    fn download(&self, id: &str, path: &Path, on_progress: &mut dyn FnMut(u64) -> bool) -> Result<(), DriveError> {
        let unwritable = |e: std::io::Error| DriveError::Later(format!("A download can't be saved: {e}."));
        // Not `append`: Windows doesn't let such a file be emptied, for when the whole video comes again.
        let mut file = File::options().create(true).write(true).truncate(false).open(path).map_err(unwritable)?;
        let at = file.seek(SeekFrom::End(0)).map_err(unwritable)?;
        let url = self.google.api.with_path(format!("/drive/v3/files/{}?alt=media", percent_encode(id)));
        let mut part = Part { file, at, resuming: at > 0, on_progress, stopped: None };
        let mut get = |token: &str| {
            let mut headers = vec![("Authorization", format!("Bearer {token}"))];
            if at > 0 {
                headers.push(("Range", format!("bytes={at}-")));
            }
            let reply = http::receive(&url, &headers, &mut |status, piece| {
                part.save(status, piece).map_err(|e| {
                    part.stopped = Some(e);
                    SendError::Cancelled
                })
            });
            reply.map_err(|e| part.stopped.take().unwrap_or_else(|| lost(e)))
        };
        let token = self.access(None)?;
        let mut reply = get(&token)?;
        if reply.status == 401 {
            reply = get(&self.access(Some(&token))?)?;
        }
        match reply.status {
            // 416: there's nothing after what's there already.
            200..=299 | 416 => part.file.sync_all().map_err(unwritable),
            _ => Err(refusal(&reply)),
        }
    }

    fn claim(&self, id: &str) -> Result<(), DriveError> {
        let path = format!("/drive/v3/files/{}?fields=id", percent_encode(id));
        let headers = [("Content-Type", "application/json; charset=UTF-8".to_owned())];
        let change = json!({ "appProperties": { "by": "pc" } }).to_string();
        self.call("PATCH", &path, &headers, Some(change.as_bytes())).map(drop)
    }

    fn delete(&self, id: &str) -> Result<(), DriveError> {
        let path = format!("/drive/v3/files/{}?fields=id", percent_encode(id));
        match self.call("DELETE", &path, &[], None) {
            Ok(_) | Err(DriveError::Gone) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// A file's MD5 in lowercase hex, to compare with `RemoteFile::md5`. `None` if `keep_going` said
/// to stop.
pub fn md5_of(path: &Path, keep_going: &mut dyn FnMut() -> bool) -> std::io::Result<Option<String>> {
    struct Hash(BCRYPT_HASH_HANDLE);
    impl Drop for Hash {
        fn drop(&mut self) {
            let _ = unsafe { BCryptDestroyHash(self.0) };
        }
    }
    let mut file = File::open(path)?;
    let mut hash = Hash(BCRYPT_HASH_HANDLE::default());
    unsafe { BCryptCreateHash(BCRYPT_MD5_ALG_HANDLE, &mut hash.0, None, None, 0) }.ok()?;
    let mut chunk = vec![0; 256 * 1024];
    loop {
        if !keep_going() {
            return Ok(None);
        }
        let got = file.read(&mut chunk)?;
        if got == 0 {
            break;
        }
        unsafe { BCryptHashData(hash.0, &chunk[..got], 0) }.ok()?;
    }
    let mut md5 = [0; 16];
    unsafe { BCryptFinishHash(hash.0, &mut md5, 0) }.ok()?;
    Ok(Some(md5.iter().map(|b| format!("{b:02x}")).collect()))
}
