//! Speaks to the voice command with Windows' own computer voices. Everything is in memory: no
//! microphone and no speakers.

use metal_core::sounds::{SoundSettings, SoundStyle};
use metal_core::config::AppConfig;
use metal_core::models::{CaptureStatus, EncoderKind, ResolutionPreset, TrackKind};
use metal_core::traits::{AudioBackend, CaptureBackend};
use metal_daemon::engine::Engine;
use metal_daemon::mic::{GatedMic, MicControl};
use metal_daemon::recorder::CaptureSession;
use metal_daemon::targets::{Resolution, ResolvedSource};
use metal_daemon::voice_clip::VoiceClip;
use metal_daemon::wgc::{CaptureTarget, SourceSize};
use metal_ffmpeg::discovery::discover_ffmpeg;
use metal_ffmpeg::probe::probe_media;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, GUID, HSTRING, PCWSTR};
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVE_FORMAT_PCM};
use windows::Win32::Media::Speech::{
    ISpObjectTokenCategory, ISpStream, ISpVoice, SpObjectTokenCategory, SpStream, SpVoice,
    SPCAT_VOICES,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STREAM_SEEK_CUR,
    STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;

const RATE: usize = 48_000;
/// 20 ms in stereo, as the recorder reads it.
const BLOCK: usize = RATE / 50 * 2;
const COMMAND: &str = "Metal, clip that";

/// Says something as 48 kHz stereo, with a second of silence after it. `voice` counts from 0.
fn say(voice: u32, speed: i32, text: &str) -> windows::core::Result<Vec<f32>> {
    const WAVE_FORMAT: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: RATE as u32 * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    // Windows' voices crash when several speak at once.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _speaking = ONE_AT_A_TIME.lock();
    let mut spoken = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let voices: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        voices.SetId(SPCAT_VOICES, false)?;
        let voice = voices.EnumTokens(w!("Language=409"), PCWSTR::null())?.Item(voice)?;
        let memory = SHCreateMemStream(None).unwrap();
        let output: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)?;
        output.SetBaseStream(&memory, &WAVE_FORMAT, &format)?;
        let speaker: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        speaker.SetVoice(&voice)?;
        speaker.SetOutput(&output, false)?;
        speaker.SetRate(speed)?;
        speaker.Speak(&HSTRING::from(text), 0, None)?;

        let mut bytes = 0;
        memory.Seek(0, STREAM_SEEK_CUR, Some(&mut bytes))?;
        memory.Seek(0, STREAM_SEEK_SET, None)?;
        spoken.resize(bytes as usize / 2, 0i16);
        memory.Read(spoken.as_mut_ptr().cast(), bytes as u32, None).ok()?;
    }
    let mut sound: Vec<f32> =
        spoken.iter().flat_map(|s| [f32::from(*s) / 32768.0; 2]).collect();
    sound.resize(sound.len().next_multiple_of(BLOCK) + RATE * 2, 0.0);
    Ok(sound)
}

fn config(change: impl FnOnce(&mut AppConfig)) -> AppConfig {
    let mut config = AppConfig {
        voice_clip: true,
        toast_enabled: false,
        sounds: SoundSettings { style: SoundStyle::Off, ..Default::default() },
        ..AppConfig::default()
    };
    change(&mut config);
    config
}

/// A running voice command that reports when it heard something, or `None` if this PC can't.
fn listening() -> Option<(Arc<VoiceClip>, Receiver<Instant>)> {
    if let Err(e) = say(0, 0, COMMAND) {
        println!("SKIPPED: no English computer voice to test the voice command with ({e})");
        return None;
    }
    let voice = Arc::new(VoiceClip::default());
    let (tx, heard) = channel();
    voice.configure(&config(|_| {}), move || {
        let _ = tx.send(Instant::now());
    });
    std::thread::sleep(Duration::from_secs(1));
    if let Some(error) = voice.error() {
        println!("SKIPPED: {error}");
        return None;
    }
    Some((voice, heard))
}

