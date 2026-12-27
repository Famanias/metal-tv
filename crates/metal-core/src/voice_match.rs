//! Recognizes one phrase in one person's voice, by comparing its sound with recordings of them
//! saying it. It knows nothing about words, so any accent or language works.
//!
//! Speech is turned into what the mouth is doing 50 times a second (mel cepstra), and two pieces
//! are compared with some stretching allowed, because nobody says a thing twice at the same speed
//! (dynamic time warping).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const RATE: usize = 16_000;
/// 25 ms of sound every 20 ms.
const FRAME: usize = 400;
const HOP: usize = 320;
const FFT: usize = 512;
const BANDS: usize = 26;
const CEPSTRA: usize = 13;
const SIZE: usize = CEPSTRA * 2;
type Features = [f32; SIZE];

/// Frames per second.
const FPS: usize = RATE / HOP;
/// Shortest and longest the phrase may be, in frames.
const LENGTHS: std::ops::RangeInclusive<usize> = FPS * 2 / 5..=FPS * 3;
/// Sound counts as speech when it's this much louder than the room, which is taken to be at least
/// this loud (about -66 dB).
const ABOVE_ROOM: f32 = 3.0;
const QUIETEST: f32 = 0.0005;
/// Silence that ends the phrase.
const GAP: usize = FPS * 7 / 10;
/// Silence that's kept: what's in a "p" or "t". The rest of a pause is left out, so it doesn't
/// matter how long someone waits after the first word.
const KEPT: usize = 4;
/// How much faster or slower than a recording it may be said.
const SPEEDS: [f32; 5] = [0.75, 0.87, 1.0, 1.15, 1.32];

/// Someone's way of saying the phrase. Holds no sound that could be played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePrint {
    examples: Vec<Vec<Vec<f32>>>,
    /// Greatest difference from the examples that still counts as the phrase.
    limit: f32,
}

/// 48 kHz sound as 16 kHz mono frames with their loudness.
#[derive(Default)]
struct Framer {
    third: Vec<f32>,
    samples: VecDeque<f32>,
    hiss: u32,
}

impl Framer {
    fn push(&mut self, sound: &[f32], channels: usize, mut frame: impl FnMut(Features, f32)) {
        for s in sound.chunks_exact(channels.max(1)) {
            let mono = s.iter().filter(|s| s.is_finite()).sum::<f32>() / s.len() as f32;
            self.third.push(mono);
            if self.third.len() == 3 {
                self.samples.push_back(self.third.drain(..).sum::<f32>() / 3.0);
            }
        }
        while self.samples.len() >= FRAME {
            let mut now = [0.0; FRAME];
            for (to, from) in now.iter_mut().zip(&self.samples) {
                *to = *from;
            }
            let loudness = (now.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            // Exact zeros, as noise removal leaves between words, would look like a sound.
            for s in &mut now {
                self.hiss = self.hiss.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *s += (self.hiss as i32 >> 16) as f32 / 32_768.0 * 0.001;
            }
            let mut out = [0.0; SIZE];
            out[..CEPSTRA].copy_from_slice(&cepstra(&now));
            frame(out, loudness);
            self.samples.drain(..HOP);
        }
    }
}

struct Tables {
    window: Vec<f32>,
    /// First bin and weights of each band.
    bands: Vec<(usize, Vec<f32>)>,
    cosines: Vec<[f32; BANDS]>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mel = |hz: f32| 2595.0 * (1.0 + hz / 700.0).log10();
        let (low, high) = (mel(100.0), mel(7600.0));
        let edge = |i: usize| {
            let hz = 700.0 * (10f32.powf((low + (high - low) * i as f32 / 27.0) / 2595.0) - 1.0);
            hz * FFT as f32 / RATE as f32
        };
        let bands = (0..BANDS)
            .map(|b| {
                let (left, mid, right) = (edge(b), edge(b + 1), edge(b + 2));
                let first = left.ceil() as usize;
                let weights = (first..=right as usize)
                    .map(|k| {
                        let k = k as f32;
                        ((k - left) / (mid - left)).min((right - k) / (right - mid)).max(0.0)
                    })
                    .collect();
                (first, weights)
            })
            .collect();
        Tables {
            window: (0..FRAME)
                .map(|i| 0.54 - 0.46 * (2.0 * PI * i as f32 / (FRAME - 1) as f32).cos())
                .collect(),
            bands,
            // From 1: the 0th is only loudness.
            cosines: (1..=CEPSTRA)
                .map(|c| {
                    std::array::from_fn(|b| {
                        (PI * c as f32 * (b as f32 + 0.5) / BANDS as f32).cos()
                    })
                })
                .collect(),
        }
    })
}

