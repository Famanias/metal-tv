//! Update checks against a pretend GitHub on this machine. No real service is contacted.

use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::{CaptureState, CaptureStatus};
use metal_ui::updates::{install_blocker, stop_recorder, UpdateStatus, Updates};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use velopack::locator::VelopackLocatorConfig;
use velopack::sources::GithubSource;
use velopack::UpdateManager;

const PACKAGE: &[u8] = b"pretend update package";
const SHA1: &str = "b91f5e0eafddd4ce6d03357b8d7b47d0155193c2";

/// Serves `(version, is_prerelease)` releases. Returns the repository's address, and how many
/// requests came in.
fn fake_github(releases: &[(&str, bool)]) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let list: Vec<_> = releases
        .iter()
        .map(|(version, prerelease)| {
            serde_json::json!({
                "name": version, "prerelease": prerelease, "published_at": "2026-01-01T00:00:00Z",
                "assets": [
                    { "name": "releases.win.json", "browser_download_url": format!("{base}/feed/{version}") },
                    { "name": format!("app-{version}.nupkg"), "browser_download_url": format!("{base}/package") },
                ],
            })
        })
        .collect();
    let list = serde_json::to_vec(&list).unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counter.fetch_add(1, Ordering::SeqCst);
            let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request = lines.next().unwrap_or_default();
            lines.find(|line| line.is_empty());
            let path = request.split(' ').nth(1).unwrap_or_default();
            let body = if path.starts_with("/api/v3/repos/owner/repo/releases?") {
                list.clone()
            } else if let Some(version) = path.strip_prefix("/feed/") {
                serde_json::to_vec(&serde_json::json!({ "Assets": [{
                    "PackageId": "Test", "Version": version, "Type": "Full",
                    "FileName": format!("app-{version}.nupkg"), "Size": PACKAGE.len(),
                    "SHA1": SHA1, "SHA256": "",
                }]}))
                .unwrap()
            } else {
                PACKAGE.to_vec()
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&[head.as_bytes(), &body].concat());
        }
    });
    (format!("{base}/owner/repo"), requests)
}

/// An installed copy of the app, as far as Velopack can tell.
fn installed(root: &Path, version: &str, repo: &str) -> Updates {
    let current = root.join("current");
    std::fs::create_dir_all(&current).unwrap();
    std::fs::write(root.join("Update.exe"), b"").unwrap();
    let manifest = current.join("sq.version");
    std::fs::write(
        &manifest,
        format!(
            "<package><metadata><id>Test</id><version>{version}</version>\
             <mainExe>metal-ui.exe</mainExe><channel>win</channel></metadata></package>"
        ),
    )
    .unwrap();
    let locator = VelopackLocatorConfig {
        RootAppDir: root.to_path_buf(),
        UpdateExePath: root.join("Update.exe"),
        PackagesDir: root.join("packages"),
        ManifestPath: manifest,
        CurrentBinaryDir: current,
        IsPortable: false,
    };
    let source = GithubSource::new(repo, None, false);
    Updates::new(Some(UpdateManager::new(source, None, Some(locator)).unwrap()))
}

fn settle(updates: &mut Updates) -> UpdateStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        updates.poll(true);
        match &updates.status {
            UpdateStatus::Checking | UpdateStatus::Downloading(_) => {
                assert!(Instant::now() < deadline, "stuck at {:?}", updates.status);
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return done.clone(),
        }
    }
}

#[test]
fn only_a_newer_full_release_is_downloaded_and_offered() {
    let cases = [
        ("0.9.0", vec![("0.10.0", false), ("0.9.1", false)], Some("0.10.0")),
        ("0.10.0", vec![("0.9.0", false)], None),
        ("1.0.0", vec![("1.0.0", false)], None),
        ("1.0.0", vec![("1.1.0", true)], None),
        ("1.0.0", vec![], None),
    ];
    for (current, releases, expected) in cases {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = fake_github(&releases);
        let status = settle(&mut installed(dir.path(), current, &repo));
        match (expected, status) {
            (Some(version), UpdateStatus::Ready(asset)) => {
                assert_eq!(asset.Version, version);
                let file = dir.path().join("packages").join(&asset.FileName);
                assert_eq!(std::fs::read(file).unwrap(), PACKAGE);
            }
            (None, UpdateStatus::UpToDate) => {}
            (_, other) => panic!("{current} with {releases:?}: {other:?}"),
        }
    }
}

#[test]
fn turned_off_or_not_set_up_makes_no_requests() {
    let dir = tempfile::tempdir().unwrap();
    let (repo, requests) = fake_github(&[("9.0.0", false)]);
    let mut updates = installed(dir.path(), "1.0.0", &repo);
    for _ in 0..20 {
        updates.poll(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(updates.status, UpdateStatus::TurnedOff));
    assert_eq!(requests.load(Ordering::SeqCst), 0);

    // Neither a build without a release feed nor a copy that wasn't installed can update.
    let mut updates = Updates::from_release_feed();
    updates.poll(true);
    assert!(matches!(updates.status, UpdateStatus::Unavailable));

    // One check a day, not one a frame.
    let mut updates = installed(dir.path(), "9.0.0", &repo);
    settle(&mut updates);
    let after_check = requests.load(Ordering::SeqCst);
    assert!(after_check > 0);
    for _ in 0..20 {
        updates.poll(true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(requests.load(Ordering::SeqCst), after_check);
}

#[test]
fn never_installs_while_recording_or_exporting() {
    assert!(install_blocker(CaptureState::Recording, false).is_some());
    assert!(install_blocker(CaptureState::Buffering, true).is_some());
    assert!(install_blocker(CaptureState::Buffering, false).is_none());

    // The recorder has the last word, even if the window hadn't noticed the recording yet.
    let asked = RefCell::new(Vec::new());
    let recorder = |state| {
        let asked = &asked;
        move |req: &IpcRequest| {
            asked.borrow_mut().push(req.clone());
            Ok(match req {
                IpcRequest::GetStatus => IpcResponse::Status {
                    status: Box::new(CaptureStatus { state, ..CaptureStatus::default() }),
                },
                _ => IpcResponse::Ok,
            })
        }
    };
    let soon = Duration::from_millis(120);
    assert!(stop_recorder(recorder(CaptureState::Recording), || true, soon).is_err());
    assert_eq!(asked.take(), [IpcRequest::GetStatus], "not told to stop");

    // Busy saving: told to stop, but the update waits until it really has.
    assert!(stop_recorder(recorder(CaptureState::Buffering), || true, soon).is_err());
    assert_eq!(asked.take(), [IpcRequest::GetStatus, IpcRequest::Shutdown]);
    let polls = RefCell::new(0);
    let running = || {
        *polls.borrow_mut() += 1;
        *polls.borrow() < 4
    };
    assert_eq!(stop_recorder(recorder(CaptureState::Buffering), running, Duration::from_secs(5)), Ok(()));

    // Running but silent is not the same as stopped.
    assert!(stop_recorder(|_| Err("busy".into()), || true, soon).is_err());
    assert_eq!(stop_recorder(|_| Err("offline".into()), || false, soon), Ok(()));
}
