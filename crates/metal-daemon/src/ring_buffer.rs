use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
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
#[derive(Debug)]
pub struct FragmentRingBuffer {
    init_segment: Option<Vec<u8>>,
    fragments: VecDeque<Vec<u8>>,
    max_fragments: usize,
}

impl FragmentRingBuffer {
    /// Creates a ring buffer sized for `buffer_seconds` assuming 2-second GOP fragments.
    pub fn new(buffer_seconds: u32) -> Self {
        let max_fragments = ((buffer_seconds / 2).max(1)) as usize;
        Self {
            init_segment: None,
            fragments: VecDeque::with_capacity(max_fragments),
            max_fragments,
        }
    }

    pub fn set_init_segment(&mut self, bytes: Vec<u8>) {
        self.init_segment = Some(bytes);
    }

    pub fn push_fragment(&mut self, bytes: Vec<u8>) {
        if self.fragments.len() >= self.max_fragments {
            self.fragments.pop_front();
        }
        self.fragments.push_back(bytes);
    }

    pub fn fragment_count(&self) -> usize {
        self.fragments.len()
    }

    pub fn total_bytes(&self) -> usize {
        let init = self.init_segment.as_ref().map_or(0, Vec::len);
        let frags: usize = self.fragments.iter().map(Vec::len).sum();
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
        for frag in &self.fragments {
            file.write_all(frag)?;
            written += frag.len() as u64;
        }
        file.flush()?;
        drop(file);
        std::fs::rename(&tmp, dest)?;
        Ok(written)
    }
}