fn cepstra(frame: &[f32; FRAME]) -> [f32; CEPSTRA] {
    let t = tables();
    let (mut re, mut im) = ([0.0f32; FFT], [0.0f32; FFT]);
    let mut before = frame[0];
    for i in 0..FRAME {
        re[i] = (frame[i] - 0.97 * before) * t.window[i];
        before = frame[i];
    }
    fft(&mut re, &mut im);
    let logs: [f32; BANDS] = std::array::from_fn(|b| {
        let (first, weights) = &t.bands[b];
        let power = |k: usize| re[k] * re[k] + im[k] * im[k];
        let sum: f32 = weights.iter().enumerate().map(|(i, w)| w * power(first + i)).sum();
        (sum + 1e-6).ln()
    });
    std::array::from_fn(|c| t.cosines[c].iter().zip(&logs).map(|(a, b)| a * b).sum())
}

fn fft(re: &mut [f32; FFT], im: &mut [f32; FFT]) {
    let bits = FFT.trailing_zeros();
    for i in 0..FFT {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= FFT {
        let half = len / 2;
        for k in 0..half {
            let (sin, cos) = (-2.0 * PI * k as f32 / len as f32).sin_cos();
            for i in (k..FFT).step_by(len) {
                let j = i + half;
                let (r, m) = (re[j] * cos - im[j] * sin, re[j] * sin + im[j] * cos);
                (re[j], im[j]) = (re[i] - r, im[i] - m);
                (re[i], im[i]) = (re[i] + r, im[i] + m);
            }
        }
        len *= 2;
    }
}

/// Fills in how each sound is changing, and takes out what's the same all the way through: the
/// microphone, the room and the pitch of the voice.
fn finish(mut piece: Vec<Features>) -> Vec<Features> {
    let last = piece.len() - 1;
    for i in 0..piece.len() {
        for c in 0..CEPSTRA {
            let change = piece[(i + 1).min(last)][c] - piece[i.saturating_sub(1)][c];
            piece[i][CEPSTRA + c] = change;
        }
    }
    let count = piece.len() as f32;
    for c in 0..SIZE {
        let mean = piece.iter().map(|f| f[c]).sum::<f32>() / count;
        let spread = (piece.iter().map(|f| (f[c] - mean).powi(2)).sum::<f32>() / count).sqrt();
        piece.iter_mut().for_each(|f| f[c] = (f[c] - mean) / (spread + 1e-6));
    }
    // To length 1, so comparing two is one multiplication per number.
    for f in &mut piece {
        let length = f.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-9;
        f.iter_mut().for_each(|v| *v /= length);
    }
    piece
}

/// How different two finished pieces are: 0 is the same, 1 is unrelated. Half of it is the part of
/// `b` that fits worst, or "metal, look at that" would pass because of how well its ends fit.
fn difference(a: &[Features], b: &[Features]) -> f32 {
    const PARTS: usize = 4;
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return f32::INFINITY;
    }
    let slack = m / 4 + 1;
    // The cost so far, and how it's spread over the parts, for the best way to each point.
    #[derive(Clone, Copy)]
    struct Way {
        cost: f32,
        parts: [(f32, f32); PARTS],
    }
    let blocked = Way { cost: f32::INFINITY, parts: [(0.0, 0.0); PARTS] };
    let mut above = vec![blocked; m + 1];
    above[0].cost = 0.0;
    for i in 1..=n {
        let mut row = vec![blocked; m + 1];
        let mid = i * m / n;
        for j in mid.saturating_sub(slack).max(1)..=(mid + slack).min(m) {
            let alike: f32 = a[i - 1].iter().zip(&b[j - 1]).map(|(x, y)| x * y).sum();
            let cost = 1.0 - alike;
            // A straight step covers both pieces, so it counts double.
            let steps = [(above[j - 1], 2.0), (above[j], 1.0), (row[j - 1], 1.0)];
            let total = |(way, weight): &(Way, f32)| way.cost + weight * cost;
            let (mut way, weight) =
                steps.into_iter().min_by(|x, y| total(x).total_cmp(&total(y))).unwrap_or(steps[0]);
            way.cost += weight * cost;
            let part = &mut way.parts[(j - 1) * PARTS / m];
            *part = (part.0 + weight * cost, part.1 + weight);
            row[j] = way;
        }
        above = row;
    }
    let way = above[m];
    let worst = way.parts.iter().map(|p| p.0 / p.1.max(1.0)).fold(0.0, f32::max);
    (way.cost / (n + m) as f32 + worst) / 2.0
}

