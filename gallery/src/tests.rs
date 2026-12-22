//! End-to-end checks: a real server on a free port, spoken to over plain TCP.

use crate::{config::Config, mp4::tests::sample, server, store};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const TOKEN: &str = "test-token-0123456789";
const PASSWORD: &str = "friends-only";

struct Gallery {
    addr: std::net::SocketAddr,
    dir: PathBuf,
}

impl Drop for Gallery {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Gallery {
    async fn start() -> Self {
        let dir = std::env::temp_dir().join(format!("metal-gallery-{}", store::random_hex::<8>()));
        let mut config = Config::load(|name| match name {
            "TOKEN" => Some(TOKEN.into()),
            "VIEW_PASSWORD" => Some(PASSWORD.into()),
            "PUBLIC_URL" => Some("https://clips.example.com".into()),
            _ => None,
        })
        .unwrap();
        config.max_file = 2000;
        config.max_total = 3000;
        let store = store::Store::open(&dir, config.max_total).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(server::serve(listener, server::app(config, store)));
        Self { addr, dir }
    }

    /// Sends one request and returns the whole reply. `head` is the request line and extra headers.
    async fn send(&self, head: &str, body: &[u8]) -> String {
        let mut stream = TcpStream::connect(self.addr).await.unwrap();
        let head = format!("{head}\r\nHost: x\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(body).await.unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).await.unwrap();
        String::from_utf8_lossy(&reply).into_owned()
    }

    async fn upload(&self, name: &str, body: &[u8]) -> String {
        let head = format!(
            "POST /upload HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: video/mp4\r\nX-Filename: {name}"
        );
        self.send(&head, body).await
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.dir).unwrap().count()
    }
}

fn status(reply: &str) -> u16 {
    reply[9..12].parse().unwrap()
}

fn id(reply: &str) -> String {
    assert_eq!(status(reply), 201, "{reply}");
    let (_, id) = reply.split_once("{\"url\":\"https://clips.example.com/c/").unwrap();
    id.strip_suffix("\"}").unwrap().to_string()
}

#[tokio::test]
async fn upload_watch_list_and_delete() {
    let g = Gallery::start().await;
    let video = sample(1280, 720, 100);
    let id = id(&g.upload("..%2F..%5C%3Cscript%3Ealert(1)%3C%2Fscript%3E%22.mp4", &video).await);

    let page = g.send(&format!("GET /c/{id} HTTP/1.1"), b"").await;
    assert_eq!(status(&page), 200);
    assert!(page.contains(&format!("og:video\" content=\"https://clips.example.com/f/{id}.mp4\"")));
    assert!(page.contains("og:video:width\" content=\"1280\""));
    // The name's last path part is "script>\"": shown escaped, and never as a tag.
    assert!(page.contains("<h1>script&gt;&quot;</h1>") && !page.contains("<script"));
    assert!(page.contains("content-security-policy: default-src 'none'") && page.contains("nosniff"));
    assert!(!page.contains("/delete\""), "visitors get no delete button");
    assert_eq!(g.files(), 2, "one video and its details, nothing outside the folder");

    let part = g.send(&format!("GET /f/{id}.mp4 HTTP/1.1\r\nRange: bytes=4-7"), b"").await;
    assert!(status(&part) == 206 && part.ends_with("\r\n\r\nftyp"), "{part}");
    assert!(part.contains(&format!("content-range: bytes 4-7/{}", video.len())));
    assert!(part.contains("content-type: video/mp4"));
    let past = g.send(&format!("GET /f/{id}.mp4 HTTP/1.1\r\nRange: bytes=9999-"), b"").await;
    assert_eq!(status(&past), 416);
    for path in [format!("/f/{id}.json"), "/f/..%2F..%2FCargo.toml".into(), "/f/".into(), "/c/x".into()] {
        assert_eq!(status(&g.send(&format!("GET {path} HTTP/1.1"), b"").await), 404, "{path}");
    }

    // The list is private; the viewer password opens it but can't delete.
    let list = g.send("GET / HTTP/1.1", b"").await;
    assert!(status(&list) == 401 && !list.contains(&id));
    let form = "POST /login HTTP/1.1\r\nContent-Type: application/x-www-form-urlencoded";
    assert_eq!(status(&g.send(form, b"password=wrong").await), 401);
    let cookie = |reply: &str| {
        let (_, rest) = reply.split_once("set-cookie: ").unwrap();
        assert!(rest.contains("; HttpOnly; SameSite=Lax; Secure"));
        rest.split(';').next().unwrap().to_string()
    };
    let viewer = cookie(&g.send(form, format!("password={PASSWORD}").as_bytes()).await);
    let list = g.send(&format!("GET / HTTP/1.1\r\nCookie: a=b; {viewer}"), b"").await;
    assert!(status(&list) == 200 && list.contains(&id));
    let remove = format!("POST /c/{id}/delete HTTP/1.1\r\nCookie: ");
    assert_eq!(status(&g.send(&format!("{remove}{viewer}"), b"").await), 401);
    assert_eq!(status(&g.send(&format!("DELETE /c/{id} HTTP/1.1"), b"").await), 401);

    let owner = cookie(&g.send(form, format!("password={TOKEN}").as_bytes()).await);
    assert_eq!(status(&g.send(&format!("{remove}{owner}"), b"").await), 303);
    assert_eq!(status(&g.send(&format!("GET /f/{id}.mp4 HTTP/1.1"), b"").await), 404);
    assert_eq!(g.files(), 0);
}

#[tokio::test]
async fn refused_uploads_leave_nothing_behind() {
    let g = Gallery::start().await;
    let video = sample(640, 360, 1500);
    let mp4 = "Content-Type: video/mp4";
    let post = "POST /upload HTTP/1.1";
    assert_eq!(status(&g.send(&format!("{post}\r\n{mp4}"), &video).await), 401);
    let bad = format!("{post}\r\n{mp4}\r\nAuthorization: Bearer {}", TOKEN.replace('9', "8"));
    assert_eq!(status(&g.send(&bad, &video).await), 401);
    let html = format!("{post}\r\nContent-Type: text/html\r\nAuthorization: Bearer {TOKEN}");
    assert_eq!(status(&g.send(&html, &video).await), 415);
    assert_eq!(status(&g.upload("a.mp4", b"<html></html>").await), 415);
    assert_eq!(status(&g.upload("a.mp4", &sample(640, 360, 5000)).await), 413);
    assert_eq!(g.files(), 0);

    // A connection lost halfway: the partial file goes, and so does the space it had reserved.
    let mut stream = TcpStream::connect(g.addr).await.unwrap();
    let head = format!("{post}\r\nHost: x\r\n{mp4}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 2000\r\n\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(&video[..500]).await.unwrap();
    wait_for(&g, 1).await;
    drop(stream);
    wait_for(&g, 0).await;

    let first = id(&g.upload("a.mp4", &video).await);
    assert_eq!(status(&g.upload("b.mp4", &video).await), 507);
    let delete = format!("DELETE /c/{first} HTTP/1.1\r\nAuthorization: Bearer {TOKEN}");
    assert_eq!(status(&g.send(&delete, b"").await), 204);
    id(&g.upload("b.mp4", &video).await);
}

async fn wait_for(g: &Gallery, files: usize) {
    for _ in 0..200 {
        if g.files() == files {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("expected {files} files, found {}", g.files());
}

#[test]
fn reopening_keeps_clips_and_clears_leftovers() {
    let dir = std::env::temp_dir().join(format!("metal-gallery-{}", store::random_hex::<8>()));
    let open = || store::Store::open(&dir, 1 << 20).unwrap();
    let video = sample(640, 360, 10);
    let upload = open().reserve(video.len() as u64).unwrap();
    fs::write(upload.part_path(), &video).unwrap();
    let id = upload.finish("Ace".into()).unwrap();
    let leftover = dir.join(format!("{}.part", store::random_hex::<16>()));
    fs::write(&leftover, b"x").unwrap();

    let clip = open().get(&id).unwrap();
    assert_eq!((clip.name.as_str(), clip.width, clip.size), ("Ace", 640, video.len() as u64));
    assert!(!leftover.exists());
    fs::remove_file(dir.join(format!("{id}.json"))).unwrap();
    assert_eq!(open().get(&id).unwrap().name, "Clip");
    fs::remove_dir_all(&dir).unwrap();
}
