//! Goes through the upload queue step by step with a pretend Drive. Nothing here uses the network.

use chrono::{Duration as Age, Utc};
use metal_cloud::drive::{About, Drive, DriveError, FileKind, NewFile, PhoneFile, RemoteFile};
use metal_cloud::state::{CloudClip, CloudState};
use metal_core::changes::{ClipEdit, DeleteFrom, Part, PhoneBookmark, PhoneChange};
use metal_core::config::AppConfig;
use metal_core::edit::{BlurBox, BlurStyle, EditList};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, DriveActivity, DriveStatus};
use metal_core::traits::LibraryStore;
use metal_cloud::drive::md5_of;
use metal_daemon::uploader::{News, Queue, Setup, SharedDrive, Uploader, RESERVE};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PIECE: usize = 1000;

struct Stored {
    file: NewFile,
    contents: Vec<u8>,
    trashed: bool,
}

#[derive(Default)]
struct World {
    account: String,
    used: u64,
    limit: Option<u64>,
    made: u32,
    folder: Option<String>,
    files: BTreeMap<String, Stored>,
    /// What the phone made and the PC hasn't claimed.
    phone: BTreeMap<String, (PhoneFile, Vec<u8>)>,
    /// Deleted for good. Their IDs can't be used again.
    deleted: Vec<String>,
    /// Unfinished uploads by address.
    unfinished: BTreeMap<String, (NewFile, Vec<u8>)>,
    calls: Vec<String>,
    /// The next call with this name gives this error.
    fail: Vec<(&'static str, DriveError)>,
    /// The file arrives, but the reply is lost.
    lose_last_reply: bool,
    spoil: bool,
    busy: Option<String>,
}

/// Runs before each piece is sent, with the number of bytes Drive has.
type OnPiece = Box<dyn FnMut(&Mutex<World>, usize) + Send>;

#[derive(Default)]
struct Pretend {
    world: Mutex<World>,
    on_piece: Mutex<Option<OnPiece>>,
}

impl Pretend {
    fn call(&self, name: &'static str, what: &str) -> Result<std::sync::MutexGuard<'_, World>, DriveError> {
        let mut world = self.world.lock().unwrap();
        world.calls.push(format!("{name} {what}").trim_end().to_string());
        if let Some(i) = world.fail.iter().position(|(call, _)| *call == name) {
            return Err(world.fail.remove(i).1);
        }
        Ok(world)
    }
}

fn md5(contents: &[u8]) -> String {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), contents).unwrap();
    md5_of(file.path(), &mut || true).unwrap().unwrap()
}

impl Drive for Pretend {
    fn about(&self) -> Result<About, DriveError> {
        let world = self.call("about", "")?;
        let email = format!("{}@example.com", world.account);
        Ok(About { account: world.account.clone(), email, used: world.used, limit: world.limit })
    }

    fn folder(&self) -> Result<String, DriveError> {
        let mut world = self.call("folder", "")?;
        Ok(world.folder.get_or_insert("folder".into()).clone())
    }

    fn new_id(&self) -> Result<String, DriveError> {
        let mut world = self.call("new_id", "")?;
        world.made += 1;
        Ok(format!("id{}", world.made))
    }

    fn file(&self, id: &str) -> Result<RemoteFile, DriveError> {
        let world = self.call("file", id)?;
        let stored = world.files.get(id).ok_or(DriveError::Gone)?;
        Ok(RemoteFile {
            size: stored.contents.len() as u64,
            md5: md5(&stored.contents),
            trashed: stored.trashed,
        })
    }

    fn start_upload(&self, file: &NewFile, _: u64) -> Result<String, DriveError> {
        let mut world = self.call("start", &file.clip_id)?;
        if world.files.contains_key(&file.id) || world.deleted.contains(&file.id) {
            return Err(DriveError::Exists);
        }
        if world.folder.as_ref() != Some(&file.parent) {
            return Err(DriveError::Gone);
        }
        world.made += 1;
        let address = format!("secret-address-{}", world.made);
        world.unfinished.insert(address.clone(), (file.clone(), Vec::new()));
        Ok(address)
    }

    fn upload(&self, address: &str, path: &Path, on_progress: &mut dyn FnMut(u64) -> bool) -> Result<(), DriveError> {
        let clip = match self.world.lock().unwrap().unfinished.get(address) {
            Some((file, got)) => format!("{} from {}", file.clip_id, got.len()),
            None => String::new(),
        };
        drop(self.call("upload", &clip)?);
        let contents = std::fs::read(path).map_err(|e| DriveError::Failed(e.to_string()))?;
        loop {
            let mut world = self.world.lock().unwrap();
            let Some((file, got)) = world.unfinished.get_mut(address) else {
                return Err(DriveError::Gone);
            };
            if got.len() == contents.len() {
                let (file, mut contents) = (file.clone(), std::mem::take(got));
                if std::mem::take(&mut world.spoil) {
                    contents[0] ^= 1;
                }
                world.unfinished.remove(address);
                world.files.insert(file.id.clone(), Stored { file, contents, trashed: false });
                if std::mem::take(&mut world.lose_last_reply) {
                    return Err(DriveError::Later("The connection was lost.".into()));
                }
                return Ok(());
            }
            let at = got.len();
            drop(world);
            if let Some(on_piece) = &mut *self.on_piece.lock().unwrap() {
                on_piece(&self.world, at);
            }
            if !on_progress(at as u64) {
                return Err(DriveError::Cancelled);
            }
            let mut world = self.world.lock().unwrap();
            if let Some(i) = world.fail.iter().position(|(call, _)| *call == "piece") {
                return Err(world.fail.remove(i).1);
            }
            let (_, got) = world.unfinished.get_mut(address).unwrap();
            got.extend(&contents[at..contents.len().min(at + PIECE)]);
        }
    }

    fn put_small(&self, file: &NewFile, contents: &[u8]) -> Result<(), DriveError> {
        let kind = if file.kind == FileKind::Details { "details" } else { "picture" };
        let mut world = self.call(kind, &file.clip_id)?;
        if world.folder.as_ref() != Some(&file.parent) || world.deleted.contains(&file.id) {
            return Err(DriveError::Gone);
        }
        let trashed = world.files.get(&file.id).is_some_and(|f| f.trashed);
        let stored = Stored { file: file.clone(), contents: contents.to_vec(), trashed };
        world.files.insert(file.id.clone(), stored);
        Ok(())
    }

    fn phone_files(&self) -> Result<Vec<PhoneFile>, DriveError> {
        Ok(self.call("phone_files", "")?.phone.values().map(|(file, _)| file.clone()).collect())
    }

    fn read_small(&self, id: &str) -> Result<Vec<u8>, DriveError> {
        let world = self.call("read", id)?;
        let ours = world.files.get(id).filter(|f| !f.trashed).map(|f| f.contents.clone());
        world.phone.get(id).map(|(_, contents)| contents.clone()).or(ours).ok_or(DriveError::Gone)
    }

    fn download(&self, id: &str, path: &Path, on_progress: &mut dyn FnMut(u64) -> bool) -> Result<(), DriveError> {
        let mut there = std::fs::read(path).unwrap_or_default();
        let contents = {
            let world = self.call("download", &format!("{id} from {}", there.len()))?;
            world.phone.get(id).map(|(_, contents)| contents.clone()).ok_or(DriveError::Gone)?
        };
        while there.len() < contents.len() {
            let at = there.len();
            if let Some(on_piece) = &mut *self.on_piece.lock().unwrap() {
                on_piece(&self.world, at);
            }
            there.extend(&contents[at..contents.len().min(at + PIECE)]);
            std::fs::write(path, &there).unwrap();
            if !on_progress(there.len() as u64) {
                return Err(DriveError::Cancelled);
            }
        }
        Ok(())
    }

