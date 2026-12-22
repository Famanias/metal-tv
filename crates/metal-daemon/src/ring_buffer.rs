use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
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
pub struct FragmentRingBuffer {
    init_segment: Option<Vec<u8>>,
    fragments: VecDeque<(Instant, Vec<u8>)>,
    max_fragments: usize,
    max_duration: Duration,
}

impl FragmentRingBuffer {
    /// Creates a ring buffer bounded to `buffer_seconds`.
    pub fn new(buffer_seconds: u32) -> Self {
        let secs = buffer_seconds.max(2);
        // The capture pipeline emits one fragment per second.
        let max_fragments = secs as usize;
        Self {
            init_segment: None,
            fragments: VecDeque::with_capacity(max_fragments),
            max_fragments,
            max_duration: Duration::from_secs(u64::from(secs)),
        }
    }

    pub fn set_init_segment(&mut self, bytes: Vec<u8>) {
        self.init_segment = Some(bytes);
    }

    pub fn push_fragment(&mut self, bytes: Vec<u8>) {
        self.push_fragment_at(Instant::now(), bytes);
    }

    pub fn push_fragment_at(&mut self, now: Instant, bytes: Vec<u8>) {
        self.fragments.push_back((now, bytes));
        while self.fragments.len() > self.max_fragments {
            self.fragments.pop_front();
        }
        // Always keep at least 1 fragment, but evict any older than `max_duration`
        while self.fragments.len() > 1 {
            if let Some((oldest_ts, _)) = self.fragments.front() {
                if now.saturating_duration_since(*oldest_ts) > self.max_duration {
                    self.fragments.pop_front();
                    continue;
                }
            }
            break;
        }
    }

    pub fn fragment_count(&self) -> usize {
        self.fragments.len()
    }

    /// When the newest fragment arrived.
    pub fn last_arrival(&self) -> Option<Instant> {
        self.fragments.back().map(|(at, _)| *at)
    }

    pub fn total_bytes(&self) -> usize {
        let init = self.init_segment.as_ref().map_or(0, Vec::len);
        let frags: usize = self.fragments.iter().map(|(_, b)| b.len()).sum();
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
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(init)?;
        let mut written = init.len() as u64;
        for (_, frag) in &self.fragments {
            file.write_all(frag)?;
            written += frag.len() as u64;
        }
        file.flush()?;
        drop(file);
        std::fs::rename(&tmp, dest)?;
        Ok(written)
    }
}
