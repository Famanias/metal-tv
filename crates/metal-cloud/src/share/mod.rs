//! Uploads a finished export to the place the user set up, and returns a link to it.

pub mod sigv4;

pub use crate::{http, secrets};

use http::{Body, Reply, SendError, Url};
use metal_core::share::{S3Config, ShareConfig, ShareService};
use secrets::Secret;
use serde_json::{json, Value};
use sigv4::{percent_encode, Signer, UNSIGNED_PAYLOAD};
use std::path::Path;
use std::time::Duration;

/// Discord's limit for one file without Nitro or server boosts.
/// shortcut: boosted servers take more, add a setting if people ask for it.
const DISCORD_MAX_BYTES: u64 = 20 * 1024 * 1024;
/// The most S3 takes in a single PUT.
const S3_MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// The longest a signed link can last.
const SIGNED_LINK_SECS: u32 = 7 * 24 * 60 * 60;
/// Waits up to this long are sat out; anything longer is reported.
const MAX_WAIT_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Share of the file sent so far.
    Uploading(f32),
    /// The service asked us to slow down.
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    pub link: String,
    /// What the user should know about who can open the link, or for how long.
    pub note: &'static str,
}

pub fn service_name(service: ShareService) -> &'static str {
    match service {
        ShareService::Off => "Off",
        ShareService::Discord => "Discord",
        ShareService::S3 => "S3 storage",
        ShareService::Http => "your web server",
    }
}

/// Who can open the link, known before anything is uploaded.
pub fn link_note(share: &ShareConfig) -> &'static str {
    match share.service {
        ShareService::Off => "",
        ShareService::Discord => "The link works for members of that Discord server.",
        ShareService::S3 if share.s3.public_url.trim().is_empty() => {
            "The link stops working after 7 days."
        }
        ShareService::S3 | ShareService::Http => "Anyone with the link can watch.",
    }
}

/// `https://discord.com/api/webhooks/<id>/<token>`, optionally with an API version.
fn parse_webhook(secret: &Secret) -> Result<Url, String> {
    let wrong = "That isn't a Discord webhook URL. In Discord, open the channel's settings, then Integrations, Webhooks, Copy Webhook URL.";
    let url = Url::parse(&secret.0).map_err(|_| wrong)?;
    let host = url.host();
    let discord = ["discord.com", "discordapp.com"]
        .iter()
        .any(|d| host == *d || host.strip_suffix(d).is_some_and(|sub| sub.ends_with('.')));
    let parts: Vec<&str> = url.path.trim_matches('/').split('/').collect();
    let ok = match parts[..] {
        ["api", .., "webhooks", id, token] => is_discord_id(id) && !token.is_empty(),
        _ => false,
    };
    if ok && (discord || url.is_local()) {
        Ok(url)
    } else {
        Err(wrong.into())
    }
}

fn is_discord_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

fn parse_s3_endpoint(s3: &S3Config) -> Result<Url, String> {
    let url = Url::parse(&s3.endpoint).map_err(|e| format!("Endpoint: {e}"))?;
    if !url.path.trim_matches('/').is_empty() {
        return Err("Endpoint: leave out the bucket, it has its own field".into());
    }
    Ok(url)
}

/// What's still missing or wrong, checked without contacting anyone.
pub fn check_setup(share: &ShareConfig, secret: &Secret) -> Result<(), String> {
    if share.service == ShareService::Off {
        return Err("Sharing isn't set up".into());
    }
    if share.service == ShareService::Discord {
        return if secret.0.is_empty() {
            Err("Add the webhook URL first".into())
        } else {
            parse_webhook(secret).map(drop)
        };
    }
    if share.service == ShareService::Http {
        Url::parse(&share.http_url)?;
    } else {
        let s3 = &share.s3;
        parse_s3_endpoint(s3)?;
        let bucket = s3.bucket.trim();
        if bucket.is_empty() || percent_encode(bucket, false) != bucket {
            return Err("Bucket: enter the bucket's name".into());
        }
        for (name, value) in [("Region", &s3.region), ("Access key ID", &s3.access_key_id)] {
            let value = value.trim();
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic() && b != b'/') {
                return Err(format!("{name}: enter it as your provider shows it"));
            }
        }
        if !s3.public_url.trim().is_empty() {
            Url::parse(&s3.public_url).map_err(|e| format!("Public address: {e}"))?;
        }
    }
    if secret.0.is_empty() {
        return Err(match share.service {
            ShareService::S3 => "Add the secret access key first",
            _ => "Add the token first",
        }
        .into());
    }
    Ok(())
}