    fn claim(&self, id: &str) -> Result<(), DriveError> {
        let mut world = self.call("claim", id)?;
        let (file, contents) = world.phone.remove(id).ok_or(DriveError::Gone)?;
        let kind = match file.property("metal") {
            "clip" => FileKind::Video,
            "details" => FileKind::Details,
            _ => FileKind::Picture,
        };
        let parent = world.folder.get_or_insert("folder".into()).clone();
        let file = NewFile { id: id.into(), name: String::new(), parent, clip_id: file.property("clip").into(), kind };
        world.files.insert(id.into(), Stored { file, contents, trashed: false });
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), DriveError> {
        self.call("delete", id)?.phone.remove(id);
        Ok(())
    }
}

struct Rig {
    dir: TempDir,
    drive: Arc<Pretend>,
    connected: Arc<Mutex<bool>>,
    queue: Queue,
    uploader: Uploader,
    now: Instant,
}

fn pretend_bin(file: &Path) -> std::io::Result<PathBuf> {
    if file.file_name().unwrap().to_string_lossy().starts_with("refused") {
        return Err(std::io::Error::other("Windows can't put it in the Recycle Bin"));
    }
    let bin = file.with_extension(format!("{}.binned", file.extension().unwrap().to_string_lossy()));
    std::fs::rename(file, &bin).map(|()| bin)
}

fn setup(dir: &Path, drive: &Arc<Pretend>, connected: &Arc<Mutex<bool>>) -> Setup {
    let (shared, connected, world) = (Arc::clone(drive), Arc::clone(connected), Arc::clone(drive));
    Setup {
        state_path: dir.join("cloud.json"),
        config: AppConfig { clips_dir: dir.join("clips"), ..AppConfig::default() },
        ffmpeg: metal_ffmpeg::discovery::discover_ffmpeg().ok(),
        connect: Box::new(move || Ok(connected.lock().unwrap().then(|| Arc::clone(&shared) as SharedDrive))),
        busy: Box::new(move |_| world.world.lock().unwrap().busy.clone()),
        check_every: Duration::ZERO,
        recycle: pretend_bin,
    }
}

impl Rig {
    /// Connected to the account "player", before any clip was made.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("clips")).unwrap();
        let drive = Arc::<Pretend>::default();
        drive.world.lock().unwrap().account = "player".into();
        let connected = Arc::new(Mutex::new(true));
        let (queue, uploader) = Queue::new(setup(dir.path(), &drive, &connected));
        let mut rig = Self { dir, drive, connected, queue, uploader, now: Instant::now() };
        rig.run();
        rig.world().calls.clear();
        rig
    }

    fn restart(&mut self) {
        (self.queue, self.uploader) = Queue::new(setup(self.dir.path(), &self.drive, &self.connected));
        self.world().calls.clear();
    }

    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.drive.world.lock().unwrap()
    }

    /// Goes on until there's nothing to do for a while.
    fn run(&mut self) -> Duration {
        for _ in 0..100 {
            let wait = self.queue.step(self.now);
            if !wait.is_zero() || matches!(self.status().activity, DriveActivity::Waiting { .. }) {
                return wait;
            }
        }
        panic!("it never rests: {:?}", self.world().calls);
    }

    fn after(&mut self, secs: u64) -> Duration {
        self.now += Duration::from_secs(secs);
        self.run()
    }

    fn status(&self) -> DriveStatus {
        self.uploader.status().unwrap()
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.world().calls)
    }

    /// The calls that send something.
    fn sent(&self) -> Vec<String> {
        let sends = ["start", "upload", "details", "picture"];
        self.calls().into_iter().filter(|c| sends.iter().any(|s| c.starts_with(s))).collect()
    }

    fn state(&self) -> CloudState {
        CloudState::load(&self.dir.path().join("cloud.json")).unwrap()
    }

    fn clip_state(&self, id: &str) -> CloudClip {
        self.state().account().unwrap().clips[id].clone()
    }

    fn store(&self) -> FsLibraryStore {
        FsLibraryStore::new(self.dir.path().join("clips"))
    }

    /// A new clip of ours of 3500 bytes, with a picture.
    fn add(&self, name: &str, change: impl FnOnce(&mut ClipMetadata)) -> PathBuf {
        let path = self.dir.path().join("clips").join(format!("{name}.mp4"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &name.repeat(4000).as_bytes()[..3500]).unwrap();
        std::fs::write(FsLibraryStore::thumbnail_path_for(&path), format!("picture of {name}")).unwrap();
        let mut clip = ClipMetadata {
            id: name.into(),
            title: name.into(),
            created_at: Utc::now(),
            file_path: path.clone(),
            made_by_us: true,
            ..ClipMetadata::default()
        };
        change(&mut clip);
        self.store().save_sidecar(&clip).unwrap();
        path
    }

    fn change(&self, path: &Path, change: impl FnOnce(&mut ClipMetadata)) {
        // File dates can be coarse, and nobody edits this fast.
        std::thread::sleep(Duration::from_millis(20));
        self.store().update_clip(path, change).unwrap();
    }

    fn videos(&self) -> Vec<(String, Vec<u8>)> {
        let world = self.world();
        let videos = world.files.values().filter(|f| f.file.kind == FileKind::Video);
        videos.map(|f| (f.file.clip_id.clone(), f.contents.clone())).collect()
    }

    fn details(&self, clip: &str) -> serde_json::Value {
        let world = self.world();
        let mut found = world.files.values().filter(|f| f.file.kind == FileKind::Details && f.file.clip_id == clip);
        serde_json::from_slice(&found.next().unwrap().contents).unwrap()
    }
}

impl Rig {
    /// The phone leaves a change on Drive.
    fn phone(&self, id: &str, change: &PhoneChange) {
        let contents = serde_json::to_vec(change).unwrap();
        let file = PhoneFile {
            id: id.into(),
            properties: [("metal", "change"), ("by", "phone")].map(|(k, v)| (k.into(), v.into())).into(),
            created: (Utc::now() + Age::minutes(1)).to_rfc3339(),
            size: contents.len() as u64,
            md5: md5(&contents),
        };
        self.world().phone.insert(id.into(), (file, contents));
    }

    fn has(&self, id: &str) -> bool {
        self.world().phone.contains_key(id)
    }

    fn trash(&self, clip: &str) {
        self.world().files.values_mut().filter(|f| f.file.clip_id == clip).for_each(|f| f.trashed = true);
    }
}

fn waiting(why: &str) -> DriveActivity {
    DriveActivity::Waiting { why: why.into() }
}

#[test]
fn only_new_clips_upload_by_themselves_and_only_once() {
    let mut rig = Rig::new();
    let new = rig.add("new", |_| {});
    rig.add("old", |c| c.created_at -= Age::hours(1));
    rig.add("recording", |c| c.is_full_recording = true);
    rig.add("someone-elses", |c| c.made_by_us = false);
    rig.add("exports/export", |c| c.id = "export".into());
    rig.after(30);

    let status = rig.status();
    assert_eq!(status.email.as_deref(), Some("player@example.com"));
    assert_eq!((status.activity, status.left), (DriveActivity::Idle, 0));
    assert_eq!(rig.sent(), ["picture new", "details new", "start new", "upload new from 0"]);
    assert_eq!(rig.videos(), [("new".to_string(), std::fs::read(&new).unwrap())]);
    let clip = rig.clip_state("new");
    assert!(clip.done && clip.upload_address.is_none());
    let details = rig.details("new");
    assert_eq!(details["video"].as_str(), clip.video_id.as_deref());
    assert_eq!(details["picture"].as_str(), clip.picture_id.as_deref());
    assert!(rig.state().has_video("new"));

    let version = rig.status().version;
    rig.restart();
    rig.run();
    assert_eq!(rig.sent(), [""; 0], "a restart sends nothing again");
    assert!(rig.status().version > version, "the app reads the state again");
}