/// Passes sound on faster than it was spoken. Waits whenever the listener is behind, as on a busy
/// PC or while the engine still loads, so none is dropped.
fn feed(voice: &VoiceClip, sound: &[f32]) {
    for (i, block) in sound.chunks(BLOCK).enumerate() {
        let started = Instant::now();
        while !voice.hear(block, 2) {
            assert!(started.elapsed() < Duration::from_secs(60), "the listener is stuck");
            std::thread::sleep(Duration::from_millis(5));
        }
        if i % 20 == 19 {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// How often the command was heard. Gives a slow PC time to hear it `expected` times, then
/// listens a moment longer for one too many.
fn count(heard: &Receiver<Instant>, expected: usize) -> usize {
    let limit = Duration::from_secs(20);
    let wanted = (0..expected).map_while(|_| heard.recv_timeout(limit).ok()).count();
    std::thread::sleep(Duration::from_millis(500));
    wanted + heard.try_iter().count()
}

#[test]
fn hears_the_command_once_and_ignores_other_talk() {
    let Some((voice, heard)) = listening() else {
        return;
    };
    // Not "little clip hat": in the middle of other words, some versions of Windows can't tell it
    // from the command. `measure` still includes it.
    let talk = "get back to the site and plant it. can you clip that. the metal door. \
                he is behind that wall, push now.";
    for speaker in 0..2 {
        let (Ok(talk), Ok(command)) = (say(speaker, 0, talk), say(speaker, 0, COMMAND)) else {
            continue;
        };
        feed(&voice, &talk);
        assert_eq!(count(&heard, 0), 0, "voice {speaker}, ordinary talk");
        feed(&voice, &command);
        assert_eq!(count(&heard, 1), 1, "voice {speaker}, the command");
        feed(&voice, &say(speaker, 0, "Nice shot! Metal, clip that").unwrap());
        assert_eq!(count(&heard, 1), 1, "voice {speaker}, straight after other words");
    }

    voice.configure(&config(|c| c.voice_clip = false), || {});
    feed(&voice, &say(0, 0, COMMAND).unwrap());
    assert_eq!(count(&heard, 0), 0, "turned off");
}

/// Plays a recording back at the speed a microphone would deliver it, then silence.
struct Spoken(std::vec::IntoIter<f32>);

impl AudioBackend for Spoken {
    fn sample_rate(&self) -> u32 {
        RATE as u32
    }
    fn channels(&self) -> u16 {
        2
    }
    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize {
        std::thread::sleep(Duration::from_millis(20));
        out.clear();
        out.extend(self.0.by_ref().take(BLOCK));
        out.resize(BLOCK, 0.0);
        out.len()
    }
}

#[test]
fn hears_nothing_while_the_push_to_talk_key_is_up() {
    let Some((voice, heard)) = listening() else {
        return;
    };
    // A key no keyboard here has, so nobody can be holding it.
    let talk = config(|c| {
        c.push_to_talk = true;
        c.push_to_talk_key = "F24".into();
    });
    let control = MicControl::new(&talk);
    let command = say(0, 0, COMMAND).unwrap();
    let blocks = command.len() / BLOCK;
    let sound = [command.clone(), command].concat().into_iter();
    let mut mic = GatedMic::new(Spoken(sound), Arc::clone(&control), Some(voice));
    let mut out = Vec::new();
    (0..blocks).for_each(|_| assert!(mic.read_samples_f32(&mut out) > 0));
    assert_eq!(count(&heard, 0), 0);

    control.configure(&config(|_| {}));
    (0..blocks).for_each(|_| assert!(mic.read_samples_f32(&mut out) > 0));
    assert_eq!(count(&heard, 1), 1);
}

#[test]
fn never_holds_up_the_thread_recording_the_microphone() {
    let voice = VoiceClip::default();
    voice.configure(&config(|_| {}), || {});
    // An hour, far more than the engine keeps up with. The rest has to be dropped.
    let started = Instant::now();
    let block = vec![0.1; BLOCK];
    (0..3600 * 50).for_each(|_| _ = voice.hear(&block, 2));
    let each = started.elapsed() / (3600 * 50);
    assert!(each < Duration::from_millis(1), "took {each:?} per 20 ms of sound");
}

struct Video;

impl CaptureBackend for Video {
    fn width(&self) -> u32 {
        160
    }
    fn height(&self) -> u32 {
        90
    }
    fn fps(&self) -> u32 {
        30
    }
    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool {
        std::thread::sleep(Duration::from_millis(30));
        out.resize(160 * 90 * 4, 90);
        true
    }
}

/// From speech to a clip on disk, through a replay that was already running when the command was
/// turned on. Only the recorder's `main` is missing.
#[test]
fn saying_it_saves_one_clip_without_restarting_the_replay() {
    let Ok(command) = say(0, 0, COMMAND) else {
        println!("SKIPPED: no English computer voice to test the voice command with");
        return;
    };
    // Silence while the replay fills up and the engine loads.
    let sound = [vec![0.0; RATE * 2 * 4], command].concat();
    let dir = tempfile::tempdir().unwrap();
    let started = Arc::new(AtomicUsize::new(0));
    let captures = Arc::clone(&started);
    let mut engine = Engine::with_capture(
        config(|c| c.clips_dir = dir.path().to_path_buf()),
        CaptureStatus::default(),
        Some(discover_ffmpeg().expect("ffmpeg.exe required")),
        Box::new(|_, _| {
            Resolution::Ready(ResolvedSource {
                target: CaptureTarget::Window(1),
                label: "Game window".into(),
                game: Some("Game".into()),
            })
        }),
        Box::new(move |engine, _, _| {
            captures.fetch_add(1, Ordering::SeqCst);
            let mic = Spoken(sound.clone().into_iter());
            let voice = Some(Arc::clone(&engine.voice_clip));
            let mic = GatedMic::new(mic, Arc::clone(&engine.mic), voice);
            let session = CaptureSession::start(
                engine.ffmpeg.as_ref().unwrap(),
                Box::new(Video),
                vec![(TrackKind::Mic, Box::new(mic))],
                EncoderKind::CpuX264,
                ResolutionPreset::Native,
                800,
            )
            .map_err(|e| e.to_string())?;
            Ok((session, SourceSize::default()))
        }),
    );
    engine.start_replay();
    let (tx, heard) = channel();
    engine.voice_clip.configure(&engine.config, move || {
        let _ = tx.send(());
    });

    let result = heard.recv_timeout(Duration::from_secs(20));
    if let Some(error) = engine.current_status().voice_clip_error {
        println!("SKIPPED: {error}");
        return;
    }
    result.expect("the command wasn't heard");
    let clip = engine.begin_save(None).unwrap().run().unwrap();
    let probe = probe_media(&discover_ffmpeg().unwrap(), &clip.file_path).unwrap();
    assert!(probe.duration_secs > 3.0, "holds what came before it: {probe:?}");
    assert!(heard.recv_timeout(Duration::from_secs(2)).is_err(), "heard twice");
    assert_eq!(started.load(Ordering::SeqCst), 1, "the replay was restarted");
    engine.stop_replay();
}

const ORDINARY: [&str; 50] = [
    "clip that",
    "the metal door",
    "get back to the site and plant it",
    "little clip hat",
    "there are three of them in the lobby",
    "I'm low, can you heal me",
    "reload before you go in",
    "that was a lucky shot",
    "he's camping behind the crates",
    "let's meet at the big tree",
    "my game froze again",
    "are you coming or not",
    "I found a secret room",
    "swap to the pistol, it's faster",
    "she got him in the head",
    "wait until the timer runs out",
    "we should talk about that later",
    "the enemy team is really good",
    "put it back where you found it",
    "I almost had it",
    "come back, you forgot the key",
    "somebody left a rocket launcher here",
    "watch your step on the ice",
    "is the server down",
    "I'll be there in five minutes",
    "we need metal for the wall",
    "don't sell that yet",
    "they broke the window upstairs",
    "nobody expected that ending",
    "can you repeat that please",
    "it's on the other side of the river",
    "my battery is about to die",
    "take that off, it looks silly",
    "he deserves a prize for that",
    "close the hatch behind you",
    "one more hit and he's done",
    "I'm going to get some food",
    "the final circle is tiny",
    "that car is about to explode",
    "you can skip that bit",
    "he slipped off the edge",
    "I don't have enough gold",
    "hold the button to pick it up",
    "send the healer in first",
    "they changed the whole map",
    "turn around, turn around",
    "that's not how it works",
    "just one kill left to win",
    "let me finish this quest",
    "good game, see you tomorrow",
];

/// Speech over something like a game: a low rumble, hiss, and three shots a second. The speech is
/// `ratio` times as strong.
fn add_noise(sound: &mut [f32], ratio: f32) {
    let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
    let (mut seed, mut rumble, mut shot) = (7u64, 0.0f32, 0.0f32);
    let noise: Vec<f32> = (0..sound.len() / 2)
        .map(|i| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let hiss = (seed >> 33) as f32 / (1u64 << 30) as f32 - 1.0;
            rumble += 0.05 * (hiss - rumble);
            shot = if i % (RATE / 3) == 0 { 1.0 } else { shot * 0.9997 };
            rumble * 1.5 + hiss * shot * 0.6 + hiss * 0.1
        })
        .collect();
    // Without the silence that `say` adds.
    let level = rms(&sound[..sound.len() - RATE * 2]) / rms(&noise) / ratio;
    for (frame, n) in sound.chunks_exact_mut(2).zip(noise) {
        frame.iter_mut().for_each(|s| *s = (*s + n * level).clamp(-1.0, 1.0));
    }
}

/// For choosing `DECOYS` and `MIN_AFTER_TALK`:
/// `cargo test -p metal-daemon --test voice_clip_tests -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, takes two minutes"]
fn measure() {
    let alone = ["Metal, clip that", "Metal clip that", "Metal... clip that", "Metal, clip that!"];
    let after_talk = [
        "Oh my god, metal, clip that",
        "Nice shot! Metal, clip that",
        "wow metal clip that",
        "did you see that? Metal, clip that",
    ];
    let levels =
        [("quiet", None), ("noise 10 dB below", Some(3.16)), ("noise 5 dB below", Some(1.78))];
    for (name, ratio) in levels {
        let runs: Vec<_> = (0..2)
            .flat_map(|voice| [-2, 0, 3].map(|speed| (voice, speed)))
            .map(|(speaker, speed)| {
                std::thread::spawn(move || {
                    let (voice, heard) = listening().expect("speech recognition and voices");
                    let hits = |text: &str| {
                        let mut sound = say(speaker, speed, text).unwrap();
                        if let Some(ratio) = ratio {
                            add_noise(&mut sound, ratio);
                        }
                        feed(&voice, &sound);
                        std::thread::sleep(Duration::from_millis(100));
                        heard.try_iter().count()
                    };
                    // Before and after the talk: the engine hears better once it knows a voice.
                    let caught = || {
                        [alone, after_talk].map(|c| c.iter().filter(|c| hits(c) == 1).count())
                    };
                    let before = caught();
                    let wrong: Vec<_> = ORDINARY.into_iter().filter(|o| hits(o) > 0).collect();
                    let after = caught();
                    // Without pauses there's more to mistake for the command.
                    let nonstop: usize =
                        ORDINARY.chunks(5).map(|five| hits(&five.join(". "))).sum();
                    (speaker, speed, [before[0] + after[0], before[1] + after[1]], wrong, nonstop)
                })
            })
            .collect();
        for run in runs {
            let (speaker, speed, caught, wrong, nonstop) = run.join().unwrap();
            println!(
                "{name}, voice {speaker}, speed {speed}: heard {} of 8 alone, {} of 8 after talk, \
                 false alarms {} of {} {wrong:?}, and {nonstop} when spoken in groups of five",
                caught[0],
                caught[1],
                wrong.len(),
                ORDINARY.len(),
            );
        }
    }

    let (voice, heard) = listening().unwrap();
    let mic = |seconds: f32, text: Option<&str>| {
        let mut sound = text.map_or(Vec::new(), |t| say(0, 0, t).unwrap());
        let end = sound.iter().rposition(|s| s.abs() > 0.01).unwrap_or(0);
        sound.resize((seconds * RATE as f32) as usize * 2, 0.0);
        let before = cpu_time();
        let started = Instant::now();
        for (i, block) in sound.chunks(BLOCK).enumerate() {
            let due = Duration::from_millis(20) * (i as u32 + 1);
            std::thread::sleep(due.saturating_sub(started.elapsed()));
            voice.hear(block, 2);
        }
        let spent = (cpu_time() - before).as_secs_f64() / started.elapsed().as_secs_f64();
        let said = started + Duration::from_secs_f64(end as f64 / 2.0 / RATE as f64);
        (spent * 100.0, heard.try_iter().map(|at| at - said).collect::<Vec<_>>())
    };
    let talk = ORDINARY[4..12].join(". ");
    println!("CPU in silence: {:.2}% of one core", mic(10.0, None).0);
    println!("CPU during speech: {:.2}% of one core", mic(15.0, Some(&talk)).0);
    for _ in 0..4 {
        mic(1.0, None);
        println!("From the end of the command to hearing it: {:?}", mic(3.0, Some(COMMAND)).1);
    }
}

/// Processor time used by this whole process so far.
fn cpu_time() -> Duration {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user)
            .unwrap();
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

fn scale_clip(sound: &[f32], gain: f32, dc: f32) -> Vec<f32> {
    sound.iter().map(|&s| (s * gain + dc).clamp(-1.0, 1.0)).collect()
}

#[test]
fn hears_shouted_quiet_and_clipped_commands_without_false_alarms() {
    let Some((voice, heard)) = listening() else {
        return;
    };
    let base = say(0, 0, COMMAND).unwrap();

    // Cases that previously failed because SAPI hit SPINTERFERENCE_TOOLOUD, couldn't hear quiet
    // mics, or let decoys ("little clip that", "* clip that") steal the real command.
    let mut left_only = scale_clip(&base, 0.10, 0.0);
    for frame in left_only.chunks_exact_mut(2) {
        frame[1] = 0.0;
    }
    let mut inverted = base.clone();
    for frame in inverted.chunks_exact_mut(2) {
        frame[1] = -frame[0];
    }
    let mut noisy = base.clone();
    add_noise(&mut noisy, 1.78);

    let mut cases = vec![
        ("fast (+3)".to_string(), say(0, 3, COMMAND).unwrap()),
        ("shouted 4x clipped".to_string(), scale_clip(&base, 4.0, 0.0)),
        ("shouted 8x clipped".to_string(), scale_clip(&base, 8.0, 0.0)),
        ("DC offset + 2x".to_string(), scale_clip(&base, 2.0, 0.25)),
        ("quiet -34 dB".to_string(), scale_clip(&base, 0.02, 0.0)),
        ("left-only stereo -20 dB".to_string(), left_only),
        ("inverted-phase stereo".to_string(), inverted),
        ("5 dB noise".to_string(), noisy),
    ];
    for speaker in 0..2 {
        if let Ok(after) = say(speaker, 0, "Oh my god, metal, clip that") {
            cases.push((
                format!("shouted after talk (voice {speaker}, 4x)"),
                scale_clip(&after, 4.0, 0.0),
            ));
        }
        if let Ok(fast_after) = say(speaker, 2, "Nice shot! Metal, clip that") {
            cases.push((
                format!("fast shouted after talk (voice {speaker}, 4x)"),
                scale_clip(&fast_after, 4.0, 0.0),
            ));
        }
    }

    for (label, sample) in cases {
        feed(&voice, &sample);
        assert_eq!(count(&heard, 1), 1, "should hear: {label}");
    }

    // Shouted near-misses must still not false-trigger.
    for phrase in ["clip that", "bro clip that", "little clip hat", "the metal door"] {
        let loud = scale_clip(&say(0, 2, phrase).unwrap(), 6.0, 0.0);
        feed(&voice, &loud);
        assert_eq!(count(&heard, 0), 0, "shouted false alarm on: {phrase}");
    }
}

#[test]
fn hears_the_command_even_when_a_strict_noise_gate_is_on() {
    let Some((voice, heard)) = listening() else {
        return;
    };
    let gated = config(|c| {
        c.noise_gate = true;
        c.noise_gate_db = -20;
    });
    let control = MicControl::new(&gated);
    let quiet = scale_clip(&say(0, 0, COMMAND).unwrap(), 0.05, 0.0); // ~ -26 dB, below -20 dB gate
    let blocks = quiet.len() / BLOCK;
    let mut mic = GatedMic::new(Spoken(quiet.into_iter()), Arc::clone(&control), Some(voice));
    let mut out = Vec::new();
    let mut recorded_peak = 0.0f32;
    for _ in 0..blocks {
        assert!(mic.read_samples_f32(&mut out) > 0);
        for &s in &out {
            recorded_peak = recorded_peak.max(s.abs());
        }
    }
    assert!(recorded_peak < 0.001, "recorded mic track should stay gated");
    assert_eq!(count(&heard, 1), 1, "voice command should still hear through the noise gate");
}

/// Realistic continuous room noise (normalized to `target_peak_db` like a live Fifine USB mic)
/// with optional periodic 5 ms mouse/keyboard clicks at -30 dB.
fn room_noise_with_clicks(seconds: f32, target_peak_db: f32, with_clicks: bool, seed_init: u64) -> Vec<f32> {
    let frames = (seconds * RATE as f32) as usize;
    let mut seed = seed_init;
    let mut pink = 0.0f32;
    let mut raw = Vec::with_capacity(frames);
    let mut max_abs = 1e-6f32;
    for i in 0..frames {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let w = (seed >> 33) as f32 / (1u64 << 30) as f32 - 1.0;
        pink = 0.90 * pink + 0.10 * w;
        let fan = (i as f32 * 180.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.08;
        let s = pink * 1.5 + w * 0.35 + fan;
        max_abs = max_abs.max(s.abs());
        raw.push(s);
    }
    let scale = 10f32.powf(target_peak_db / 20.0) / max_abs;
    let mut out = Vec::with_capacity(frames * 2);
    for (i, &r) in raw.iter().enumerate() {
        let mut s = r * scale;
        if with_clicks && (i % (RATE * 2) < 240) {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let w = (seed >> 33) as f32 / (1u64 << 30) as f32 - 1.0;
            let env = 1.0 - (i % (RATE * 2)) as f32 / 240.0;
            s += w * env * 0.03;
        }
        out.push(s);
        out.push(s);
    }
    out
}

fn mix_at(base: &[f32], offset_secs: f32, overlay: &[f32], gain: f32) -> Vec<f32> {
    let mut out = base.to_vec();
    let offset = (offset_secs * RATE as f32) as usize * 2;
    for (i, &s) in overlay.iter().enumerate() {
        if offset + i < out.len() {
            out[offset + i] = (out[offset + i] + s * gain).clamp(-1.0, 1.0);
        }
    }
    out
}

#[test]
fn hears_command_after_continuous_room_noise_and_clicks() {
    let Some((voice, heard)) = listening() else {
        return;
    };
    let cmd = say(0, 0, COMMAND).unwrap();
    let talk = say(0, 0, "he's camping behind the crates, reload before you go in").unwrap();

    // Regression for live mic bug: previously AudioConditioner latched 25x-28x gain on -52 dB room
    // noise + periodic clicks, tripping SAPI's VAD and dropping real -10 dB / -20 dB commands.
    for &(label, noise_db, speech_gain) in &[
        ("-55 dB room + clicks + -10 dB speech", -55.0_f32, 0.316_f32),
        ("-52 dB room + clicks + -10 dB speech", -52.0, 0.316),
        ("-48 dB room + clicks + -10 dB speech", -48.0, 0.316),
        ("-52 dB room + clicks + -20 dB speech", -52.0, 0.10),
    ] {
        let base = room_noise_with_clicks(14.0, noise_db, true, 101);
        let with_talk = mix_at(&base, 3.0, &talk, speech_gain);
        let with_cmd = mix_at(&with_talk, 10.0, &cmd, speech_gain);
        feed(&voice, &with_cmd);
        assert_eq!(count(&heard, 1), 1, "should hear over continuous noise: {label}");
    }

    // Real-time 20 ms paced stream over -52 dB room noise + clicks (exact live daemon cadence).
    let rt_base = room_noise_with_clicks(7.0, -52.0, true, 303);
    let rt_audio = mix_at(&rt_base, 3.5, &cmd, 0.316);
    let started = Instant::now();
    for (i, block) in rt_audio.chunks(BLOCK).enumerate() {
        let due = Duration::from_millis(20) * (i as u32 + 1);
        std::thread::sleep(due.saturating_sub(started.elapsed()));
        voice.hear(block, 2);
    }
    assert_eq!(count(&heard, 1), 1, "should hear in real-time paced room noise + clicks");
}

#[test]
fn hears_natural_and_accented_variants_with_zero_false_alarms() {
    let Some((voice, heard)) = listening() else {
        return;
    };
    let noise_bg = |speech: &[f32], gain: f32| {
        let dur = speech.len() as f32 / (2.0 * RATE as f32) + 3.0;
        let base = room_noise_with_clicks(dur, -52.0, true, 202);
        mix_at(&base, 1.5, speech, gain)
    };

    for phrase in [
        "Metal, clip that",
        "Metal, clip it",
        "Metal, clip dat",
        "Metal, clip dot",
        "Oh my god, metal, clip it",
        "Nice shot, metal, clip dot",
    ] {
        let spoken = say(0, 0, phrase).unwrap();
        feed(&voice, &noise_bg(&spoken, 0.316));
        assert_eq!(count(&heard, 1), 1, "should hear variant: {phrase}");
    }

    // Explicit 450 ms pause between "Metal" and "clip that" over continuous room noise.
    // Trim TTS leading/trailing silence so the gap between words is genuinely 450 ms.
    let trim_silence = |samples: &[f32]| -> Vec<f32> {
        let first = samples.iter().position(|s| s.abs() > 0.002).unwrap_or(0) & !1;
        let last = samples
            .iter()
            .rposition(|s| s.abs() > 0.002)
            .map_or(0, |i| (i + 2).min(samples.len()) & !1);
        if first < last {
            samples[first..last].to_vec()
        } else {
            Vec::new()
        }
    };
    let mut paused = trim_silence(&say(0, 0, "Metal").unwrap());
    paused.resize(paused.len() + RATE * 450 / 1000 * 2, 0.0);
    paused.extend_from_slice(&trim_silence(&say(0, 0, "clip that").unwrap()));
    paused.resize(paused.len() + RATE * 2, 0.0);
    feed(&voice, &noise_bg(&paused, 0.316));
    assert_eq!(count(&heard, 1), 1, "should hear command with pause after Metal");

    // Near-miss negatives (including "a metal clip" and "clip it"/"clip dot") must never trigger
    // across either installed English voice (voice ordering differs between Win 11 and Server 2025).
    for speaker in 0..2 {
        if say(speaker, 2, "clip that").is_err() {
            continue;
        }
        for phrase in [
            "clip that",
            "clip it",
            "clip dot",
            "click that",
            "a metal clip",
            "the metal clip",
            "bro clip that",
            "bro clip it",
            "little clip hat",
            "the metal door",
            "metal hit that",
            "we need metal for the wall",
        ] {
            for gain in [0.316_f32, 6.0] {
                let spoken = say(speaker, 2, phrase).unwrap();
                feed(&voice, &noise_bg(&spoken, gain));
                assert_eq!(
                    count(&heard, 0),
                    0,
                    "false alarm on voice {speaker} '{phrase}' at gain {gain}"
                );
            }
        }
    }
}

#[test]
fn a_taught_voice_is_used_as_soon_as_it_is_saved() {
    use metal_core::voice_match::{print_path, Lesson, Teacher};
    let Ok(_) = say(0, 0, COMMAND) else {
        println!("SKIPPED: no English computer voice");
        return;
    };
    let mut teacher = Teacher::default();
    for (speed, text) in
        [(0, COMMAND), (1, COMMAND), (-2, COMMAND), (2, "Metal clip that"), (0, "Metal clip that!")]
    {
        teacher.hear(&say(0, speed, text).unwrap(), 2);
    }
    for sentence in ORDINARY {
        teacher.hear(&say(0, 0, sentence).unwrap(), 2);
    }
    assert_eq!(teacher.lesson(), Lesson::Done);

    let dir = tempfile::tempdir().unwrap();
    let path = print_path(&dir.path().join("config.toml"));
    let voice = Arc::new(VoiceClip::default());
    voice.set_print_path(path.clone());
    let (tx, heard) = channel();
    let start = || {
        let tx = tx.clone();
        voice.configure(&config(|_| {}), move || {
            let _ = tx.send(Instant::now());
        });
    };
    start();
    teacher.take().unwrap().save(&path).unwrap();
    assert!(voice.needs_restart(), "a voice was taught");
    start();
    assert!(!voice.needs_restart());

    for text in [COMMAND, "Nice shot! Metal, clip that", "oh my god, metal, clip that"] {
        for speed in [-1, 0, 2] {
            feed(&voice, &say(0, speed, text).unwrap());
            assert_eq!(count(&heard, 1), 1, "{text} at speed {speed}");
        }
    }
    let close = ["better get that", "bro clip that", "a metal clip", "the metal door", "let me get that"];
    for texts in [&ORDINARY[..], &close] {
        for text in texts {
            feed(&voice, &say(0, 1, text).unwrap());
        }
        assert_eq!(count(&heard, 0), 0, "one of {texts:?}");
    }

    std::fs::remove_file(&path).unwrap();
    assert!(voice.needs_restart(), "back to Windows' speech recognition");
}
