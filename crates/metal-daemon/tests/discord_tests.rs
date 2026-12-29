//! Posts clips to a pretend Discord on this PC. Nothing here contacts the real one.

use metal_cloud::secrets::{Secret, SecretStore};
use metal_core::config::AppConfig;
use metal_core::edit::{BlurBox, BlurStyle, EditList};
use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, DriveActivity};
use metal_core::share::{ShareConfig, ShareService};
use metal_core::traits::LibraryStore;
use metal_daemon::discord::{NewClips, Poster, Queue, Setup};
use metal_ffmpeg::discovery::{discover_ffmpeg, FfmpegPaths};
use metal_ffmpeg::probe::probe_media;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// How the pretend Discord takes a clip.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Posted,
    UnknownWebhook,
    /// Takes everything, then hangs up without a word.
    Silence,
}

struct World {
    dir: TempDir,
    config: AppConfig,
    secrets: SecretStore,
    ffmpeg: FfmpegPaths,
    answer: Arc<Mutex<Answer>>,
    /// The body of every post.
    posts: Arc<Mutex<Vec<Vec<u8>>>>,
    busy: Arc<Mutex<Option<String>>>,
    announced: Arc<Mutex<Vec<String>>>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.secrets.delete(ShareService::Discord);
    }
}

fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let lines = head.lines().filter_map(|l| l.split_once(": "));
    let len = lines.filter(|(k, _)| k.eq_ignore_ascii_case("Content-Length")).map(|(_, v)| v).next();
    let mut body = vec![0; len.map_or(0, |len| len.parse().unwrap())];
    stream.read_exact(&mut body).unwrap();
    (head, body)
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let share = ShareConfig {
            service: ShareService::Discord,
            discord_new_clips: true,
            ..Default::default()
        };
        let clips_dir = dir.path().join("clips");
        std::fs::create_dir(&clips_dir).unwrap();
        let secrets = SecretStore::named(&format!("MetalTV-test-{}", uuid::Uuid::new_v4()));
        let world = Self {
            dir,
            config: AppConfig { clips_dir, share, ..AppConfig::default() },
            secrets,
            ffmpeg: discover_ffmpeg().expect("ffmpeg.exe required"),
            answer: Arc::new(Mutex::new(Answer::Posted)),
            posts: Arc::default(),
            busy: Arc::default(),
            announced: Arc::default(),
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let webhook = format!("http://{}/api/webhooks/111/t0ken", listener.local_addr().unwrap());
        world.secrets.save(ShareService::Discord, &Secret(webhook)).unwrap();
        let (answer, posts) = (Arc::clone(&world.answer), Arc::clone(&world.posts));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (head, body) = read_request(&mut stream);
                let answer = *answer.lock().unwrap();
                let is_post = head.starts_with("POST ");
                if is_post {
                    posts.lock().unwrap().push(body);
                }
                let (status, reply) = match answer {
                    Answer::UnknownWebhook => ("404 Not Found", "{}"),
                    Answer::Silence if is_post => continue,
                    _ => ("200 OK", r#"{"guild_id":"222","channel_id":"333","id":"444"}"#),
                };
                let len = reply.len();
                let text = format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{reply}");
                let _ = stream.write_all(text.as_bytes());
            }
        });
        world
    }

    fn queue(&self) -> (Queue, Poster) {
        let (busy, announced) = (Arc::clone(&self.busy), Arc::clone(&self.announced));
        Queue::new(Setup {
            config_path: self.dir.path().join("config.toml"),
            config: self.config.clone(),
            ffmpeg: Some(self.ffmpeg.clone()),
            secrets: self.secrets.clone(),
            busy: Box::new(move |_| busy.lock().unwrap().clone()),
            check_every: Duration::from_millis(1),
            announce: Box::new(move |_, title, why| announced.lock().unwrap().push(format!("{title}: {why}"))),
        })
    }

    /// Two seconds of a white picture with a tone, as the recorder would have saved it.
    fn clip(&self, name: &str) -> ClipMetadata {
        let file = self.config.clips_dir.join(format!("{name}.mp4"));
        let made = Command::new(&self.ffmpeg.ffmpeg)
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=white:s=320x180:r=30:d=2"])
            .args(["-f", "lavfi", "-i", "sine=d=2", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(&file)
            .status();
        assert!(made.unwrap().success());
        let probe = probe_media(&self.ffmpeg, &file).unwrap();
        let clip = ClipMetadata {
            id: format!("id of {name}"),
            title: name.into(),
            created_at: chrono::Utc::now(),
            duration_secs: probe.duration_secs,
            tracks: probe.tracks,
            file_path: file,
            made_by_us: true,
            ..ClipMetadata::default()
        };
        FsLibraryStore::new(self.config.clips_dir.clone()).save_sidecar(&clip).unwrap();
        clip
    }

    fn new_clip(&self, to: &NewClips, name: &str) -> ClipMetadata {
        let clip = self.clip(name);
        to.add(&clip);
        clip
    }

    fn posts(&self) -> usize {
        self.posts.lock().unwrap().len()
    }

    /// Title and video of the last post.
    fn last_post(&self) -> (String, PathBuf) {
        let body = self.posts.lock().unwrap().last().unwrap().clone();
        let find = |what: &[u8], from: usize| {
            from + body[from..].windows(what.len()).position(|w| w == what).expect("part of the message")
        };
        let json = find(b"{", 0);
        let json = &body[json..find(b"\r\n", json)];
        let json: serde_json::Value = serde_json::from_slice(json).unwrap();
        let video = find(b"video/mp4\r\n\r\n", 0) + b"video/mp4\r\n\r\n".len();
        let end = body.len() - body.iter().rev().skip(2).position(|b| *b == b'\n').unwrap() - 4;
        let file = self.dir.path().join("posted.mp4");
        std::fs::write(&file, &body[video..end]).unwrap();
        (json["content"].as_str().unwrap().into(), file)
    }

    /// Brightness of the first picture, 0 to 255, and the loudest sample in dB.
    fn look_and_listen(&self, video: &Path) -> (u8, f64) {
        let ffmpeg = || Command::new(&self.ffmpeg.ffmpeg);
        let picture = ffmpeg()
            .args(["-loglevel", "error", "-i"])
            .arg(video)
            .args(["-frames:v", "1", "-vf", "scale=1:1", "-pix_fmt", "gray", "-f", "rawvideo", "-"])
            .output()
            .unwrap();
        let sound = ffmpeg().arg("-i").arg(video).args(["-vn", "-af", "volumedetect", "-f", "null", "-"]).output();
        let sound = String::from_utf8_lossy(&sound.unwrap().stderr).into_owned();
        let loudest = sound.split("max_volume: ").nth(1).and_then(|s| s.split(' ').next()).unwrap();
        (picture.stdout[0], loudest.parse().unwrap())
    }

    fn list(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("discord.json")).unwrap_or_default()
    }
}