/// Uploads `file` and returns the link to share. `on_step` returns `false` to cancel. Errors are
/// our own words only: a server's reply could repeat the secret it was sent.
pub fn upload(
    share: &ShareConfig,
    secret: &Secret,
    file: &Path,
    title: &str,
    on_step: &mut dyn FnMut(Step) -> bool,
) -> Result<Shared, SendError> {
    check_setup(share, secret).map_err(SendError::Failed)?;
    let size = std::fs::metadata(file)
        .map_err(|e| SendError::Failed(format!("Couldn't read the exported file: {e}")))?
        .len();
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let link = match share.service {
        ShareService::Discord => to_discord(secret, file, size, &name, title, on_step)?,
        ShareService::S3 => to_s3(&share.s3, secret, file, size, &name, on_step)?,
        _ => to_http(&share.http_url, secret, file, &name, on_step)?,
    };
    Ok(Shared { link, note: link_note(share) })
}

fn fail<T>(message: impl Into<String>) -> Result<T, SendError> {
    Err(SendError::Failed(message.into()))
}

/// Sends a request, waiting and trying again when the service says it's getting too many.
fn send_politely(
    method: &str,
    url: &Url,
    headers: &[(&str, String)],
    body: Option<&Body>,
    on_step: &mut dyn FnMut(Step) -> bool,
) -> Result<Reply, SendError> {
    for attempt in 1.. {
        let mut all_sent = false;
        let reply = http::send(method, url, headers, body, &mut |sent| {
            all_sent = sent >= 1.0;
            on_step(Step::Uploading(sent))
        });
        let reply = reply.map_err(|e| match e {
            SendError::Failed(why) if all_sent => SendError::Unconfirmed(why),
            e => e,
        })?;
        if reply.status != 429 {
            return Ok(reply);
        }
        let wait = reply.retry_after_secs.unwrap_or(5).max(1);
        if attempt == 3 || wait > MAX_WAIT_SECS {
            return fail(format!(
                "{} is getting too many uploads. Try again in {wait} seconds.",
                url.host()
            ));
        }
        for _ in 0..wait * 10 {
            if !on_step(Step::Waiting) {
                return Err(SendError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    unreachable!()
}

/// Turns the replies every service has in common into words.
fn check_status(reply: &Reply, host: &str) -> Result<(), SendError> {
    match reply.status {
        200..=299 => Ok(()),
        300..=399 => fail(format!("{host} moved to another address. Check the one in Settings.")),
        413 => fail(format!("The file is too big for {host}. Export a smaller size.")),
        500..=599 => fail(format!("{host} has a problem (HTTP {}). Try again later.", reply.status)),
        status => fail(format!("{host} refused the upload (HTTP {status}).")),
    }
}

fn to_discord(
    secret: &Secret,
    file: &Path,
    size: u64,
    name: &str,
    title: &str,
    on_step: &mut dyn FnMut(Step) -> bool,
) -> Result<String, SendError> {
    let too_big = "Discord takes files up to 20 MB. Export a smaller size.";
    if size > DISCORD_MAX_BYTES {
        return fail(too_big);
    }
    let webhook = parse_webhook(secret).map_err(SendError::Failed)?;
    // Discord asks API clients to identify themselves like this.
    let agent = ("User-Agent", concat!("DiscordBot (MetalTV, ", env!("CARGO_PKG_VERSION"), ")").to_owned());
    let check = |reply: &Reply| match reply.status {
        401 | 403 | 404 => fail("Discord doesn't know this webhook any more. Create a new one and paste it in Settings."),
        413 => fail(too_big),
        _ => check_status(reply, "Discord"),
    };
    let id = |json: &Value, key: &str| -> Result<String, SendError> {
        match json[key].as_str().filter(|id| is_discord_id(id)) {
            Some(id) => Ok(id.to_owned()),
            None => fail("Discord's reply had no link in it."),
        }
    };

    // Says which server the channel is in, and finds a dead webhook before sending the file.
    let reply = send_politely("GET", &webhook, std::slice::from_ref(&agent), None, on_step)?;
    check(&reply)?;
    let info: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let guild = id(&info, "guild_id")?;

    let boundary = format!("metaltv-{}", uuid::Uuid::new_v4().simple());
    let message = json!({
        "content": title.chars().take(2000).collect::<String>(),
        // A title like "@everyone" must not notify anybody.
        "allowed_mentions": { "parse": [] },
    });
    let before = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{message}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"{name}\"\r\nContent-Type: video/mp4\r\n\r\n"
    );
    let after = format!("\r\n--{boundary}--\r\n");
    let body = Body { before: before.as_bytes(), file, after: after.as_bytes() };
    let headers = [agent, ("Content-Type", format!("multipart/form-data; boundary={boundary}"))];
    let url = webhook.with_path(format!("{}?wait=true", webhook.path.trim_end_matches('/')));
    let reply = send_politely("POST", &url, &headers, Some(&body), on_step)?;
    check(&reply)?;

    // Links to the file itself expire. A link to the message doesn't.
    let sent: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let (Ok(channel), Ok(message)) = (id(&sent, "channel_id"), id(&sent, "id")) else {
        return Err(SendError::Unconfirmed("Discord's reply had no link in it.".into()));
    };
    Ok(format!("https://discord.com/channels/{guild}/{channel}/{message}"))
}

fn to_s3(
    s3: &S3Config,
    secret: &Secret,
    file: &Path,
    size: u64,
    name: &str,
    on_step: &mut dyn FnMut(Step) -> bool,
) -> Result<String, SendError> {
    if size > S3_MAX_BYTES {
        return fail("S3 storage takes files up to 5 GB at a time. Export a smaller size.");
    }
    let endpoint = parse_s3_endpoint(s3).map_err(SendError::Failed)?;
    // The random part keeps one upload from replacing another, and links from being guessed.
    let random = uuid::Uuid::new_v4().simple().to_string();
    let key = format!("{}/{}-{name}", s3.prefix.trim().trim_matches('/'), &random[..12]);
    let key = percent_encode(key.trim_start_matches('/'), true);
    let path = format!("/{}/{key}", s3.bucket.trim());

    let signer = Signer {
        access_key_id: s3.access_key_id.trim(),
        secret_key: &secret.0,
        region: s3.region.trim(),
        at: chrono::Utc::now(),
    };
    let mut headers = vec![
        ("content-type", "video/mp4".to_owned()),
        ("host", endpoint.authority()),
        ("x-amz-content-sha256", UNSIGNED_PAYLOAD.to_owned()),
        ("x-amz-date", signer.timestamp()),
    ];
    let authorization = signer.authorization("PUT", &path, &headers, UNSIGNED_PAYLOAD);
    headers.push(("authorization", authorization));
    let url = endpoint.with_path(path.clone());
    let body = Body { before: &[], file, after: &[] };
    let reply = send_politely("PUT", &url, &headers, Some(&body), on_step)?;

    if !(200..300).contains(&reply.status) {
        let reason = String::from_utf8_lossy(&reply.body);
        for (code, message) in [
            ("NoSuchBucket", "There's no bucket with that name."),
            ("InvalidAccessKeyId", "The access key ID isn't right."),
            ("SignatureDoesNotMatch", "The secret access key isn't right."),
            ("AuthorizationHeaderMalformed", "The region isn't right."),
            ("PermanentRedirect", "The bucket is in another region. Check the endpoint and region."),
            ("RequestTimeTooSkewed", "This PC's clock is wrong, so the storage refused the upload."),
            ("EntityTooLarge", "The file is too big for the storage."),
            ("AccessDenied", "This key isn't allowed to upload to that bucket."),
        ] {
            if reason.contains(&format!("<Code>{code}</Code>")) {
                return fail(message);
            }
        }
    }
    check_status(&reply, endpoint.host())?;

    let public = s3.public_url.trim().trim_end_matches('/');
    if public.is_empty() {
        let query = signer.presigned_query(&endpoint.authority(), &path, SIGNED_LINK_SECS);
        Ok(format!("{}{path}?{query}", endpoint.origin()))
    } else {
        Ok(format!("{public}/{key}"))
    }
}

/// `POST <url>` with a bearer token and the raw file, answered by `201 {"url": "https://…"}`.
fn to_http(
    address: &str,
    secret: &Secret,
    file: &Path,
    name: &str,
    on_step: &mut dyn FnMut(Step) -> bool,
) -> Result<String, SendError> {
    let url = Url::parse(address).map_err(SendError::Failed)?;
    let headers = [
        ("Authorization", format!("Bearer {}", secret.0)),
        ("Content-Type", "video/mp4".to_owned()),
        ("X-Filename", percent_encode(name, false)),
    ];
    let body = Body { before: &[], file, after: &[] };
    let reply = send_politely("POST", &url, &headers, Some(&body), on_step)?;
    if matches!(reply.status, 401 | 403) {
        return fail(format!("{} didn't accept the token.", url.host()));
    }
    check_status(&reply, url.host())?;
    let json: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    match json["url"].as_str().filter(|link| is_safe_link(link)) {
        Some(link) => Ok(link.to_owned()),
        None => fail(format!("{} took the file but didn't send back a link.", url.host())),
    }
}

/// A server's link goes to the clipboard and may be opened, so it has to be a plain web address.
fn is_safe_link(link: &str) -> bool {
    let address = link.split(['?', '#']).next().unwrap_or_default();
    link.len() <= 2048 && link.bytes().all(|b| b.is_ascii_graphic()) && Url::parse(address).is_ok()
}
