//! Moments marked during a recording, kept in a file beside it until it's finished so that a
//! crash doesn't lose them.

use metal_core::library::FsLibraryStore;
use metal_core::models::{ClipMetadata, SessionEvent};
use metal_core::traits::LibraryStore;
use std::io::Write;
use std::path::{Path, PathBuf};

/// `<recording>.events.jsonl`, beside the working file `raw`.
pub fn events_path(raw: &Path) -> PathBuf {
    raw.with_extension("events.jsonl")
}

pub fn append(raw: &Path, event: &SessionEvent) -> std::io::Result<()> {
    let mut line = serde_json::to_string(event)?;
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(events_path(raw))?
        .write_all(line.as_bytes())
}

/// Moves the events of the finished recording `raw` into `clip` and saves its details. The file
/// goes only once they're safely stored.
pub fn move_into(clip: &mut ClipMetadata, raw: &Path, store: &FsLibraryStore) {
    let path = events_path(raw);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    // A crash can leave the last line half written.
    clip.events = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    match store.save_sidecar(clip) {
        Ok(()) => {
            let _ = std::fs::remove_file(path);
        }
        Err(e) => tracing::warn!("Kept {}: {e}", path.display()),
    }
}