#[test]
fn a_new_clip_is_posted_once_and_nothing_is_left_behind() {
    let world = World::new();
    let (mut queue, poster) = world.queue();
    queue.step(Instant::now());
    assert_eq!(poster.status().activity, DriveActivity::Idle);

    let recording = ClipMetadata { is_full_recording: true, ..world.clip("Whole match") };
    poster.new_clips().add(&recording);
    assert_eq!(world.list(), "", "a full recording never goes by itself");

    world.new_clip(&poster.new_clips(), "Valorant Ace");
    assert!(world.list().contains("Valorant Ace"));
    for _ in 0..3 {
        queue.step(Instant::now());
    }
    assert_eq!(world.posts(), 1);
    let (title, video) = world.last_post();
    assert_eq!(title, "Valorant Ace");
    let (brightness, loudest) = world.look_and_listen(&video);
    assert!(brightness > 200 && loudest > -40.0, "{brightness} {loudest}");
    let status = poster.status();
    assert_eq!((status.activity, status.left, status.problem), (DriveActivity::Idle, 0, None));
    assert_eq!(world.list(), "");
    assert!(!world.dir.path().join("discord-upload").exists());
    assert!(world.announced.lock().unwrap().is_empty());
}

#[test]
fn what_was_hidden_muted_or_trimmed_off_before_posting_stays_here() {
    let world = World::new();
    let (mut queue, poster) = world.queue();
    let clip = world.new_clip(&poster.new_clips(), "Private");
    let everything = BlurBox { x: 0.0, y: 0.0, w: 1.0, h: 1.0, style: BlurStyle::Solid };
    let volumes = clip.tracks.iter().map(|t| metal_core::edit::TrackVolume { kind: t.kind, gain: 1.0, muted: true });
    let edit = EditList {
        blur: vec![everything],
        volumes: volumes.collect(),
        trim: Some((0.5, 1.5)),
        ..EditList::default()
    };
    edit.save(&clip.file_path).unwrap();
    queue.step(Instant::now());
    let (_, video) = world.last_post();
    let (brightness, loudest) = world.look_and_listen(&video);
    assert!(brightness < 40 && loudest < -80.0, "{brightness} {loudest}");
    let secs = probe_media(&world.ffmpeg, &video).unwrap().duration_secs;
    assert!((0.9..1.2).contains(&secs), "{secs}");

    // When there's no telling what's hidden, nothing is posted.
    let clip = world.new_clip(&poster.new_clips(), "Damaged");
    std::fs::write(EditList::path_for(&clip.file_path), "{").unwrap();
    queue.step(Instant::now());
    assert_eq!((world.posts(), world.list()), (1, String::new()));
    assert!(poster.status().problem.unwrap().contains("can't be read"));
}

