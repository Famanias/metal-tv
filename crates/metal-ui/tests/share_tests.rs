//! Uploads against fake servers on this PC. Nothing here contacts a real service.

use metal_core::share::{S3Config, ShareConfig, ShareService};
use metal_ui::share::http::{SendError, Url};
use metal_ui::share::secrets::{Secret, SecretStore};
use metal_ui::share::{check_setup, upload, Shared, Step};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;
use tempfile::{tempdir, TempDir};

const SECRET: &str = "sEcReT-tOkEn-12345";

struct Request {
    head: String,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> &str {
        let lines = self.head.lines().filter_map(|l| l.split_once(": "));
        lines.filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v).next().unwrap_or("")
    }
}

fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

/// Answers one connection per handler, in order, then stops listening.
type Handler = Box<dyn FnOnce(&mut TcpStream) -> Request + Send>;

fn serve(handlers: Vec<Handler>) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for handler in handlers {
            let (mut stream, _) = listener.accept().unwrap();
            let request = handler(&mut stream);
            let _ = tx.send(request);
        }
    });
    (address, rx)
}

/// Reads the whole request, then replies.
fn reply(status: &str, headers: &str, body: &str) -> Handler {
    let len = body.len();
    let text = format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {len}\r\nConnection: close\r\n\r\n{body}");
    Box::new(move |stream| {
        let head = read_head(stream);
        let mut request = Request { head, body: vec![] };
        let len: usize = request.header("Content-Length").parse().unwrap_or(0);
        request.body = vec![0; len];
        stream.read_exact(&mut request.body).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        request
    })
}

fn video(bytes: usize) -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let file = dir.path().join("Ace é (export).mp4");
    std::fs::write(&file, (0..bytes).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
    (dir, file)
}

fn http_config(url: String) -> ShareConfig {
    ShareConfig { service: ShareService::Http, http_url: url, ..Default::default() }
}

fn s3_config(endpoint: String) -> ShareConfig {
    let s3 = S3Config {
        endpoint,
        region: "auto".into(),
        bucket: "clips".into(),
        prefix: "/my games/".into(),
        access_key_id: "KEYID".into(),
        public_url: "https://clips.example/".into(),
    };
    ShareConfig { service: ShareService::S3, s3, ..Default::default() }
}

fn discord() -> ShareConfig {
    ShareConfig { service: ShareService::Discord, ..Default::default() }
}

fn webhook(address: &str) -> Secret {
    Secret(format!("{address}/api/webhooks/111/{SECRET}"))
}

/// Uploads, and checks that whatever goes wrong the secret isn't in the message.
fn send(share: &ShareConfig, secret: &Secret, file: &std::path::Path) -> Result<Shared, String> {
    upload(share, secret, file, "@everyone Ace", &mut |_| true).map_err(|e| {
        let text = format!("{e:?}");
        assert!(!text.contains(SECRET), "leaked: {text}");
        match e {
            SendError::Failed(message) | SendError::Unconfirmed(message) => message,
            SendError::Cancelled => "cancelled".into(),
        }
    })
}