#[test]
fn the_user_can_upload_any_clip() {
    let mut rig = Rig::new();
    let old = rig.add("old", |c| c.created_at -= Age::hours(1));
    let export = rig.add("exports/export", |c| c.id = "export".into());
    // Another program's video, without details.
    let foreign = rig.dir.path().join("clips/foreign.mp4");
    std::fs::write(&foreign, [7; 1500]).unwrap();
    for path in [old, export, foreign, "C:/not/there.mp4".into()] {
        rig.uploader.tell(News::Upload(path));
    }
    rig.run();
    assert_eq!(rig.videos().len(), 3);
    assert_eq!(rig.status().activity, DriveActivity::Idle);
}

#[test]
fn videos_wait_for_a_game_but_details_do_not() {
    let mut rig = Rig::new();
    let clip = rig.add("clip", |_| {});
    let game = "until Some Game closes";
    // The game opens when 2000 of the 3500 bytes are there.
    *rig.drive.on_piece.lock().unwrap() = Some(Box::new(move |world, at| {
        if at == 2000 {
            world.lock().unwrap().busy = Some(game.into());
        }
    }));
    rig.after(30);
    assert_eq!(rig.status().activity, waiting(game));
    assert_eq!(rig.status().left, 1);
    assert_eq!(rig.sent(), ["picture clip", "details clip", "start clip", "upload clip from 0"]);

    rig.change(&clip, |c| c.title = "Ace".into());
    rig.after(30);
    assert_eq!(rig.sent(), ["details clip"], "while the game is still open");
    assert_eq!(rig.details("clip")["title"], "Ace");

    *rig.drive.on_piece.lock().unwrap() = None;
    rig.restart();
    rig.world().busy = None;
    rig.run();
    assert_eq!(rig.sent(), ["upload clip from 2000"], "goes on where it stopped, also after a restart");
    assert_eq!(rig.videos(), [("clip".to_string(), std::fs::read(&clip).unwrap())]);
}

#[test]
fn a_change_goes_out_while_a_long_upload_is_running() {
    let mut rig = Rig::new();
    let clip = rig.add("clip", |_| {});
    let (store, path) = (rig.store(), clip);
    let mut changed = false;
    *rig.drive.on_piece.lock().unwrap() = Some(Box::new(move |_, at| {
        if at == 1000 && !std::mem::replace(&mut changed, true) {
            std::thread::sleep(Duration::from_millis(20));
            store.update_clip(&path, |c| c.favorite = true).unwrap();
        }
    }));
    rig.after(30);
    let sent = rig.sent();
    let sent: Vec<&str> = sent.iter().map(String::as_str).collect();
    assert_eq!(sent[3..], ["upload clip from 0", "details clip", "upload clip from 1000"]);
    assert_eq!(rig.details("clip")["favorite"], true);
}

#[test]
fn a_lost_connection_is_tried_again_later_or_when_the_user_does_something() {
    let mut rig = Rig::new();
    rig.add("clip", |_| {});
    let lost = || ("about", DriveError::Later("No connection.".into()));
    rig.world().fail = vec![lost(), lost(), lost(), lost()];
    rig.after(30);
    assert_eq!(rig.status().activity, waiting("to try again. No connection."));
    assert_eq!(rig.status().left, 1);
    let about = |rig: &Rig| rig.calls().iter().filter(|c| *c == "about").count();
    assert_eq!(about(&rig), 1);
    rig.after(29);
    assert_eq!(about(&rig), 0);
    rig.after(1);
    assert_eq!(about(&rig), 1);
    rig.after(59);
    assert_eq!(about(&rig), 0, "twice as long the second time");
    rig.after(1);
    assert_eq!(about(&rig), 1);
    rig.uploader.tell(News::SignIn);
    rig.run();
    assert_eq!(about(&rig), 1, "straight away");
    rig.uploader.tell(News::SignIn);
    rig.run();
    assert_eq!(rig.videos().len(), 1);
}

#[test]
fn a_lost_reply_never_makes_a_second_copy() {
    let mut rig = Rig::new();
    rig.add("clip", |_| {});
    rig.world().lose_last_reply = true;
    rig.after(30);
    assert!(!rig.clip_state("clip").done);
    rig.restart();
    rig.run();
    // The address is used up, so it starts again and finds the video there.
    rig.after(30);
    assert!(rig.clip_state("clip").done);
    assert_eq!(rig.videos().len(), 1);

    // Google forgets an unfinished upload after a week.
    rig.add("second", |_| {});
    rig.world().fail = vec![("piece", DriveError::Later("No connection.".into()))];
    rig.after(30);
    rig.world().unfinished.clear();
    for _ in 0..3 {
        rig.after(120);
    }
    assert!(rig.clip_state("second").done);
    assert_eq!(rig.videos().len(), 2);
}

#[test]
fn a_clip_deleted_on_drive_comes_back_only_when_asked() {
    let mut rig = Rig::new();
    let clip = rig.add("clip", |_| {});
    rig.after(30);
    for for_good in [false, true] {
        {
            let mut world = rig.world();
            if for_good {
                let ids: Vec<String> = world.files.keys().cloned().collect();
                world.files.clear();
                world.deleted = ids;
            } else {
                world.files.values_mut().for_each(|f| f.trashed = true);
            }
            world.calls.clear();
        }
        rig.restart();
        rig.run();
        assert!(!rig.state().has_video("clip"), "noticed after a restart");
        rig.change(&clip, |c| c.note += "more");
        rig.after(30);
        assert_eq!(rig.sent(), [""; 0]);
        assert_eq!(rig.status().left, 0);

        rig.uploader.tell(News::Upload(clip.clone()));
        rig.run();
        rig.after(60);
        assert!(rig.state().has_video("clip"));
        let world = rig.world();
        let there: Vec<FileKind> = world.files.values().filter(|f| !f.trashed).map(|f| f.file.kind).collect();
        assert_eq!(there.len(), 3, "video, details and picture");
    }
}

#[test]
fn asking_again_for_a_clip_that_is_there_sends_nothing() {
    let mut rig = Rig::new();
    let clip = rig.add("clip", |_| {});
    rig.after(30);
    rig.calls();
    rig.uploader.tell(News::Upload(clip));
    rig.run();
    assert_eq!(rig.sent(), ["start clip"], "which says it exists");
    assert!(rig.state().has_video("clip"));
    assert_eq!(rig.videos().len(), 1);
}

#[test]
fn every_account_has_its_own_list() {
    let mut rig = Rig::new();
    rig.add("first", |_| {});
    rig.after(30);
    rig.world().busy = Some("for a moment".into());
    rig.add("waiting", |_| {});
    rig.after(30);

    *rig.connected.lock().unwrap() = false;
    rig.uploader.tell(News::SignIn);
    rig.calls();
    rig.run();
    assert_eq!(rig.calls(), [""; 0], "not connected means no requests");
    let status = rig.status();
    assert_eq!((status.email, status.activity, status.left), (None, DriveActivity::Off, 0));
    assert_eq!(rig.state().current, None);

    rig.add("between", |_| {});
    *rig.connected.lock().unwrap() = true;
    rig.world().account = "other".into();
    rig.world().busy = None;
    rig.uploader.tell(News::SignIn);
    rig.run();
    assert_eq!(rig.sent(), [""; 0], "clips from before aren't for this account");
    rig.add("others", |_| {});
    rig.after(30);
    assert_eq!(rig.sent().len(), 4);

    // Straight from one account to another.
    rig.world().account = "player".into();
    rig.uploader.tell(News::SignIn);
    rig.run();
    let sent = rig.sent();
    assert!(sent.iter().all(|c| c.contains("waiting")) && !sent.is_empty(), "{sent:?}");
    assert!(rig.state().has_video("first") && rig.state().has_video("waiting"));
}