#[test]
fn nothing_is_posted_while_it_is_off_and_turning_it_off_forgets_what_waited() {
    let mut world = World::new();
    let (mut queue, poster) = world.queue();
    world.new_clip(&poster.new_clips(), "Before");
    let on = world.config.clone();
    world.config.share.discord_new_clips = false;
    poster.configure(&world.config);
    world.new_clip(&poster.new_clips(), "While it is off");
    queue.step(Instant::now());
    assert_eq!(poster.status().activity, DriveActivity::Off);
    poster.configure(&on);
    queue.step(Instant::now());
    // The switch only counts for Discord.
    let mut elsewhere = on.clone();
    elsewhere.share.service = ShareService::S3;
    poster.configure(&elsewhere);
    world.new_clip(&poster.new_clips(), "Elsewhere");
    queue.step(Instant::now());
    assert_eq!((world.posts(), world.list()), (0, String::new()));
}

#[test]
fn it_waits_for_the_game_and_stops_when_one_opens() {
    let world = World::new();
    let (mut queue, poster) = world.queue();
    *world.busy.lock().unwrap() = Some("until VALORANT closes".into());
    let clip = world.new_clip(&poster.new_clips(), "Old name");
    queue.step(Instant::now());
    let why = "until VALORANT closes".to_string();
    assert_eq!(poster.status().activity, DriveActivity::Waiting { why });
    assert_eq!((world.posts(), poster.status().left), (0, 1));

    // A restart doesn't forget it, and neither does a new name.
    drop((queue, poster));
    let renamed = world.config.clips_dir.join("New name.mp4");
    std::fs::rename(&clip.file_path, &renamed).unwrap();
    std::fs::remove_file(FsLibraryStore::sidecar_path_for(&clip.file_path)).unwrap();
    let details = ClipMetadata { title: "New name".into(), file_path: renamed, ..clip };
    FsLibraryStore::new(world.config.clips_dir.clone()).save_sidecar(&details).unwrap();
    // Free when asked first, and busy as soon as it has started.
    let asked = Arc::new(Mutex::new(0));
    let (mut queue, poster) = {
        let asked = Arc::clone(&asked);
        Queue::new(Setup {
            config_path: world.dir.path().join("config.toml"),
            config: world.config.clone(),
            ffmpeg: Some(world.ffmpeg.clone()),
            secrets: world.secrets.clone(),
            busy: Box::new(move |_| {
                *asked.lock().unwrap() += 1;
                (*asked.lock().unwrap() == 2).then(|| "until it closes".into())
            }),
            check_every: Duration::ZERO,
            announce: Box::new(|_, title, why| panic!("{title}: {why}")),
        })
    };
    queue.step(Instant::now());
    assert_eq!(world.posts(), 0, "a game opened");
    assert!(world.list().contains("id of Old name"), "so it's still waiting");
    queue.step(Instant::now());
    assert_eq!(world.posts(), 1);
    assert_eq!(world.last_post().0, "New name");

    // One that was deleted isn't posted, and that's no problem.
    let clip = world.new_clip(&poster.new_clips(), "Deleted");
    std::fs::remove_file(&clip.file_path).unwrap();
    queue.step(Instant::now());
    assert_eq!((world.posts(), world.list()), (1, String::new()));
    assert_eq!(poster.status().problem, None);
}

