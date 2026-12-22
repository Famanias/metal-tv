use crate::edit::EditList;
use std::path::{Path, PathBuf};

const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitizes a string for safe use as a single Windows filename or directory segment.
pub fn sanitize_filename_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let forbidden = matches!(
            ch,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f'
        );
        if forbidden {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let collapsed: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if collapsed.is_empty() {
        "Untitled".to_string()
    } else if collapsed.len() > 96 {
        collapsed.chars().take(96).collect()
    } else {
        collapsed
    };

    let upper = base.to_ascii_uppercase();
    if RESERVED_WINDOWS_NAMES.contains(&upper.as_str()) {
        format!("{base}_")
    } else {
        base
    }
}

/// Builds a standardized clip filename: `<Game>_YYYY-MM-DD_HH-MM-SS.mp4`.
pub fn build_clip_filename(game: &str, timestamp: chrono::DateTime<chrono::Local>) -> String {
    let safe_game = sanitize_filename_segment(game);
    let ts = timestamp.format("%Y-%m-%d_%H-%M-%S");
    format!("{safe_game}_{ts}.mp4")
}

/// Resolves a unique path in `dir` by appending ` (2)`, ` (3)`, etc. if `stem.ext` already exists.
/// A name also counts as taken while a deleted clip's note of its hidden parts is still there.
pub fn resolve_unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let safe_stem = sanitize_filename_segment(stem);
    let clean_ext = ext.trim_start_matches('.');
    let taken = |path: &Path| path.exists() || EditList::path_for(path).exists();
    let first = dir.join(format!("{safe_stem}.{clean_ext}"));
    if !taken(&first) {
        return first;
    }
    for n in 2..=9999 {
        let candidate = dir.join(format!("{safe_stem} ({n}).{clean_ext}"));
        if !taken(&candidate) {
            return candidate;
        }
    }
    dir.join(format!(
        "{safe_stem}_{}.{clean_ext}",
        uuid::Uuid::new_v4().simple()
    ))
}