#[test]
fn it_stops_before_drive_is_full_and_when_the_sign_in_fails() {
    let mut rig = Rig::new();
    let big = rig.add("big", |_| {});
    std::fs::write(&big, vec![1; 9000]).unwrap();
    rig.add("small", |_| {});
    rig.world().limit = Some(RESERVE + 5000);
    rig.after(30);
    let videos = |rig: &Rig| rig.videos().into_iter().map(|v| v.0).collect::<Vec<_>>();
    assert_eq!(videos(&rig), ["small"], "the big one doesn't hold it up");
    assert!(matches!(rig.status().activity, DriveActivity::Stopped { .. }));
    let clip = FsLibraryStore::saved_details(&big).unwrap();
    assert!(!rig.state().keeps(&clip), "the storage limit may delete it now");

    rig.world().limit = None;
    rig.world().fail = vec![("start", DriveError::SignedOut)];
    rig.after(30 * 60);
    assert_eq!(rig.status().activity, DriveActivity::SignedOut);
    assert_eq!(rig.status().email.as_deref(), Some("player@example.com"));
    assert!(!rig.state().keeps(&clip));

    // Signing in again to the same account.
    rig.world().busy = Some("for a moment".into());
    rig.uploader.tell(News::SignIn);
    rig.run();
    assert!(rig.state().keeps(&clip));
    rig.world().busy = None;
    rig.after(5);
    assert_eq!(videos(&rig).len(), 2);
    assert!(!rig.state().keeps(&clip), "it's on Drive");
}

#[test]
fn a_clip_that_cannot_be_uploaded_does_not_block_the_others() {
    let mut rig = Rig::new();
    rig.add("a", |c| c.created_at -= Age::milliseconds(1));
    rig.add("b", |_| {});
    // Its copy comes out wrong, and once more with a new ID.
    *rig.drive.on_piece.lock().unwrap() = Some(Box::new(move |world, _| {
        let mut world = world.lock().unwrap();
        world.spoil = world.unfinished.values().any(|(f, _)| f.clip_id == "a");
    }));
    rig.after(30);
    assert!(rig.state().has_video("b"));
    let state = rig.clip_state("a");
    assert!(state.failed && !state.done);
    let DriveActivity::Stopped { why } = rig.status().activity else { panic!("{:?}", rig.status()) };
    assert_eq!(why, "“a” couldn't be uploaded. The copy on Google Drive came out different.");
    assert_eq!(rig.status().left, 0);

    *rig.drive.on_piece.lock().unwrap() = None;
    rig.restart();
    rig.run();
    assert!(rig.state().has_video("a"), "tried again after a restart");
    assert_eq!(rig.details("a")["video"].as_str(), rig.clip_state("a").video_id.as_deref());
}

#[test]
fn a_clip_renamed_moved_or_deleted_on_the_way_is_no_problem() {
    let mut rig = Rig::new();
    let clip = rig.add("clip", |_| {});
    let expected = std::fs::read(&clip).unwrap();
    let (store, dir) = (rig.store(), rig.dir.path().join("clips"));
    *rig.drive.on_piece.lock().unwrap() = Some(Box::new(move |_, at| {
        let listed = store.list_clips().unwrap();
        if at == 1000 && listed[0].title == "clip" {
            store.rename_clip(&listed[0], "Renamed").unwrap();
        } else if at == 2000 && !dir.join("Moved").exists() {
            std::fs::create_dir(dir.join("Moved")).unwrap();
            for suffix in ["", ".meta.json", ".thumb.jpg"] {
                let name = format!("Renamed.mp4{suffix}");
                std::fs::rename(dir.join(&name), dir.join("Moved").join(&name)).unwrap();
            }
        }
    }));
    for _ in 0..4 {
        rig.after(30);
    }
    assert_eq!(rig.videos(), [("clip".to_string(), expected)]);
    assert!(rig.state().has_video("clip"));
    assert_eq!(rig.details("clip")["title"], "Renamed");

    let gone = rig.add("gone", |_| {});
    *rig.drive.on_piece.lock().unwrap() = Some(Box::new(move |_, at| {
        if at == 1000 {
            for suffix in ["", ".meta.json", ".thumb.jpg"] {
                std::fs::remove_file(FsLibraryStore::companion_path(&gone, suffix)).unwrap();
            }
        }
    }));
    rig.after(30);
    rig.after(30);
    assert_eq!((rig.status().activity, rig.status().left), (DriveActivity::Idle, 0));
    assert_eq!(rig.videos().len(), 1);
}

#[test]
fn a_copy_made_in_explorer_is_skipped() {
    let mut rig = Rig::new();
    let clip = rig.add("b", |_| {});
    std::thread::sleep(Duration::from_millis(20));
    let copy = clip.with_file_name("a copy.mp4");
    std::fs::write(&copy, "another video").unwrap();
    std::fs::copy(FsLibraryStore::sidecar_path_for(&clip), FsLibraryStore::sidecar_path_for(&copy)).unwrap();
    rig.after(30);
    assert_eq!(rig.videos(), [("b".to_string(), std::fs::read(&clip).unwrap())]);
    assert_eq!(rig.status().left, 0);
}

#[test]
fn a_picture_that_may_show_something_hidden_is_not_sent() {
    let mut rig = Rig::new();
    let clip = rig.add("clip", |_| {});
    rig.after(30);
    rig.calls();
    let hide = BlurBox::new(0.1, 0.1, 0.2, 0.2, BlurStyle::Solid);
    std::thread::sleep(Duration::from_millis(20));
    EditList { blur: vec![hide], ..EditList::default() }.save(&clip).unwrap();
    rig.after(30);
    assert_eq!(rig.sent(), ["details clip"]);
    let details = rig.details("clip");
    assert!(details["picture"].is_null(), "the one on Drive must not be shown now");
    assert_eq!(details["edit"]["blur"][0]["style"], "solid");

    // The app makes a covered one, with the edit file's date.
    let jpg = FsLibraryStore::thumbnail_path_for(&clip);
    std::fs::write(&jpg, "covered").unwrap();
    let edited = std::fs::metadata(EditList::path_for(&clip)).unwrap().modified().unwrap();
    std::fs::File::options().write(true).open(&jpg).unwrap().set_modified(edited).unwrap();
    rig.after(30);
    assert_eq!(rig.sent(), ["picture clip", "details clip"]);
    assert!(rig.details("clip")["picture"].is_string());
}