#[test]
fn a_failed_post_is_tried_again_but_one_that_may_have_arrived_is_not() {
    let mut world = World::new();
    let (mut queue, poster) = world.queue();
    *world.answer.lock().unwrap() = Answer::UnknownWebhook;
    world.new_clip(&poster.new_clips(), "One");
    world.new_clip(&poster.new_clips(), "Two");
    let start = Instant::now();
    queue.step(start);
    assert!(poster.status().problem.unwrap().contains("doesn't know this webhook"));
    let wait = queue.step(start + Duration::from_secs(10));
    assert_eq!(wait, Duration::from_secs(50));
    let why = "to try again".to_string();
    assert_eq!(poster.status().activity, DriveActivity::Waiting { why });
    queue.step(start + Duration::from_secs(61));
    assert_eq!(world.announced.lock().unwrap().len(), 1, "said once, not for every clip and try");
    assert_eq!((world.posts(), poster.status().left), (0, 2));
    assert!(world.list().contains("One") && world.list().contains("Two"));

    // Saving other sharing settings tries again at once.
    *world.answer.lock().unwrap() = Answer::Posted;
    world.config.share.http_url = "changed".into();
    poster.configure(&world.config);
    queue.step(start + Duration::from_secs(62));
    queue.step(start + Duration::from_secs(62));
    assert_eq!((world.posts(), world.list()), (2, String::new()));
    assert_eq!(poster.status().problem, None);

    *world.answer.lock().unwrap() = Answer::Silence;
    world.new_clip(&poster.new_clips(), "Three");
    for minutes in [2, 60, 600] {
        queue.step(start + Duration::from_secs(minutes * 60));
    }
    assert_eq!((world.posts(), world.list()), (3, String::new()));
    assert!(poster.status().problem.unwrap().contains("check the channel"));
}

#[test]
fn the_thread_posts_by_itself_and_stops_when_asked() {
    let world = World::new();
    let announced = Arc::clone(&world.announced);
    let poster = Poster::start(Setup {
        config_path: world.dir.path().join("config.toml"),
        config: world.config.clone(),
        ffmpeg: Some(world.ffmpeg.clone()),
        secrets: world.secrets.clone(),
        busy: Box::new(|_| None),
        check_every: Duration::from_secs(5),
        announce: Box::new(move |_, title, why| announced.lock().unwrap().push(format!("{title}: {why}"))),
    });
    let new_clips = poster.new_clips();
    std::thread::sleep(Duration::from_millis(100));
    world.new_clip(&new_clips, "Quick");
    let until = Instant::now() + Duration::from_secs(40);
    while (world.posts() == 0 || poster.status().left > 0) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(world.posts(), 1, "{:?} {:?}", poster.status(), world.announced.lock().unwrap());
    poster.finish();
    // Clips that are saved while the recorder closes are posted next time.
    world.new_clip(&new_clips, "Late");
    assert!(world.list().contains("Late"));
}