/// Speech without its longer pauses.
struct Speech {
    frames: Vec<Features>,
    silent: usize,
    /// Loudness of the room.
    room: f32,
}

impl Default for Speech {
    fn default() -> Self {
        Self { frames: Vec::new(), silent: 0, room: QUIETEST }
    }
}

impl Speech {
    /// Returns a stretch of speech that has just ended.
    fn push(&mut self, frame: Features, loudness: f32) -> Option<Vec<Features>> {
        // Down at once, up slowly: talk hardly raises it, a fan that's turned on does.
        self.room = loudness.min(self.room * 1.01).max(QUIETEST);
        if loudness > self.room * ABOVE_ROOM {
            self.silent = 0;
            self.frames.push(frame);
            return None;
        }
        self.silent += 1;
        if self.silent <= KEPT && !self.frames.is_empty() {
            self.frames.push(frame);
        }
        if self.silent < GAP || self.frames.is_empty() {
            return None;
        }
        let mut ended = std::mem::take(&mut self.frames);
        // Fewer when the listener threw out old frames meanwhile.
        ended.truncate(ended.len().saturating_sub(KEPT));
        Some(ended)
    }
}

/// Anything this different isn't the phrase, however it was learned.
const MAX_LIMIT: f32 = 0.5;
/// Nobody says it the same way in a game as while teaching it, so the limit is at least this.
const MIN_LIMIT: f32 = 0.36;

/// Beside the settings. The app writes it, and the recorder notices.
pub fn print_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name("voice.json")
}