#[test]
fn http_endpoint_gets_the_file_and_gives_back_a_link() {
    let (_dir, file) = video(300_000);
    let (address, seen) = serve(vec![reply("201 Created", "", r#"{"url":"https://clips.example/v/1"}"#)]);
    let share = http_config(format!("{address}/upload"));
    let mut progress = vec![];
    let shared = upload(&share, &Secret(SECRET.into()), &file, "Ace", &mut |step| {
        if let Step::Uploading(sent) = step {
            progress.push(sent);
        }
        true
    });
    assert_eq!(shared.unwrap().link, "https://clips.example/v/1");
    let request = seen.recv().unwrap();
    assert!(request.head.starts_with("POST /upload HTTP/1.1"));
    assert_eq!(request.header("Authorization"), format!("Bearer {SECRET}"));
    assert_eq!(request.header("Content-Type"), "video/mp4");
    assert_eq!(request.header("X-Filename"), "Ace%20%C3%A9%20%28export%29.mp4");
    assert_eq!(request.body, std::fs::read(&file).unwrap());
    assert!(progress.windows(2).all(|p| p[0] <= p[1]) && progress.last() == Some(&1.0));
}

#[test]
fn discord_gets_one_message_and_the_link_points_to_it() {
    let (_dir, file) = video(300_000);
    let (address, seen) = serve(vec![
        reply("200 OK", "", r#"{"guild_id":"222","channel_id":"333"}"#),
        reply("200 OK", "", r#"{"id":"444","channel_id":"333","attachments":[{"url":"https://cdn/x?ex=1"}]}"#),
    ]);
    let shared = send(&discord(), &webhook(&address), &file).unwrap();
    assert_eq!(shared.link, "https://discord.com/channels/222/333/444");
    assert!(shared.note.contains("members"));

    let info = seen.recv().unwrap();
    assert!(info.head.starts_with(&format!("GET /api/webhooks/111/{SECRET} ")));
    assert!(info.header("User-Agent").starts_with("DiscordBot ("));
    let post = seen.recv().unwrap();
    assert!(post.head.starts_with(&format!("POST /api/webhooks/111/{SECRET}?wait=true ")));
    let text = String::from_utf8_lossy(&post.body);
    assert!(text.contains(r#""allowed_mentions":{"parse":[]}"#));
    assert!(text.contains(r#""content":"@everyone Ace""#));
    assert!(text.contains("name=\"files[0]\"; filename=\"Ace é (export).mp4\""));
    let boundary = post.header("Content-Type").split_once("boundary=").unwrap().1;
    assert!(text.ends_with(&format!("\r\n--{boundary}--\r\n")));
    let video = std::fs::read(&file).unwrap();
    assert!(post.body.windows(video.len()).any(|w| w == video));
}

#[test]
fn discord_files_over_the_limit_are_never_sent() {
    let (_dir, file) = video(0);
    std::fs::File::options().write(true).open(&file).unwrap().set_len(20 * 1024 * 1024 + 1).unwrap();
    // Nothing listens here, so any request would give a connection error instead.
    let error = send(&discord(), &webhook("http://127.0.0.1:9"), &file).unwrap_err();
    assert!(error.contains("up to 20 MB"), "{error}");
}

#[test]
fn s3_upload_is_signed_and_links_to_the_public_address_or_expires() {
    let (_dir, file) = video(300_000);
    let (address, seen) = serve(vec![reply("200 OK", "", ""), reply("200 OK", "", "")]);
    let mut share = s3_config(address.clone());
    let link = send(&share, &Secret(SECRET.into()), &file).unwrap().link;
    let request = seen.recv().unwrap();
    let path = request.head.split(' ').nth(1).unwrap();
    assert!(request.head.starts_with("PUT /clips/my%20games/"));
    assert!(path.ends_with("-Ace%20%C3%A9%20%28export%29.mp4"));
    assert_eq!(link, path.replace("/clips/", "https://clips.example/"));
    assert_eq!(request.header("Host"), address.trim_start_matches("http://"));
    assert_eq!(request.header("x-amz-content-sha256"), "UNSIGNED-PAYLOAD");
    let auth = request.header("Authorization");
    assert!(auth.contains("Credential=KEYID/") && auth.contains("/auto/s3/aws4_request"));
    assert!(auth.contains("SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date,"));
    assert_eq!(request.body, std::fs::read(&file).unwrap());

    share.s3.public_url.clear();
    let shared = send(&share, &Secret(SECRET.into()), &file).unwrap();
    assert!(shared.link.starts_with(&format!("{address}/clips/my%20games/")));
    assert!(shared.link.contains("&X-Amz-Expires=604800&"));
    assert!(shared.note.contains("7 days"));
    assert!(!shared.link.contains(SECRET));
}

#[test]
fn refusals_are_explained_without_repeating_the_reply() {
    let (_dir, file) = video(300_000);
    let secret = Secret(SECRET.into());
    let hostile = format!("<Code>{SECRET}</Code>{SECRET}");
    for (status, body, expected) in [
        ("413 Payload Too Large", hostile.as_str(), "too big"),
        ("401 Unauthorized", &hostile, "didn't accept the token"),
        ("500 Oops", &hostile, "HTTP 500"),
        ("302 Found", "", "moved"),
        ("201 Created", &hostile, "didn't send back a link"),
        ("201 Created", r#"{"url":"javascript:alert(1)"}"#, "didn't send back a link"),
    ] {
        let headers = "Location: https://elsewhere.example/\r\n";
        let (address, _seen) = serve(vec![reply(status, headers, body)]);
        let error = send(&http_config(address), &secret, &file).unwrap_err();
        assert!(error.contains(expected), "{status}: {error}");
    }
    for (body, expected) in [
        ("<Error><Code>NoSuchBucket</Code></Error>", "no bucket"),
        ("<Error><Code>SignatureDoesNotMatch</Code></Error>", "secret access key"),
        (&hostile, "HTTP 403"),
    ] {
        let (address, _seen) = serve(vec![reply("403 Forbidden", "", body)]);
        let error = send(&s3_config(address), &secret, &file).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let (address, _seen) = serve(vec![reply("404 Not Found", "", &hostile)]);
    let error = send(&discord(), &webhook(&address), &file).unwrap_err();
    assert!(error.contains("doesn't know this webhook"), "{error}");
}

#[test]
fn a_413_sent_before_the_whole_file_arrived_is_still_understood() {
    let (_dir, file) = video(20_000_000);
    let early: Handler = Box::new(|stream| {
        let head = read_head(stream);
        let reply = "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(reply.as_bytes()).unwrap();
        // As real servers do: stop sending, and drain for a while instead of resetting.
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        std::io::copy(stream, &mut std::io::sink()).unwrap();
        Request { head, body: vec![] }
    });
    let (address, _seen) = serve(vec![early]);
    let error = send(&http_config(address), &Secret(SECRET.into()), &file).unwrap_err();
    assert!(error.contains("too big"), "{error}");
}

#[test]
fn a_429_is_waited_out_or_reported() {
    let (_dir, file) = video(1000);
    let secret = Secret(SECRET.into());
    let ok = || reply("201 Created", "", r#"{"url":"https://clips.example/1"}"#);
    let (address, seen) = serve(vec![reply("429 Slow Down", "Retry-After: 0.7\r\n", ""), ok()]);
    let started = Instant::now();
    assert!(send(&http_config(address), &secret, &file).is_ok());
    assert!((1000..4000).contains(&started.elapsed().as_millis()));
    assert_eq!(seen.iter().filter(|r| r.body.len() == 1000).count(), 2, "sent again in full");

    let (address, _seen) = serve(vec![reply("429 Slow Down", "Retry-After: 600\r\n", ""), ok()]);
    let error = send(&http_config(address), &secret, &file).unwrap_err();
    assert!(error.contains("600 seconds"), "{error}");

    let (address, seen) = serve(vec![reply("429 Slow Down", "Retry-After: 30\r\n", ""), ok()]);
    let started = Instant::now();
    let result = upload(&http_config(address), &secret, &file, "", &mut |step| step != Step::Waiting);
    assert_eq!(result, Err(SendError::Cancelled));
    assert!(started.elapsed().as_secs() < 10);
    assert_eq!(seen.try_iter().count(), 1);
}

#[test]
fn a_dropped_connection_fails_and_trying_again_works() {
    let (_dir, file) = video(20_000_000);
    let drop_midway: Handler = Box::new(|stream| {
        let head = read_head(stream);
        let mut some = vec![0; 100_000];
        stream.read_exact(&mut some).unwrap();
        Request { head, body: some }
    });
    let done = reply("201 Created", "", r#"{"url":"https://clips.example/1"}"#);
    let (address, seen) = serve(vec![drop_midway, done]);
    let share = http_config(address);
    let error = send(&share, &Secret(SECRET.into()), &file).unwrap_err();
    assert!(error.contains("was lost"), "{error}");
    assert!(send(&share, &Secret(SECRET.into()), &file).is_ok());
    seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap().body, std::fs::read(&file).unwrap());
}

#[test]
fn cancelling_midway_stops_sending() {
    let (_dir, file) = video(20_000_000);
    let count: Handler = Box::new(|stream| {
        let head = read_head(stream);
        let mut body = vec![];
        let _ = stream.read_to_end(&mut body);
        Request { head, body }
    });
    let (address, seen) = serve(vec![count]);
    let share = http_config(address);
    let result = upload(&share, &Secret(SECRET.into()), &file, "", &mut |step| {
        !matches!(step, Step::Uploading(sent) if sent > 0.3)
    });
    assert_eq!(result, Err(SendError::Cancelled));
    let got = seen.recv().unwrap().body.len();
    assert!(got > 0 && got < 10_000_000, "server got {got} bytes");
}

#[test]
fn addresses_must_be_https_unless_they_are_this_pc() {
    for good in ["https://a.example", "HTTPS://A.example:8443/x/y", "http://localhost:9000", "http://[::1]:80/", "http://127.0.0.1"] {
        assert!(Url::parse(good).is_ok(), "{good}");
    }
    for bad in [
        "", "a.example", "http://a.example", "http://localhost.a.example", "http://127.0.0.1.a.example",
        "ftp://a.example", "https://", "https:///x", "https://a b.example", "https://a.example:0",
        "https://a.example:99999", "https://user:pw@a.example", "http://localhost@a.example",
        "http://localhost\\@a.example", "https://a.example/?token=1", "https://a.example/#x", "https://ä.example",
    ] {
        assert!(Url::parse(bad).is_err(), "{bad}");
    }
    let webhook = |text: &str| check_setup(&discord(), &Secret(text.into()));
    assert!(webhook("https://discord.com/api/webhooks/1/abc").is_ok());
    assert!(webhook("https://canary.discord.com/api/v10/webhooks/1/abc").is_ok());
    for bad in [
        "https://discord.com.evil.example/api/webhooks/1/abc",
        "https://evildiscord.com/api/webhooks/1/abc",
        "http://discord.com/api/webhooks/1/abc",
        "https://discord.com/api/webhooks/1",
        "https://discord.com/channels/1/2",
    ] {
        assert!(webhook(bad).is_err(), "{bad}");
    }
}

#[test]
fn connection_problems_are_explained_and_nothing_goes_out_unencrypted() {
    let (_dir, file) = video(1000);
    let secret = Secret(SECRET.into());
    let error = send(&http_config("http://127.0.0.1:9".into()), &secret, &file).unwrap_err();
    assert!(error.contains("Couldn't connect"), "{error}");

    // `https` to a server that doesn't speak it. It keeps answering, because some versions of
    // Windows try again, and a closed door would be a different error.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, seen) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut first = [0; 512];
            let n = stream.read(&mut first).unwrap_or(0);
            let _ = tx.send(first[..n].to_vec());
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let error = send(&http_config(format!("https://127.0.0.1:{port}")), &secret, &file).unwrap_err();
    let tries: Vec<Vec<u8>> = seen.try_iter().collect();
    println!("{} tries: {error}", tries.len());
    assert!(error.contains("secure connection"), "{error} after {} tries", tries.len());
    assert!(tries.iter().any(|sent| !sent.is_empty()));
    for sent in tries.iter().filter(|sent| !sent.is_empty()) {
        assert_eq!(sent.first(), Some(&0x16), "a TLS hello, not a request");
        assert!(!String::from_utf8_lossy(sent).contains(SECRET));
    }

    let error = send(&http_config("http://127.0.0.1:9".into()), &Secret(format!("{SECRET}\r\nX: 1")), &file);
    assert!(error.unwrap_err().contains("character"));
}

/// A valid certificate nobody trusts. Run with `--ignored`; needs `openssl` on the PATH.
#[test]
#[ignore = "needs openssl"]
fn an_untrusted_certificate_is_refused() {
    let (dir, file) = video(1000);
    let run = |args: &[&str]| {
        let mut openssl = std::process::Command::new("openssl");
        openssl.args(args).current_dir(dir.path()).env("MSYS_NO_PATHCONV", "1");
        openssl.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap()
    };
    let make = ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=localhost",
        "-addext", "subjectAltName=DNS:localhost", "-keyout", "k.pem", "-out", "c.pem"];
    assert!(run(&make).wait().unwrap().success());
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    let mut server = run(&["s_server", "-accept", &port, "-cert", "c.pem", "-key", "k.pem", "-www"]);
    std::thread::sleep(std::time::Duration::from_millis(700));
    let result = send(&http_config(format!("https://localhost:{port}")), &Secret(SECRET.into()), &file);
    server.kill().unwrap();
    server.wait().unwrap();
    let error = result.unwrap_err();
    assert!(error.contains("secure connection"), "{error}");
}

#[test]
fn secrets_round_trip_through_credential_manager_and_stay_hidden() {
    struct Cleanup(SecretStore);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = self.0.delete(ShareService::S3);
        }
    }
    let store = Cleanup(SecretStore::named(&format!("MetalTV-test-{}", uuid::Uuid::new_v4())));
    assert_eq!(store.0.load(ShareService::S3), Ok(None));
    assert_eq!(store.0.delete(ShareService::S3), Ok(()), "nothing to remove is fine");
    let secret = Secret("ключ-🔑".into());
    store.0.save(ShareService::S3, &secret).unwrap();
    assert_eq!(store.0.load(ShareService::S3), Ok(Some(secret.clone())));
    assert_eq!(store.0.load(ShareService::Http), Ok(None), "each service has its own");
    assert_eq!(format!("{secret:?}"), "Secret(hidden)");
    store.0.delete(ShareService::S3).unwrap();
    assert_eq!(store.0.load(ShareService::S3), Ok(None));
}
