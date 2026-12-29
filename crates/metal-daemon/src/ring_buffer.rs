use crate::frame_counts::FrameCounts;
use metal_core::config::REPLAY_SECS;
use metal_core::models::SessionEvent;
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RingError {
    #[error("No initialization segment captured yet")]
    NoInitSegment,
    #[error("No video fragments buffered yet")]
    EmptyBuffer,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Bounded in-memory ring buffer of fragmented MP4 segments (`ftyp+moov` init + `moof+mdat` fragments).
/// Evicts oldest fragments by BOTH elapsed wall-clock duration (`buffer_seconds`) AND a safety
/// fragment-count cap so hardware encoders with longer GOPs never over-retain beyond `buffer_seconds`.
#[derive(Debug)]
/// A clone shares the fragments, so it takes no time and hardly any memory.
#[derive(Clone)]
pub struct FragmentRingBuffer {
    init_segment: Option<Vec<u8>>,
    fragments: VecDeque<(Instant, Arc<Vec<u8>>, FrameCounts)>,
    /// Moments marked for the next clip. Kept here so they go when the replay starts over.
    marks: Vec<(Instant, SessionEvent)>,
    max_fragments: usize,
    max_duration: Duration,
}

impl FragmentRingBuffer {
    /// Creates a ring buffer bounded to `buffer_seconds`.
    pub fn new(buffer_seconds: u32) -> Self {
        let secs = buffer_seconds.clamp(2, *REPLAY_SECS.end());
        // The capture pipeline emits one fragment per second.
        let max_fragments = secs as usize;
        Self {
            init_segment: None,
            fragments: VecDeque::with_capacity(max_fragments),
            marks: Vec::new(),
            max_fragments,
            max_duration: Duration::from_secs(u64::from(secs)),
        }
    }

    pub fn set_init_segment(&mut self, bytes: Vec<u8>) {
        self.init_segment = Some(bytes);
    }

    pub fn push_fragment(&mut self, bytes: impl Into<Arc<Vec<u8>>>) {
        self.push_fragment_at(Instant::now(), bytes);
    }

    pub fn push_fragment_at(&mut self, now: Instant, bytes: impl Into<Arc<Vec<u8>>>) {
        self.push_counted_fragment_at(now, bytes, FrameCounts::default());
    }

    pub fn push_counted_fragment_at(
        &mut self,
        now: Instant,
        bytes: impl Into<Arc<Vec<u8>>>,
        frames: FrameCounts,
    ) {
        self.fragments.push_back((now, bytes.into(), frames));
        let mut evicted = None;
        while self.fragments.len() > self.max_fragments {
            evicted = self.fragments.pop_front();
        }
        // Always keep at least 1 fragment, but evict any older than `max_duration`
        while self.fragments.len() > 1 {
            if let Some((oldest_ts, ..)) = self.fragments.front() {
                if now.saturating_duration_since(*oldest_ts) > self.max_duration {
                    evicted = self.fragments.pop_front();
                    continue;
                }
            }
            break;
        }
        if let Some((gone, ..)) = evicted {
            self.marks.retain(|(at, _)| *at > gone);
        }
    }

    pub fn add_mark(&mut self, at: Instant, event: SessionEvent) {
        self.marks.push((at, event));
    }

    /// The marks made before the newest fragment arrived, and how long before.
    pub fn marks(&self) -> Vec<(Duration, SessionEvent)> {
        let Some(end) = self.last_arrival() else {
            return Vec::new();
        };
        self.marks
            .iter()
            .filter_map(|(at, event)| Some((end.checked_duration_since(*at)?, event.clone())))
            .collect()
    }

    /// Leaves out the fragments that ended before `from`, and those after the one that holds `to`.
    pub fn cut(&mut self, from: Instant, to: Instant) {
        let past = self.fragments.iter().take_while(|(at, ..)| *at <= from).count();
        // The newest one is better than nothing.
        self.fragments.drain(..past.min(self.fragments.len().saturating_sub(1)));
        if let Some(last) = self.fragments.iter().position(|(at, ..)| *at >= to) {
            self.fragments.truncate(last + 1);
        }
    }

    pub fn fragment_count(&self) -> usize {
        self.fragments.len()
    }

    /// What happened to the frames of the buffered video.
    pub fn frame_counts(&self) -> FrameCounts {
        let mut total = FrameCounts::default();
        for (_, _, frames) in &self.fragments {
            total += *frames;
        }
        total
    }

    /// When the newest fragment arrived.
    pub fn last_arrival(&self) -> Option<Instant> {
        self.fragments.back().map(|(at, ..)| *at)
    }

    pub fn total_bytes(&self) -> usize {
        let init = self.init_segment.as_ref().map_or(0, Vec::len);
        let frags: usize = self.fragments.iter().map(|(_, b, _)| b.len()).sum();
        init + frags
    }

    /// Atomically writes `init_segment` + all buffered fragments to `dest` via a `.tmp` file.
    pub fn flush_to_file(&self, dest: &Path) -> Result<u64, RingError> {
        let init = self.init_segment.as_ref().ok_or(RingError::NoInitSegment)?;
        if self.fragments.is_empty() {
            return Err(RingError::EmptyBuffer);
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = dest.with_extension("mp4.tmp");
        let write = || -> Result<u64, RingError> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(init)?;
            let mut written = init.len() as u64;
            for (_, frag, _) in &self.fragments {
                file.write_all(frag)?;
                written += frag.len() as u64;
            }
            file.flush()?;
            drop(file);
            std::fs::rename(&tmp, dest)?;
            Ok(written)
        };
        // Half a clip is no use, and the usual reason is a full disk.
        write().inspect_err(|_| drop(std::fs::remove_file(&tmp)))
    }
}
