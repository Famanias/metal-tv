use crate::config::Config;
use crate::pages;
use crate::store::{random_hex, Store, Upload};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Form, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use futures_util::StreamExt;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{sleep, timeout};
use tower_http::services::ServeFile;

const MAX_CONNECTIONS: usize = 512;
const MAX_UPLOADS: usize = 4;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const CLIPS_PER_PAGE: usize = 24;
/// Longest silence during an upload, and longest time for any other request to be answered.
const PATIENCE: Duration = Duration::from_secs(30);

struct App {
    config: Config,
    store: Arc<Store>,
    uploads: Semaphore,
    // Cookie values. New ones on every start, so a restart signs everyone out.
    owner_session: String,
    viewer_session: String,
}

#[derive(PartialEq, PartialOrd)]
enum Access {
    None,
    Viewer,
    Owner,
}

impl App {
    fn access(&self, headers: &HeaderMap) -> Access {
        if has_token(headers, &self.config.token) {
            return Access::Owner;
        }
        let cookies = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
        let session = cookies.flat_map(|v| v.split(';')).find_map(|c| c.trim().strip_prefix("gallery="));
        match session {
            Some(s) if same(s, &self.owner_session) => Access::Owner,
            Some(s) if same(s, &self.viewer_session) => Access::Viewer,
            _ => Access::None,
        }
    }
}

/// Compares secrets without leaking through timing how much of a guess was right.
fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

fn has_token(headers: &HeaderMap, token: &str) -> bool {
    let value = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    value.and_then(|v| v.strip_prefix("Bearer ")).is_some_and(|t| same(t, token))
}

pub fn app(config: Config, store: Arc<Store>) -> Router {
    let state = Arc::new(App {
        config,
        store,
        uploads: Semaphore::new(MAX_UPLOADS),
        owner_session: random_hex::<32>(),
        viewer_session: random_hex::<32>(),
    });
    Router::new()
        .route("/", get(index))
        .route("/login", post(login))
        .route("/upload", post(upload))
        .route("/c/{id}", get(clip).merge(delete(delete_clip)))
        .route("/c/{id}/delete", post(delete_clip))
        .route("/f/{file}", get(video))
        .route("/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], pages::STYLE) }))
        .fallback(|| async { not_found() })
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(protect))
        .with_state(state)
}

/// Accepts connections forever. HTTP/1 only: TLS and HTTP/2 belong to the reverse proxy.
pub async fn serve(listener: TcpListener, app: Router) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let slot = slots.clone().acquire_owned().await.expect("never closed");
        let Ok((stream, _)) = listener.accept().await else {
            // Usually out of file handles; give connections time to close.
            sleep(Duration::from_millis(100)).await;
            continue;
        };
        let service = TowerToHyperService::new(app.clone());
        tokio::spawn(async move {
            let _slot = slot;
            // Errors here are only clients that went away.
            let _ = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(PATIENCE)
                .max_buf_size(MAX_HEADER_BYTES)
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// Security headers for every reply, and a time limit for everything but uploads.
async fn protect(request: Request, next: Next) -> Response {
    let mut response = if request.uri().path() == "/upload" {
        next.run(request).await
    } else {
        // Covers producing the reply, not sending it: a paused video may stay open.
        timeout(PATIENCE, next.run(request))
            .await
            .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response())
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'self'; media-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::HeaderName::from_static("x-robots-tag"), "noindex"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    response
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Html(pages::not_found())).into_response()
}

#[derive(Deserialize)]
struct PageQuery {
    page: Option<usize>,
}

async fn index(State(app): State<Arc<App>>, headers: HeaderMap, Query(query): Query<PageQuery>) -> Response {
    if !app.config.public_index && app.access(&headers) == Access::None {
        return (StatusCode::UNAUTHORIZED, Html(pages::login(false))).into_response();
    }
    let number = query.page.unwrap_or(1).max(1);
    let (clips, total) = app.store.page((number - 1).saturating_mul(CLIPS_PER_PAGE), CLIPS_PER_PAGE);
    Html(pages::index(&clips, total, number, total.div_ceil(CLIPS_PER_PAGE))).into_response()
}

#[derive(Deserialize)]
struct Login {
    password: String,
}

async fn login(State(app): State<Arc<App>>, Form(form): Form<Login>) -> Response {
    let viewer = app.config.view_password.as_deref();
    let session = if same(&form.password, &app.config.token) {
        &app.owner_session
    } else if viewer.is_some_and(|p| same(&form.password, p)) {
        &app.viewer_session
    } else {
        return (StatusCode::UNAUTHORIZED, Html(pages::login(true))).into_response();
    };
    // SameSite=Lax keeps other sites from posting the delete form with this cookie.
    let secure = if app.config.public_url.starts_with("https://") { "; Secure" } else { "" };
    let cookie = format!("gallery={session}; Path=/; HttpOnly; SameSite=Lax{secure}");
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}

/// Clip pages are open to anyone who has the link; that is what makes sharing work.
async fn clip(State(app): State<Arc<App>>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    match app.store.get(&id) {
        Some(clip) => {
            let owner = app.access(&headers) == Access::Owner;
            Html(pages::clip(&clip, &app.config.public_url, owner)).into_response()
        }
        None => not_found(),
    }
}

async fn video(State(app): State<Arc<App>>, Path(file): Path<String>, request: Request) -> Response {
    // The path is built from a known clip's id, never from the request.
    let Some(clip) = file.strip_suffix(".mp4").and_then(|id| app.store.get(id)) else {
        return not_found();
    };
    match ServeFile::new(app.store.video_path(&clip.id)).try_call(request).await {
        Ok(response) => {
            let mut response = response.map(Body::new);
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
            response
        }
        Err(e) => {
            eprintln!("could not read a clip: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn delete_clip(State(app): State<Arc<App>>, method: Method, Path(id): Path<String>, headers: HeaderMap) -> Response {
    if app.access(&headers) != Access::Owner {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match app.store.delete(&id) {
        Ok(true) if method == Method::DELETE => StatusCode::NO_CONTENT.into_response(),
        Ok(true) => Redirect::to("/").into_response(),
        Ok(false) => not_found(),
        Err(e) => {
            eprintln!("could not delete a clip: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "Could not delete the clip.\n").into_response()
        }
    }
}

type Refusal = (StatusCode, &'static str);

/// Everything that can be decided before reading the video itself.
fn admit<'a>(app: &'a App, headers: &HeaderMap) -> Result<(Upload, u64, SemaphorePermit<'a>), Refusal> {
    if !has_token(headers, &app.config.token) {
        return Err((StatusCode::UNAUTHORIZED, "The upload token is missing or wrong.\n"));
    }
    let content_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !content_type.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("video/mp4") {
        return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "Only video/mp4 is accepted.\n"));
    }
    let size = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
        .ok_or((StatusCode::BAD_REQUEST, "Content-Length is required.\n"))?;
    if size > app.config.max_file {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "The clip is larger than this gallery allows.\n"));
    }
    let slot = app
        .uploads
        .try_acquire()
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "Too many uploads at once. Try again soon.\n"))?;
    let upload = app.store.reserve(size).ok_or((StatusCode::INSUFFICIENT_STORAGE, "The gallery is full.\n"))?;
    Ok((upload, size, slot))
}

