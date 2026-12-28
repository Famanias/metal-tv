//! Which clips of the library are selected, and what the mouse is dragging there.

use egui::{Modifiers, Pos2};
use metal_core::models::ClipMetadata;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum Drag {
    /// A box from this corner, which scrolls along with the clips. What's in `kept` stays selected.
    Box { from: Pos2, kept: HashSet<PathBuf> },
    /// Clips on their way to an album, or out of the window, from this place in it.
    Clips { files: Vec<PathBuf>, from: Pos2 },
    /// It has ended, but the mouse button is still down.
    Over,
}

/// By file, because a clip copied in Explorer has the ID of the original.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    picked: HashSet<PathBuf>,
    /// Where the clips picked with Shift start.
    anchor: Option<PathBuf>,
    pub bytes: u64,
    pub all_favorites: bool,
    pub drag: Option<Drag>,
    /// Another program's window is under the mouse, on top of this one.
    pub covered: bool,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.picked.is_empty()
    }

    pub fn len(&self) -> usize {
        self.picked.len()
    }

    pub fn files(&self) -> &HashSet<PathBuf> {
        &self.picked
    }

    pub fn contains(&self, clip: &ClipMetadata) -> bool {
        self.picked.contains(&clip.file_path)
    }

    pub fn clear(&mut self) {
        self.picked.clear();
        self.anchor = None;
    }

    pub fn is_dragging_clips(&self) -> bool {
        matches!(self.drag, Some(Drag::Clips { .. }))
    }

    pub fn of<'a>(&self, clips: &'a [ClipMetadata]) -> Vec<&'a ClipMetadata> {
        clips.iter().filter(|c| self.contains(c)).collect()
    }

    /// Lets go of clips that aren't shown any more: nobody should delete what they can't see.
    pub fn follow(&mut self, shown: &[&ClipMetadata]) {
        if self.picked.is_empty() {
            return;
        }
        let picked: Vec<_> = shown.iter().filter(|c| self.contains(c)).collect();
        self.bytes = picked.iter().map(|c| c.size_bytes).sum();
        self.all_favorites = picked.iter().all(|c| c.favorite);
        self.picked = picked.into_iter().map(|c| c.file_path.clone()).collect();
    }

    pub fn set(&mut self, picked: HashSet<PathBuf>, shown: &[&ClipMetadata]) {
        self.picked = picked;
        self.follow(shown);
    }

    pub fn all(&mut self, shown: &[&ClipMetadata]) {
        self.set(shown.iter().map(|c| c.file_path.clone()).collect(), shown);
    }

    /// A click on a clip: turns it on or off, or with Shift picks everything from the last one.
    pub fn pick(&mut self, shown: &[&ClipMetadata], clip: &Path, keys: Modifiers) {
        let place = |file: &Path| shown.iter().position(|c| c.file_path == file);
        let anchor = self.anchor.as_deref().and_then(place).filter(|_| keys.shift);
        if let Some((a, b)) = anchor.zip(place(clip)) {
            if !keys.command {
                self.picked.clear();
            }
            self.picked.extend(shown[a.min(b)..=a.max(b)].iter().map(|c| c.file_path.clone()));
        } else {
            if !self.picked.remove(clip) {
                self.picked.insert(clip.to_path_buf());
            }
            self.anchor = Some(clip.to_path_buf());
        }
        self.follow(shown);
    }

    /// Takes a clip along with the mouse, with the whole selection if it's in there.
    pub fn drag(&mut self, clip: &ClipMetadata, from: Pos2) {
        let files = match self.contains(clip) {
            true => self.picked.iter().cloned().collect(),
            false => vec![clip.file_path.clone()],
        };
        self.drag = Some(Drag::Clips { files, from });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_pick_like_in_explorer() {
        let clips: Vec<ClipMetadata> = ["a", "b", "c", "d", "e"]
            .map(|n| ClipMetadata { file_path: n.into(), size_bytes: 10, ..Default::default() })
            .into();
        let shown: Vec<&ClipMetadata> = clips.iter().collect();
        let mut s = Selection::default();
        let names = |s: &Selection| {
            s.of(&clips).iter().map(|c| c.file_path.to_str().unwrap()).collect::<String>()
        };
        let click = |s: &mut Selection, clip: &str, keys| {
            s.pick(&shown, Path::new(clip), keys);
            names(s)
        };
        let (none, ctrl, shift) = (Modifiers::NONE, Modifiers::COMMAND, Modifiers::SHIFT);
        assert_eq!(click(&mut s, "d", shift), "d", "nothing to start from yet");
        assert_eq!(click(&mut s, "b", shift), "bcd");
        assert_eq!(click(&mut s, "e", shift), "de", "still from d");
        assert_eq!(click(&mut s, "a", ctrl), "ade");
        assert_eq!(click(&mut s, "b", shift | ctrl), "abde");
        assert_eq!((s.len(), s.bytes), (4, 40));
        assert_eq!(click(&mut s, "a", none), "bde", "while selecting, a plain click does the same");

        // A search hides b and d.
        let fewer: Vec<&ClipMetadata> = [0, 2, 4].map(|i| &clips[i]).into();
        s.follow(&fewer);
        assert_eq!(names(&s), "e");
        s.drag(&clips[0], Pos2::ZERO);
        assert!(matches!(&s.drag, Some(Drag::Clips { files, .. }) if *files == [PathBuf::from("a")]), "only itself");
        s.all(&fewer);
        s.drag(&clips[0], Pos2::ZERO);
        assert!(matches!(&s.drag, Some(Drag::Clips { files, .. }) if files.len() == 3));
    }
}
