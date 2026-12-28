//! Optional timing of the steps that carry each frame from the graphics card to FFmpeg.
//! Off unless the recorder is started with `--time-capture`; see `docs/capture-timing.md`.

use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const REPORT_EVERY: Duration = Duration::from_secs(10);

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turns timing on for every capture started after this.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

struct Step {
    name: &'static str,
    frames: u32,
    bytes: u64,
    busy: Duration,
    slowest: Duration,
}

/// Times the steps done by one thread, and logs a summary every ten seconds.
pub struct CaptureTiming {
    source: String,
    /// When the first step since the last summary began.
    since: Option<Instant>,
    steps: Vec<Step>,
}

impl CaptureTiming {
    /// `None` while timing is off.
    pub fn if_enabled(width: u32, height: u32, fps: u32) -> Option<Self> {
        ENABLED
            .load(Ordering::Relaxed)
            .then(|| Self::new(width, height, fps))
    }

    fn new(width: u32, height: u32, fps: u32) -> Self {
        Self {
            source: format!("{width}x{height} at {fps} fps"),
            since: None,
            steps: Vec::new(),
        }
    }

    fn add(&mut self, name: &'static str, bytes: usize, began: Instant, took: Duration) {
        self.since.get_or_insert(began);
        let i = self.steps.iter().position(|s| s.name == name).unwrap_or_else(|| {
            self.steps.push(Step {
                name,
                frames: 0,
                bytes: 0,
                busy: Duration::ZERO,
                slowest: Duration::ZERO,
            });
            self.steps.len() - 1
        });
        let step = &mut self.steps[i];
        step.frames += 1;
        step.bytes += bytes as u64;
        step.busy += took;
        step.slowest = step.slowest.max(took);
    }

    /// Describes everything since the last summary and starts over.
    fn summary(&mut self, now: Instant) -> Option<String> {
        let secs = now.duration_since(self.since.take()?).as_secs_f64().max(1e-9);
        let mut text = format!("Capture timing, {}, over {secs:.1} s", self.source);
        for s in self.steps.drain(..) {
            let _ = write!(
                text,
                " | {}: {} frames, avg {:.2} ms, max {:.2} ms, {:.1} MB/s",
                s.name,
                s.frames,
                s.busy.as_secs_f64() * 1e3 / f64::from(s.frames),
                s.slowest.as_secs_f64() * 1e3,
                s.bytes as f64 / 1e6 / secs,
            );
        }
        Some(text)
    }

    fn report(&mut self, now: Instant) {
        if let Some(text) = self.summary(now) {
            tracing::info!("{text}");
        }
    }
}

impl Drop for CaptureTiming {
    fn drop(&mut self) {
        self.report(Instant::now());
    }
}

/// Does `work`, which moves `bytes`, and times it if timing is on.
pub fn timed<T>(
    timing: &mut Option<CaptureTiming>,
    step: &'static str,
    bytes: usize,
    work: impl FnOnce() -> T,
) -> T {
    let Some(timing) = timing else {
        return work();
    };
    let began = Instant::now();
    let result = work();
    let now = Instant::now();
    timing.add(step, bytes, began, now - began);
    if timing.since.is_some_and(|since| now - since >= REPORT_EVERY) {
        timing.report(now);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_has_time_and_data_rate_of_each_step_and_starts_over() {
        let mut timing = CaptureTiming::new(1920, 1080, 60);
        let start = Instant::now();
        let frame = 1920 * 1080 * 4;
        for i in 0..600 {
            let took = Duration::from_millis(if i == 7 { 8 } else { 2 });
            timing.add("pipe to FFmpeg", frame, start, took);
        }
        timing.add("resize", 1_000_000, start, Duration::from_millis(5));

        let end = start + Duration::from_secs(10);
        assert_eq!(
            timing.summary(end).unwrap(),
            "Capture timing, 1920x1080 at 60 fps, over 10.0 s \
             | pipe to FFmpeg: 600 frames, avg 2.01 ms, max 8.00 ms, 497.7 MB/s \
             | resize: 1 frames, avg 5.00 ms, max 5.00 ms, 0.1 MB/s"
        );
        assert_eq!(timing.summary(end), None);
    }

    #[test]
    fn work_is_done_whether_or_not_it_is_timed() {
        assert_eq!(timed(&mut None, "copy", 4, || 7), 7);
        let mut timing = Some(CaptureTiming::new(64, 64, 30));
        assert_eq!(timed(&mut timing, "copy", 4, || 7), 7);
        assert_eq!(timing.as_ref().unwrap().steps[0].frames, 1);
    }

    #[test]
    fn off_by_default() {
        assert!(CaptureTiming::if_enabled(64, 64, 30).is_none());
    }
}