#[test]
fn a_clip_made_of_pieces_is_sent_in_the_normal_layout() {
    let mut rig = Rig::new();
    let clip = rig.add("pieces", |_| {});
    let ffmpeg = metal_ffmpeg::discovery::discover_ffmpeg().expect("ffmpeg.exe required").ffmpeg;
    let made = std::process::Command::new(ffmpeg)
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x180:rate=30"])
        .args(["-pix_fmt", "yuv420p", "-g", "15", "-movflags", "frag_keyframe+empty_moov"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(made.success());
    let has = |bytes: &[u8], kind: &[u8]| bytes.windows(4).any(|w| w == kind);
    let before = std::fs::read(&clip).unwrap();
    assert!(has(&before, b"moof"));
    // Interrupted, so the copy has to last until the next try.
    rig.world().fail = vec![("piece", DriveError::Later("No connection.".into()))];
    rig.after(30);
    let copies = rig.dir.path().join("uploading");
    assert_eq!(std::fs::read_dir(&copies).unwrap().count(), 1);
    rig.after(30);
    let videos = rig.videos();
    assert_eq!(videos.len(), 1);
    assert!(has(&videos[0].1, b"moov") && !has(&videos[0].1, b"moof"));
    assert_eq!(std::fs::read(&clip).unwrap(), before, "the clip itself never changes");
    assert_eq!(std::fs::read_dir(&copies).unwrap().count(), 0, "cleaned up");
    assert!(rig.clip_state("pieces").done);
}

#[test]
fn nothing_is_sent_without_a_list_that_can_be_saved() {
    let mut rig = Rig::new();
    rig.add("clip", |_| {});
    let path = rig.dir.path().join("cloud.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    rig.after(30);
    assert_eq!(rig.sent(), [""; 0]);
    assert!(matches!(rig.status().activity, DriveActivity::Waiting { .. }));
    std::fs::remove_dir(&path).unwrap();
    rig.after(30);
    assert!(rig.state().has_video("clip"));
}

#[test]
fn a_damaged_list_is_kept_aside() {
    let mut rig = Rig::new();
    std::fs::write(rig.dir.path().join("cloud.json"), "{ half").unwrap();
    rig.restart();
    rig.run();
    assert!(rig.dir.path().join("cloud.json.broken").exists());
    assert_eq!(rig.state().current.as_deref(), Some("player"));
}

#[test]
fn stopping_does_not_wait_for_a_drive_that_hangs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("clips")).unwrap();
    let drive = Arc::<Pretend>::default();
    let uploader = Uploader::start(setup(dir.path(), &drive, &Arc::new(Mutex::new(true))));
    // Its thread now waits here, as it would for a reply that never comes.
    let hangs = drive.world.lock().unwrap();
    uploader.tell(News::SignIn);
    std::thread::sleep(Duration::from_millis(200));
    let asked = Instant::now();
    assert!(uploader.status().is_some(), "the recorder never waits for it");
    uploader.finish();
    assert!(asked.elapsed() < Duration::from_secs(3));
    drop(hangs);
}

#[test]
fn the_upload_address_stays_out_of_debug_output() {
    let clip = CloudClip { upload_address: Some("secret-address".into()), ..CloudClip::default() };
    assert!(!format!("{clip:?}").contains("secret"));
}

#[test]
fn details_and_pictures_can_be_left_out_and_follow_later() {
    let mut rig = Rig::new();
    let videos_only = |rig: &Rig, on| {
        let clips_dir = rig.dir.path().join("clips");
        let config = AppConfig { clips_dir, drive_videos_only: on, ..AppConfig::default() };
        rig.uploader.tell(News::Settings(Box::new(config)));
    };
    let before = rig.add("before", |_| {});
    rig.after(30);
    videos_only(&rig, true);
    rig.calls();

    let clip = rig.add("clip", |_| {});
    let old = rig.add("old", |c| c.created_at -= Age::hours(1));
    rig.uploader.tell(News::Upload(old));
    rig.run();
    for path in [&clip, &before] {
        rig.change(path, |c| c.note = "Good one".into());
    }
    rig.after(30);
    let calls = rig.calls();
    assert_eq!(calls.iter().filter(|c| *c == "new_id").count(), 2, "one for each video: {calls:?}");
    assert!(!calls.iter().any(|c| c.starts_with("details") || c.starts_with("picture")), "{calls:?}");
    assert_eq!(rig.videos().len(), 3);
    assert_eq!(rig.status().activity, DriveActivity::Idle);
    assert_eq!(rig.details("before")["note"], "", "what's there stays as it is");

    videos_only(&rig, false);
    rig.run();
    let mut sent = rig.sent();
    sent.sort();
    let all = ["details before", "details clip", "details old", "picture clip", "picture old"];
    assert_eq!(sent, all, "and no video again");
    assert_eq!(rig.details("clip")["note"], "Good one");
    assert_eq!(rig.details("clip")["video"].as_str(), rig.clip_state("clip").video_id.as_deref());
}

fn only_favorites(rig: &Rig, on: bool) {
    let clips_dir = rig.dir.path().join("clips");
    let config = AppConfig { clips_dir, drive_favorites_only: on, ..AppConfig::default() };
    rig.uploader.tell(News::Settings(Box::new(config)));
}

fn is_kept(rig: &Rig, path: &Path) -> bool {
    rig.state().keeps(&FsLibraryStore::saved_details(path).unwrap())
}

#[test]
fn only_favorites_upload_by_themselves_when_wanted() {
    let mut rig = Rig::new();
    only_favorites(&rig, true);
    let plain = rig.add("plain", |_| {});
    rig.add("star", |c| c.favorite = true);
    rig.add("old", |c| (c.favorite, c.created_at) = (true, c.created_at - Age::hours(1)));
    let asked = rig.add("asked", |_| {});
    rig.after(30);
    rig.uploader.tell(News::Upload(asked));
    rig.run();
    let there = |rig: &Rig| {
        let mut ids: Vec<String> = rig.videos().into_iter().map(|v| v.0).collect();
        ids.sort();
        ids
    };
    assert_eq!(there(&rig), ["asked", "star"]);
    assert_eq!((rig.status().activity, rig.status().left), (DriveActivity::Idle, 0));
    assert!(!rig.sent().iter().any(|c| c.contains("plain")), "no details either");
    assert!(!is_kept(&rig, &plain), "the storage limit may delete it");

    // The star comes, and goes once it's there.
    rig.change(&plain, |c| c.favorite = true);
    rig.after(30);
    assert_eq!(there(&rig), ["asked", "plain", "star"]);
    rig.calls();
    rig.change(&plain, |c| c.favorite = false);
    rig.after(30);
    assert_eq!(rig.sent(), ["details plain"]);
    assert!(rig.state().has_video("plain"));

    let skipped = rig.add("skipped", |_| {});
    rig.after(30);
    assert_eq!(rig.sent(), [""; 0]);
    only_favorites(&rig, false);
    rig.world().busy = Some("for a moment".into());
    rig.run();
    assert!(is_kept(&rig, &skipped));
    rig.world().busy = None;
    rig.after(5);
    assert_eq!(there(&rig), ["asked", "plain", "skipped", "star"], "but not the one from before connecting");
}

#[test]
fn a_waiting_clip_follows_the_switch_and_the_star() {
    let mut rig = Rig::new();
    rig.world().busy = Some("for a moment".into());
    let clip = rig.add("clip", |_| {});
    rig.after(30);
    assert!(rig.state().account().unwrap().clips.contains_key("clip"), "it has an entry already");
    let expect = |rig: &Rig, waits: bool, when: &str| {
        assert_eq!((rig.status().left, is_kept(rig, &clip)), (u32::from(waits), waits), "{when}");
    };
    expect(&rig, true, "before");
    only_favorites(&rig, true);
    rig.run();
    expect(&rig, false, "switched on");
    assert_eq!(rig.status().activity, DriveActivity::Idle);

    // Its details went before, so they're kept right: they may say what to hide.
    rig.calls();
    rig.change(&clip, |c| c.note = "changed".into());
    rig.after(30);
    assert_eq!(rig.sent(), ["details clip"]);

    rig.change(&clip, |c| c.favorite = true);
    rig.after(30);
    expect(&rig, true, "with a star");
    rig.change(&clip, |c| c.favorite = false);
    rig.after(30);
    expect(&rig, false, "without it again");
    rig.restart();
    only_favorites(&rig, true);
    rig.run();
    expect(&rig, false, "after a restart");
    only_favorites(&rig, false);
    rig.run();
    expect(&rig, true, "switched off");
    only_favorites(&rig, true);
    rig.uploader.tell(News::Upload(clip.clone()));
    rig.run();
    expect(&rig, true, "asked for");
    rig.world().busy = None;
    rig.after(5);
    expect(&rig, false, "it's on Drive");
    assert_eq!(rig.videos().len(), 1);
}

#[test]
fn an_upload_that_has_started_goes_on_without_the_star() {
    let mut rig = Rig::new();
    only_favorites(&rig, true);
    let clip = rig.add("clip", |c| c.favorite = true);
    rig.world().fail = vec![("piece", DriveError::Later("No connection.".into()))];
    rig.after(30);
    rig.change(&clip, |c| c.favorite = false);
    rig.after(30);
    assert!(rig.state().has_video("clip"));
}

#[test]
fn the_status_says_how_full_drive_is_and_which_clip_is_uploading() {
    let rig = Rig::new();
    (rig.world().used, rig.world().limit) = (5000, Some(RESERVE * 9));
    rig.add("clip", |_| {});
    let (mut queue, uploader) = Queue::new(setup(rig.dir.path(), &rig.drive, &rig.connected));
    let uploader = Arc::new(uploader);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (during, log) = (Arc::clone(&uploader), Arc::clone(&seen));
    *rig.drive.on_piece.lock().unwrap() =
        Some(Box::new(move |_, _| log.lock().unwrap().push(during.status().unwrap().activity)));
    let mut now = Instant::now();
    // Returns how often Drive was asked how full it is.
    let mut after = |secs: u64| {
        now += Duration::from_secs(secs);
        while queue.step(now).is_zero() {}
        rig.calls().iter().filter(|c| *c == "about").count()
    };
    after(0);
    let uploading = DriveActivity::Uploading { title: "clip".into(), percent: 28, clip: "clip".into() };
    assert_eq!(seen.lock().unwrap()[2], uploading);
    let storage = || uploader.status().map(|s| (s.used_bytes, s.limit_bytes)).unwrap();
    assert_eq!(storage(), (Some(5000), Some(RESERVE * 9)));

    assert_eq!(after(60), 0);
    rig.world().busy = Some("until Some Game closes".into());
    assert_eq!(after(30 * 60), 0, "not during a game");
    (rig.world().busy, rig.world().used, rig.world().limit) = (None, 7000, None);
    assert_eq!(after(30), 1);
    assert_eq!(storage(), (Some(7000), None));
    assert_eq!(after(29 * 60), 0);
}

#[test]
fn details_from_an_older_version_are_sent_again_once_and_alone() {
    let mut rig = Rig::new();
    rig.add("clip", |_| {});
    rig.after(30);
    assert_eq!(rig.details("clip")["kind"], "clip");
    // What an older version sent had no `kind`, so it has another fingerprint.
    let path = rig.dir.path().join("cloud.json");
    let mut state = rig.state();
    for account in state.accounts.values_mut() {
        account.clips.get_mut("clip").unwrap().details_sent = Some("older".into());
    }
    state.save(&path).unwrap();
    rig.restart();
    rig.run();
    assert_eq!(rig.sent(), ["details clip"]);
    rig.restart();
    rig.run();
    assert_eq!(rig.sent(), [""; 0]);
}

/// A change from the phone, a few seconds after everything that was done here.
fn change(clips: &[&str]) -> PhoneChange {
    let clips = clips.iter().map(|c| (*c).to_string()).collect();
    PhoneChange { version: 1, at: Utc::now() + Age::seconds(5), clips, ..PhoneChange::default() }
}

#[test]
fn a_change_from_the_phone_arrives_in_the_library_and_on_drive() {
    let mut rig = Rig::new();
    let path = rig.add("clip", |c| c.tags = vec!["ranked".into()]);
    rig.after(60);
    let library = rig.status().arrived;
    rig.calls();

    rig.phone("change-1", &PhoneChange {
        title: Some("Last alive".into()),
        add_tags: vec!["Best".into()],
        bookmarks: vec![PhoneBookmark { at_ms: 1500, label: "Here".into() }],
        ..change(&["clip"])
    });
    rig.world().busy = Some("until Some Game closes".into());
    rig.after(60);
    assert!(rig.has("change-1"), "not while the user plays");
    assert_eq!(rig.details("clip")["title"], "clip");

    rig.world().busy = None;
    rig.after(60);
    let saved = FsLibraryStore::saved_details(&path).unwrap();
    assert_eq!((saved.title.as_str(), saved.tags.len(), saved.events.len()), ("Last alive", 2, 1));
    let details = rig.details("clip");
    assert_eq!(details["title"], "Last alive");
    assert_eq!(details["events"][0]["label"], "Here");
    assert_eq!(details["bookmarks"], details["events"]);
    assert!(!rig.has("change-1"));
    assert!(rig.status().arrived > library, "the app reads the library again");
    let calls = rig.calls();
    let place = |what: &str| calls.iter().position(|c| c.starts_with(what)).unwrap();
    assert!(place("details clip") < place("delete change-1"), "or the phone would show the old title: {calls:?}");
}

#[test]
fn an_edit_from_the_phone_arrives_and_goes_back_with_the_details() {
    let mut rig = Rig::new();
    let path = rig.add("clip", |_| {});
    let hidden = BlurBox::new(0.1, 0.1, 0.2, 0.2, BlurStyle::Solid);
    EditList { blur: vec![hidden], ..EditList::default() }.save(&path).unwrap();
    rig.after(60);
    let phones = BlurBox { during: Some((1.0, 2.0)), phone: true, ..hidden };
    let edit = ClipEdit { blur: vec![phones], trim: Some((1.0, 4.0)), ..ClipEdit::default() };
    rig.phone("change-1", &PhoneChange { edit: Some(edit), ..change(&["clip"]) });
    rig.after(60);
    let saved = EditList::load(&path).unwrap();
    assert_eq!((saved.blur, saved.trim), (vec![hidden, phones], Some((1.0, 4.0))));
    let details = rig.details("clip");
    assert_eq!(details["edit"]["trim"][1], 4.0);
    assert_eq!(details["edit"]["blur"][1]["during"][0], 1.0);
    assert_eq!(details["edit"]["blur"][1]["phone"], true);
    assert_eq!(details["edit"]["blur"][0].get("phone"), None);
    assert!(!rig.has("change-1"));

    // Off this PC, only the details on Drive change. What was hidden here stays hidden.
    std::fs::remove_file(&path).unwrap();
    rig.after(60);
    let edit = ClipEdit { trim: Some((2.0, 3.0)), ..ClipEdit::default() };
    rig.phone("change-2", &PhoneChange { edit: Some(edit), ..change(&["clip"]) });
    rig.after(60);
    let details = rig.details("clip");
    assert_eq!(details["edit"]["trim"][0], 2.0);
    assert_eq!(details["edit"]["blur"].as_array().unwrap().len(), 1);
    assert!(details["picture"].is_null(), "it was made for the other boxes");
}

#[test]
fn a_change_stays_on_drive_until_the_details_are_there_too() {
    let mut rig = Rig::new();
    rig.add("clip", |_| {});
    rig.after(60);
    rig.phone("change-1", &PhoneChange { favorite: Some(true), ..change(&["clip"]) });
    rig.world().fail = vec![("details", DriveError::Later("No connection.".into()))];
    rig.after(60);
    assert!(rig.has("change-1"));
    rig.after(60);
    assert!(!rig.has("change-1"));
    assert_eq!(rig.details("clip")["favorite"], true);
}

#[test]
fn a_clip_deleted_on_the_phone_only_leaves_this_pc_if_the_user_said_so() {
    let mut rig = Rig::new();
    let keep = rig.add("keep", |_| {});
    let bin = rig.add("bin", |_| {});
    let refused = rig.add("refused", |c| c.title = "refused".into());
    rig.after(60);
    for clip in ["keep", "bin", "refused"] {
        rig.trash(clip);
    }
    rig.phone("change-1", &PhoneChange { delete: Some(DeleteFrom::Drive), ..change(&["keep"]) });
    rig.phone("change-2", &PhoneChange { delete: Some(DeleteFrom::DriveAndPc), ..change(&["bin", "refused", "../other"]) });
    rig.calls();
    rig.after(60);
    assert!(keep.exists() && !bin.exists() && refused.exists());
    assert!(bin.with_extension("mp4.binned").exists());
    assert!(!rig.has("change-1"));
    assert!(rig.has("change-2"), "one of its clips may be on another PC");
    assert!(rig.clip_state("keep").removed && rig.clip_state("bin").removed);
    let problem = rig.status().phone_problem.unwrap();
    assert!(problem.starts_with("“refused” was deleted on your phone, but it's still on this PC."), "{problem}");
    rig.after(60);
    assert_eq!(rig.sent(), [""; 0], "nothing goes back to Drive");
}

#[test]
fn an_album_gets_its_new_name_on_every_clip() {
    let mut rig = Rig::new();
    let best = |c: &mut ClipMetadata| c.tags = vec!["best".into()];
    let on_drive = rig.add("clip", best);
    let old = rig.add("old", |c| {
        best(c);
        c.created_at -= Age::hours(1);
    });
    rig.after(60);
    rig.phone("change-1", &PhoneChange {
        renamed_album: Some("Best".into()),
        remove_tags: vec!["Best".into()],
        add_tags: vec!["Clutches".into()],
        ..change(&["clip"])
    });
    rig.after(60);
    for path in [on_drive, old] {
        assert_eq!(FsLibraryStore::saved_details(&path).unwrap().tags, ["Clutches"]);
    }
    assert!(!rig.has("change-1"));
}

#[test]
fn a_clip_that_is_only_on_drive_can_still_be_changed() {
    let mut rig = Rig::new();
    let path = rig.add("clip", |c| c.note = "Kept".into());
    rig.after(60);
    std::fs::remove_file(FsLibraryStore::sidecar_path_for(&path)).unwrap();
    std::fs::remove_file(&path).unwrap();
    rig.phone("change-1", &PhoneChange { title: Some("Ace".into()), ..change(&["clip"]) });
    rig.after(60);
    let details = rig.details("clip");
    assert_eq!((details["title"].as_str(), details["note"].as_str()), (Some("Ace"), Some("Kept")));
    assert!(!rig.has("change-1"));

    // The drive with the library is unplugged. That doesn't mean the clips are gone.
    rig.phone("change-2", &PhoneChange { title: Some("Two".into()), ..change(&["clip"]) });
    std::fs::rename(rig.dir.path().join("clips"), rig.dir.path().join("unplugged")).unwrap();
    rig.after(60);
    assert!(rig.has("change-2"));
}

#[test]
fn a_change_that_cannot_be_used_is_left_alone() {
    let mut rig = Rig::new();
    let path = rig.add("clip", |_| {});
    rig.after(60);
    rig.phone("newer", &PhoneChange { version: 99, title: Some("No".into()), ..change(&["clip"]) });
    rig.phone("unknown", &PhoneChange { title: Some("No".into()), ..change(&["from-another-pc"]) });
    rig.after(60);
    rig.calls();
    rig.after(60);
    assert!(rig.has("newer") && rig.has("unknown"));
    assert!(!rig.calls().iter().any(|c| c.starts_with("read")), "each is read once");
    assert_eq!(FsLibraryStore::saved_details(&path).unwrap().title, "clip");
}

#[test]
fn a_change_reaches_details_on_drive_also_when_only_videos_upload() {
    let mut rig = Rig::new();
    let path = rig.add("clip", |_| {});
    rig.after(60);
    let config = AppConfig { clips_dir: rig.dir.path().join("clips"), drive_videos_only: true, ..AppConfig::default() };
    rig.uploader.tell(News::Settings(Box::new(config)));
    rig.phone("change-1", &PhoneChange { title: Some("Ace".into()), ..change(&["clip"]) });
    rig.after(60);
    assert_eq!(FsLibraryStore::saved_details(&path).unwrap().title, "Ace");
    assert_eq!(rig.details("clip")["title"], "Ace");
    assert!(!rig.has("change-1"));
}

/// A video that was added on the phone, with everything beside it.
fn from_the_phone(rig: &Rig, id: &str, contents: &[u8], change: impl FnOnce(&mut serde_json::Value)) {
    let mut details = serde_json::json!({
        "version": 1, "id": id, "kind": "clip", "title": "Triple at the lord", "game": "Mobile Legends",
        "created_at": "2026-12-29T20:00:00Z", "duration_secs": 38.0, "size_bytes": contents.len(),
        "width": 1600, "height": 720, "fps": 30, "tags": ["ranked"],
        "tracks": [{ "kind": "mix", "stream": 0, "gain": 1.0, "muted": false }], "note": "", "favorite": true,
        "bookmarks": [], "edit": { "parts": [], "blur": [], "volumes": [], "trim": null, "thumbnail_at": null },
        "edit_unreadable": false, "outdated_export": false, "video": format!("{id}-clip"), "picture": null,
    });
    change(&mut details);
    let details = details.to_string().into_bytes();
    for (kind, contents) in [("details", details), ("picture", b"picture".to_vec()), ("clip", contents.to_vec())] {
        let file = PhoneFile {
            id: format!("{id}-{kind}"),
            properties: [("metal", kind), ("by", "phone"), ("clip", id)].map(|(k, v)| (k.into(), v.into())).into(),
            created: "2026-12-30T09:00:00.000Z".into(),
            size: contents.len() as u64,
            md5: md5(&contents),
        };
        rig.world().phone.insert(file.id.clone(), (file, contents));
    }
}

fn some_mp4() -> Vec<u8> {
    let mut video = b"\0\0\0\x10ftypisom\0\0\0\0".to_vec();
    video.resize(3500, 7);
    video
}

fn parts(rig: &Rig) -> usize {
    let files = std::fs::read_dir(rig.dir.path().join("clips")).unwrap().flatten();
    files.filter(|f| f.path().extension().is_some_and(|e| e == "part")).count()
}

#[test]
fn a_video_from_the_phone_comes_into_the_library_once() {
    let mut rig = Rig::new();
    from_the_phone(&rig, "p1", &some_mp4(), |d| {
        d["edit"]["blur"] = serde_json::json!([{ "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.1, "style": "solid" }]);
        d["edit"]["trim"] = serde_json::json!([1.0, 9.0]);
    });
    rig.after(60);

    let path = rig.dir.path().join("clips/Mobile Legends/Triple at the lord.mp4");
    assert_eq!(std::fs::read(&path).unwrap(), some_mp4());
    let clips = rig.store().list_clips().unwrap();
    assert_eq!(clips.len(), 1);
    let clip = &clips[0];
    assert_eq!((clip.id.as_str(), clip.title.as_str(), clip.game.as_str()), ("p1", "Triple at the lord", "Mobile Legends"));
    assert_eq!((clip.tags.as_slice(), clip.favorite, clip.is_new), (&["ranked".to_string()][..], true, true));
    assert!(!clip.made_by_us, "the storage limit never deletes it");
    let edit = EditList::load(&path).unwrap();
    assert_eq!((edit.blur.len(), edit.blur[0].style, edit.trim), (1, BlurStyle::Solid, Some((1.0, 9.0))));
    assert_eq!((rig.status().arrived, parts(&rig)), (1, 0));

    // The files on Drive are the PC's now, and it writes the details from here on.
    assert!(rig.world().phone.is_empty());
    let clip = rig.clip_state("p1");
    assert_eq!((clip.video_id.as_deref(), clip.details_id.as_deref()), (Some("p1-clip"), Some("p1-details")));
    assert!(clip.done);
    let sent = rig.sent();
    assert!(!sent.iter().any(|c| c.starts_with("start") || c.starts_with("upload")), "{sent:?}");
    rig.change(&path, |c| c.title = "Lord".into());
    rig.after(60);
    assert_eq!(rig.sent(), ["details p1"]);
    assert_eq!(rig.details("p1")["title"], "Lord");

    // Deleted here, it stays deleted.
    std::fs::remove_file(&path).unwrap();
    rig.restart();
    rig.run();
    rig.after(60);
    assert!(!path.exists());
}

#[test]
fn an_edit_waits_for_the_clip_that_was_added_to_it() {
    let mut rig = Rig::new();
    let path = rig.add("clip", |_| {});
    rig.after(60);
    let part = |clip: &str, end| Part { clip: Some(clip.into()), start: 0.0, end };
    let edit = ClipEdit { parts: vec![part("clip", 3.0), part("p1", 9.0)], ..ClipEdit::default() };
    rig.phone("change-1", &PhoneChange { edit: Some(edit), ..change(&["clip"]) });
    rig.after(60);
    assert!(rig.has("change-1"), "the other clip is still on the phone");
    from_the_phone(&rig, "p1", &some_mp4(), |_| {});
    rig.after(60);
    rig.after(60);
    let ends: Vec<f64> = EditList::load(&path).unwrap().segments.iter().map(|s| s.end).collect();
    assert_eq!(ends, [3.0, 9.0]);
    assert_eq!(rig.details("clip")["edit"]["parts"][1]["clip"], "p1");
    assert!(!rig.has("change-1"));
}

#[test]
fn a_download_waits_for_a_game_and_goes_on_after_a_restart() {
    let mut rig = Rig::new();
    from_the_phone(&rig, "p1", &some_mp4(), |_| {});
    *rig.drive.on_piece.lock().unwrap() = Some(Box::new(|world, at| {
        if at == 1000 {
            world.lock().unwrap().busy = Some("until Some Game closes".into());
        }
    }));
    rig.after(60);
    assert_eq!((rig.store().list_clips().unwrap().len(), parts(&rig)), (0, 1));
    assert_eq!(rig.calls().iter().filter(|c| c.starts_with("download")).count(), 1);
    rig.after(120);
    assert!(!rig.calls().contains(&"phone_files".to_string()), "nothing is asked during a game");

    *rig.drive.on_piece.lock().unwrap() = None;
    rig.world().busy = None;
    rig.restart();
    rig.run();
    assert!(rig.calls().contains(&"download p1-clip from 2000".to_string()));
    assert_eq!((rig.store().list_clips().unwrap().len(), parts(&rig)), (1, 0));
}

#[test]
fn a_lost_reply_does_not_bring_a_video_twice() {
    let mut rig = Rig::new();
    from_the_phone(&rig, "p1", &some_mp4(), |_| {});
    rig.world().fail = vec![("claim", DriveError::Later("No connection.".into()))];
    rig.after(60);
    assert_eq!(rig.status().activity, waiting("to try again. No connection."));
    // The user has renamed it by now.
    let path = rig.store().list_clips().unwrap()[0].file_path.clone();
    std::fs::rename(&path, path.with_file_name("Other.mp4")).unwrap();
    std::fs::rename(FsLibraryStore::sidecar_path_for(&path), FsLibraryStore::sidecar_path_for(&path.with_file_name("Other.mp4"))).unwrap();
    rig.calls();
    rig.after(60);
    let calls = rig.calls();
    assert!(!calls.iter().any(|c| c.starts_with("download")), "{calls:?}");
    assert!(rig.world().phone.is_empty());
    assert_eq!(rig.store().list_clips().unwrap().len(), 1);
}

#[test]
fn a_phone_video_that_cannot_be_used_stays_on_drive_and_holds_nothing_up() {
    let mut rig = Rig::new();
    from_the_phone(&rig, "a-newer", &some_mp4(), |d| d["version"] = 99.into());
    from_the_phone(&rig, "b-unreadable", &some_mp4(), |d| d["edit_unreadable"] = true.into());
    from_the_phone(&rig, "c-bare", &some_mp4(), |_| {});
    from_the_phone(&rig, "../evil", &some_mp4(), |_| {});
    from_the_phone(&rig, "good", &some_mp4(), |d| d["title"] = "../../Good".into());
    rig.world().phone.remove("c-bare-details");
    rig.add("mine", |_| {});
    rig.after(60);
    let clips = rig.store().list_clips().unwrap();
    let mut ids: Vec<_> = clips.iter().map(|c| c.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["good", "mine"]);
    assert!(clips.iter().all(|c| c.file_path.starts_with(rig.dir.path().join("clips"))));
    assert_eq!(rig.world().phone.keys().filter(|k| k.ends_with("-clip")).count(), 4);
    assert!(rig.clip_state("mine").done, "uploads go on");
    assert_eq!(rig.status().activity, DriveActivity::Idle);
    rig.calls();
    rig.after(60);
    assert!(!rig.calls().iter().any(|c| c.starts_with("download")), "not over and over");
}

#[test]
fn a_damaged_download_starts_over() {
    let mut rig = Rig::new();
    from_the_phone(&rig, "p1", &some_mp4(), |_| {});
    let right = std::mem::replace(&mut rig.world().phone.get_mut("p1-clip").unwrap().0.md5, "0".repeat(32));
    rig.after(60);
    assert_eq!(rig.status().activity, waiting("to try again. A download came out damaged."));
    assert_eq!((rig.store().list_clips().unwrap().len(), parts(&rig)), (0, 0));
    rig.world().phone.get_mut("p1-clip").unwrap().0.md5 = right;
    rig.after(60);
    assert_eq!(rig.store().list_clips().unwrap().len(), 1);
}

#[test]
fn another_kind_of_video_is_converted() {
    let paths = metal_ffmpeg::discovery::discover_ffmpeg().expect("ffmpeg.exe required");
    let mut rig = Rig::new();
    let source = rig.dir.path().join("gallery.mkv");
    let made = std::process::Command::new(&paths.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=s=320x180:r=30:d=1", "-c:v", "mpeg4"])
        .arg(&source)
        .status()
        .unwrap();
    assert!(made.success());
    from_the_phone(&rig, "p1", &std::fs::read(&source).unwrap(), |d| d["game"] = "".into());
    rig.after(60);
    let clip = rig.store().list_clips().unwrap().remove(0);
    assert!(clip.file_path.ends_with("Imported/Triple at the lord.mp4"), "{:?}", clip.file_path);
    assert_eq!((clip.width, clip.height, clip.fps), (320, 180, 30));
    assert_eq!(&std::fs::read(&clip.file_path).unwrap()[4..8], b"ftyp");
    assert!(clip.thumbnail_path.is_some());
    assert_eq!(parts(&rig), 0);
}
