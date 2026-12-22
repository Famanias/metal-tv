//! Server-rendered pages. Every value that isn't a number or an id goes through `escape`.

use crate::store::{unix_time, Clip};
use std::time::SystemTime;

pub const STYLE: &str = include_str!("style.css");

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page(title: &str, head: &str, body: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="theme-color" content="#F59E0B">
<title>{}</title>
<link rel="stylesheet" href="/style.css">
{head}</head>
<body>
<header><a href="/">Metal TV clips</a></header>
<main>
{body}</main>
</body>
</html>
"##,
        escape(title)
    )
}

pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb < 1.0 {
        format!("{} KB", bytes.div_ceil(1024))
    } else if mb < 1024.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1024.0)
    }
}

fn age(created: u64) -> String {
    let secs = unix_time(SystemTime::now()).saturating_sub(created);
    let (n, unit) = match secs {
        0..60 => return "just now".into(),
        60..3600 => (secs / 60, "minute"),
        3600..86400 => (secs / 3600, "hour"),
        _ => (secs / 86400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

pub fn index(clips: &[Clip], total: usize, number: usize, last: usize) -> String {
    let mut body = format!("<h1>Clips <small>{total}</small></h1>\n");
    if total == 0 {
        body += "<p class=\"note\">No clips yet. Share one from Metal TV and it shows up here.</p>\n";
    }
    body += "<ul class=\"grid\">\n";
    for c in clips {
        // The browser shows the first frame itself, so the server needs no thumbnails.
        body += &format!(
            "<li><a href=\"/c/{id}\"><video src=\"/f/{id}.mp4#t=0.1\" preload=\"metadata\" muted playsinline tabindex=\"-1\" aria-hidden=\"true\"></video>\
             <strong>{}</strong><span>{} · {}</span></a></li>\n",
            escape(&c.name),
            age(c.created),
            size(c.size),
            id = c.id,
        );
    }
    body += "</ul>\n";
    if last > 1 {
        body += "<nav aria-label=\"Pages\">";
        if number > 1 {
            body += &format!("<a class=\"button\" href=\"/?page={}\">Newer</a>", number - 1);
        }
        body += &format!("<span>Page {number} of {last}</span>");
        if number < last {
            body += &format!("<a class=\"button\" href=\"/?page={}\">Older</a>", number + 1);
        }
        body += "</nav>\n";
    }
    page("Clips", "", &body)
}

pub fn clip(c: &Clip, base: &str, owner: bool) -> String {
    let (name, base, id) = (escape(&c.name), escape(base), &c.id);
    let (w, h) = if c.width > 0 { (c.width, c.height) } else { (1280, 720) };
    let mut head = format!(
        r#"<meta property="og:site_name" content="Metal TV">
<meta property="og:type" content="video.other">
<meta property="og:title" content="{name}">
<meta property="og:url" content="{base}/c/{id}">
<meta property="og:video" content="{base}/f/{id}.mp4">
<meta property="og:video:type" content="video/mp4">
<meta property="og:video:width" content="{w}">
<meta property="og:video:height" content="{h}">
"#
    );
    if base.starts_with("https://") {
        head += &format!("<meta property=\"og:video:secure_url\" content=\"{base}/f/{id}.mp4\">\n");
    }
    let mut body = format!(
        r#"<video class="player" src="/f/{id}.mp4" width="{w}" height="{h}" controls playsinline preload="metadata"></video>
<h1>{name}</h1>
<p class="note">{} · {}</p>
<div class="actions"><a class="button" href="/f/{id}.mp4" download="{name}.mp4">Download</a>
"#,
        age(c.created),
        size(c.size)
    );
    if owner {
        body += &format!(
            r#"<details><summary class="button">Delete</summary>
<form method="post" action="/c/{id}/delete"><p>This can't be undone.</p><button class="danger">Delete clip</button></form></details>
"#
        );
    }
    body += "</div>\n";
    page(&c.name, &head, &body)
}

pub fn login(wrong: bool) -> String {
    let error = if wrong { "<p class=\"error\" role=\"alert\">That password isn't right.</p>\n" } else { "" };
    page(
        "Sign in",
        "",
        &format!(
            r#"<form class="card" method="post" action="/login">
<h1>Sign in</h1>
<p class="note">Use the viewer password, or the upload token to manage clips.</p>
{error}<label for="password">Password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required autofocus>
<button>Sign in</button>
</form>
"#
        ),
    )
}

pub fn not_found() -> String {
    page(
        "Not found",
        "",
        "<h1>Clip not found</h1>\n<p class=\"note\">It may have been deleted, or the link is incomplete.</p>\n",
    )
}
