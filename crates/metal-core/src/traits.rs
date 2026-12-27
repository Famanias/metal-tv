use crate::models::ClipMetadata;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Clip not found: {0}")]
    NotFound(String),
}

/// A rectangle of BGRA pixels from a larger picture.
pub struct Patch {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub bgra: Vec<u8>,
}

impl Patch {
    /// Puts the pixels back into the picture they came from.
    pub fn restore(&self, picture: &mut [u8], picture_width: u32) {
        let mut at = (self.top as usize * picture_width as usize + self.left as usize) * 4;
        for row in self.bgra.chunks_exact(self.width as usize * 4) {
            picture[at..][..row.len()].copy_from_slice(row);
            at += picture_width as usize * 4;
        }
    }
}

/// Abstract video frame capture source (WGC in production, fake frame source in tests).
pub trait CaptureBackend: Send {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    fn fps(&self) -> u32;
    fn next_bgra_frame(&mut self, out: &mut Vec<u8>) -> bool;
    /// What was under anything drawn onto the last frame, if screenshots should show that instead.
    fn take_covered(&mut self) -> Option<Patch> {
        None
    }
}

/// Abstract PCM audio capture source (WASAPI in production, sine/silence generator in tests).
pub trait AudioBackend: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    fn read_samples_f32(&mut self, out: &mut Vec<f32>) -> usize;
}

/// Abstract clip library persistence.
pub trait LibraryStore {
    fn list_clips(&self) -> Result<Vec<ClipMetadata>, StoreError>;
    fn save_sidecar(&self, clip: &ClipMetadata) -> Result<(), StoreError>;
    fn rename_clip(&self, clip: &ClipMetadata, new_title: &str) -> Result<ClipMetadata, StoreError>;
    /// Takes the clip out of the library, using `remove` on each of its files.
    fn delete_clip(
        &self,
        clip: &ClipMetadata,
        remove: &dyn Fn(&Path) -> std::io::Result<()>,
    ) -> Result<(), StoreError>;
    fn storage_usage_bytes(&self) -> Result<u64, StoreError>;
    fn root_dir(&self) -> &Path;
}