async fn upload(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let (upload, size, _slot) = match admit(&app, &headers) {
        Ok(admitted) => admitted,
        Err(refusal) => {
            // A client that is already sending would see a dropped connection instead of the reason,
            // so keep reading for a moment. With `Expect` it is still waiting for our answer.
            if !headers.contains_key(header::EXPECT) {
                let mut rest = body.into_data_stream();
                tokio::spawn(timeout(PATIENCE, async move { while let Some(Ok(_)) = rest.next().await {} }));
            }
            return refusal.into_response();
        }
    };
    match receive(upload, size, clip_name(&headers), body).await {
        Ok(id) => {
            println!("stored a clip ({})", pages::size(size));
            let url = format!("{}/c/{id}", app.config.public_url);
            let json = serde_json::json!({ "url": url }).to_string();
            (StatusCode::CREATED, [(header::CONTENT_TYPE, "application/json")], json).into_response()
        }
        Err(e) => match e.kind() {
            ErrorKind::InvalidData | ErrorKind::UnexpectedEof => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, "This is not a complete MP4 video.\n").into_response()
            }
            ErrorKind::ConnectionAborted => (StatusCode::BAD_REQUEST, "The upload was cut off.\n").into_response(),
            ErrorKind::StorageFull => (StatusCode::INSUFFICIENT_STORAGE, "The gallery is full.\n").into_response(),
            _ => {
                eprintln!("could not store a clip: {e}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Could not store the clip.\n").into_response()
            }
        },
    }
}

async fn receive(upload: Upload, size: u64, name: String, body: Body) -> io::Result<String> {
    let mut file = tokio::fs::File::create_new(upload.part_path()).await?;
    let mut stream = body.into_data_stream();
    let mut received = 0;
    while received < size {
        let Ok(Some(Ok(chunk))) = timeout(PATIENCE, stream.next()).await else {
            return Err(ErrorKind::ConnectionAborted.into());
        };
        received += chunk.len() as u64;
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);
    tokio::task::spawn_blocking(move || upload.finish(name)).await.map_err(io::Error::other)?
}

/// A title from the client's file name. It is only ever shown, never used as a path.
fn clip_name(headers: &HeaderMap) -> String {
    let raw = headers.get("x-filename").map_or(&b""[..], |v| v.as_bytes());
    let raw = String::from_utf8_lossy(raw);
    let decoded = percent_decode_str(&raw).decode_utf8_lossy();
    let last = decoded.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).collect();
    let stem = match clean.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("mp4") => stem,
        _ => &clean,
    };
    let name: String = stem.trim().chars().take(120).collect();
    if name.is_empty() { "Clip".into() } else { name }
}