impl VoicePrint {
    /// `None` when nothing was taught.
    pub fn load(path: &Path) -> std::io::Result<Option<Self>> {
        match std::fs::read(path) {
            Ok(json) => Ok(Some(serde_json::from_slice(&json)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let new = path.with_extension("json.tmp");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(new, path)
    }
}

/// What the person has to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lesson {
    /// Say the phrase. This many were heard so far.
    Phrase(usize),
    /// Talk about anything else. This many seconds of it are still needed.
    OtherTalk(usize),
    Done,
    /// The other talk sounds too much like the phrase, or the phrase was different every time.
    Failed,
}

/// Learns the phrase while someone says it a few times, and then talks about something else.
#[derive(Default)]
pub struct Teacher {
    framer: Framer,
    speech: Speech,
    phrases: Vec<Vec<Features>>,
    /// Phrases that weren't like the others.
    rejected: usize,
    talk: Vec<(Features, f32)>,
    /// Frames of the talk that had speech in them.
    talked: usize,
    result: Option<Option<VoicePrint>>,
}

impl Teacher {
    pub const PHRASES: usize = 5;
    const TALK: usize = FPS * 10;

    /// Takes the next sound from the microphone.
    pub fn hear(&mut self, sound: &[f32], channels: usize) {
        let mut new = Vec::new();
        self.framer.push(sound, channels, |f, loudness| new.push((f, loudness)));
        for (frame, loudness) in new {
            if self.result.is_some() {
                return;
            }
            let before = self.speech.frames.len();
            let phrase = self.speech.push(frame, loudness);
            if self.phrases.len() < Self::PHRASES {
                if let Some(phrase) = phrase.filter(|p| LENGTHS.contains(&p.len())) {
                    self.phrases.push(finish(phrase));
                    if self.phrases.len() == Self::PHRASES {
                        self.drop_the_odd_one();
                    }
                }
                continue;
            }
            self.talk.push((frame, loudness));
            self.talked += usize::from(self.speech.frames.len() > before);
            if self.talked >= Self::TALK {
                self.result = Some(self.learn());
            }
        }
    }

    pub fn lesson(&self) -> Lesson {
        match &self.result {
            Some(Some(_)) => Lesson::Done,
            Some(None) => Lesson::Failed,
            None if self.phrases.len() < Self::PHRASES => Lesson::Phrase(self.phrases.len()),
            None => Lesson::OtherTalk((Self::TALK - self.talked).div_ceil(FPS)),
        }
    }

    pub fn take(&mut self) -> Option<VoicePrint> {
        self.result.take().flatten()
    }

    /// How far each phrase is from the one most like it.
    fn nearest(&self) -> Vec<f32> {
        let to_others = |i: usize| {
            let others = self.phrases.iter().enumerate().filter(move |(j, _)| *j != i);
            others.map(move |(_, other)| difference(other, &self.phrases[i]))
        };
        (0..self.phrases.len()).map(|i| to_others(i).fold(f32::INFINITY, f32::min)).collect()
    }

    /// A cough or a slip of the tongue is asked for again.
    fn drop_the_odd_one(&mut self) {
        let odd = self.nearest().into_iter().enumerate().max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = odd.filter(|(_, d)| *d > MAX_LIMIT) {
            self.phrases.remove(i);
            self.rejected += 1;
            if self.rejected > Self::PHRASES {
                self.result = Some(None);
            }
        }
    }

    fn learn(&self) -> Option<VoicePrint> {
        let furthest = self.nearest().into_iter().fold(0.0, f32::max);
        let print = |limit| VoicePrint {
            examples: self.phrases.iter().map(|e| e.iter().map(|f| f.to_vec()).collect()).collect(),
            limit,
        };
        let mut other = Listener::new(&print(0.0));
        self.talk.iter().for_each(|f| {
            other.next(*f);
        });
        // A false alarm is worse than having to say it again.
        let limit = (furthest * 1.1).clamp(MIN_LIMIT, MAX_LIMIT).min(other.closest * 0.93);
        (limit > furthest * 0.8).then(|| print(limit))
    }
}

/// Listens to a microphone for the phrase.
pub struct Listener {
    examples: Vec<Vec<Features>>,
    limit: f32,
    framer: Framer,
    speech: Speech,
    longest: usize,
    /// Frames until it listens again, so one phrase counts once.
    pause: usize,
    count: usize,
    /// Least difference so far.
    closest: f32,
}

impl Listener {
    pub fn new(print: &VoicePrint) -> Self {
        let examples: Vec<Vec<Features>> = print
            .examples
            .iter()
            .map(|e| e.iter().filter_map(|f| f.as_slice().try_into().ok()).collect())
            .filter(|e: &Vec<Features>| LENGTHS.contains(&e.len()))
            .collect();
        let longest = examples.iter().map(Vec::len).max().unwrap_or(0);
        Self {
            examples,
            limit: print.limit,
            framer: Framer::default(),
            speech: Speech::default(),
            longest: (longest as f32 * SPEEDS[SPEEDS.len() - 1]) as usize + 1,
            pause: 0,
            count: 0,
            closest: f32::INFINITY,
        }
    }

    /// Takes the next sound from the microphone. Returns how often the phrase was in it.
    pub fn hear(&mut self, sound: &[f32], channels: usize) -> usize {
        let mut new = Vec::new();
        self.framer.push(sound, channels, |f, loudness| new.push((f, loudness)));
        new.into_iter().filter(|f| self.next(*f)).count()
    }

    fn next(&mut self, frame: (Features, f32)) -> bool {
        self.speech.push(frame.0, frame.1);
        let kept = self.speech.frames.len();
        if kept > self.longest * 2 {
            self.speech.frames.drain(..kept - self.longest);
        }
        self.count += 1;
        self.pause = self.pause.saturating_sub(1);
        if self.examples.is_empty() || self.pause > 0 || self.count % 2 != 0 || self.speech.silent > KEPT {
            return false;
        }
        let heard = &self.speech.frames[..self.speech.frames.len().saturating_sub(self.speech.silent)];
        let mut best = f32::INFINITY;
        for example in &self.examples {
            for speed in SPEEDS {
                let len = (example.len() as f32 * speed) as usize;
                let Some(from) = heard.len().checked_sub(len) else { continue };
                best = best.min(difference(&finish(heard[from..].to_vec()), example));
            }
        }
        self.closest = self.closest.min(best);
        if best > self.limit {
            return false;
        }
        self.pause = FPS;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up word: a few buzzing tones after each other, at 48 kHz mono.
    fn word(tones: &[f32], speed: f32) -> Vec<f32> {
        let each = (9600.0 / speed) as usize;
        let sound = tones.iter().flat_map(|hz| {
            (0..each).map(move |i| {
                let t = i as f32 / 48_000.0;
                (1..8).map(|h| (2.0 * PI * hz * h as f32 * t).sin() / h as f32).sum::<f32>() * 0.1
            })
        });
        sound.chain(std::iter::repeat_n(0.0, 48_000)).collect()
    }

    const PHRASE: [f32; 4] = [300.0, 900.0, 450.0, 1500.0];
    const TALK: [f32; 5] = [700.0, 200.0, 1200.0, 350.0, 600.0];

    fn taught() -> VoicePrint {
        let mut teacher = Teacher::default();
        for (i, speed) in [1.0, 1.1, 0.9, 1.05, 0.95].into_iter().enumerate() {
            assert_eq!(teacher.lesson(), Lesson::Phrase(i));
            teacher.hear(&word(&PHRASE, speed), 1);
            // A click is no phrase.
            teacher.hear(&word(&[500.0], 8.0), 1);
        }
        assert_eq!(teacher.lesson(), Lesson::OtherTalk(10));
        while matches!(teacher.lesson(), Lesson::OtherTalk(_)) {
            teacher.hear(&word(&TALK, 1.0), 1);
        }
        assert_eq!(teacher.lesson(), Lesson::Done);
        teacher.take().unwrap()
    }

    #[test]
    fn learns_a_phrase_and_hears_it_once_each_time() {
        let json = serde_json::to_string(&taught()).unwrap();
        let mut listener = Listener::new(&serde_json::from_str(&json).unwrap());
        // In small pieces and in stereo, as a microphone delivers it.
        let mut hear = |sound: Vec<f32>| {
            let stereo: Vec<f32> = sound.iter().flat_map(|s| [*s, *s]).collect();
            stereo.chunks(1920).map(|c| listener.hear(c, 2)).sum::<usize>()
        };
        assert_eq!(hear(word(&PHRASE, 1.0)), 1);
        assert_eq!(hear(word(&PHRASE, 1.2)), 1, "faster");
        assert_eq!(hear(word(&PHRASE, 0.85).iter().map(|s| s * 0.2).collect()), 1, "quietly");
        assert_eq!(hear(word(&TALK, 1.0)), 0);
        assert_eq!(hear(word(&[300.0, 900.0, 1500.0, 450.0], 1.0)), 0, "in another order");
        assert_eq!(hear(vec![0.0; 96_000]), 0);
        assert_eq!(hear(vec![f32::NAN; 9_600]), 0);
        assert_eq!(hear(word(&PHRASE, 1.0)), 1, "still works");
    }

    #[test]
    fn talk_that_is_the_phrase_teaches_nothing() {
        let mut teacher = Teacher::default();
        for _ in 0..60 {
            teacher.hear(&word(&PHRASE, 1.0), 1);
        }
        assert_eq!(teacher.lesson(), Lesson::Failed);
        assert_eq!(teacher.take(), None);
    }

    #[test]
    fn a_damaged_print_hears_nothing() {
        let broken = r#"{"examples":[[],[[1.0]]],"limit":9.0}"#;
        let mut listener = Listener::new(&serde_json::from_str(broken).unwrap());
        assert_eq!(listener.hear(&word(&PHRASE, 1.0), 1), 0);
    }
}
