//! Albums as folders: each one holds shortcuts to its clips, which stay where they are.
//! What's in an album is decided in Metal. The folders only follow.

use crate::views::details::{albums, same_tag};
use metal_core::models::ClipMetadata;
use metal_core::sanitize::sanitize_filename_segment;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

/// The folder with the albums, inside the library.
pub const ALBUMS_DIR: &str = "Albums";
/// Tells Metal's shortcuts from the ones people put there themselves, which are left alone.
const OURS: &str = "In a Metal album";
/// The same, on shortcuts made before the app's new name.
const OURS_BEFORE: &str = "In a Metal TV album";

/// Shortcuts by where they are, with the video each points to.
type Links = BTreeMap<PathBuf, PathBuf>;

/// Keeps the folders up to date.
#[derive(Default)]
pub struct AlbumFolders {
    newest: Arc<AtomicU64>,
    one_at_a_time: Arc<Mutex<()>>,
}

impl AlbumFolders {
    /// Makes the folders match the albums, on another thread. Only the newest request counts.
    pub fn follow(&self, root: &Path, clips: &[ClipMetadata]) {
        let dir = root.join(ALBUMS_DIR);
        let wanted = wanted(&dir, clips);
        if wanted.is_empty() && !dir.exists() {
            return;
        }
        let request = self.newest.fetch_add(1, Ordering::SeqCst) + 1;
        let (newest, turn) = (Arc::clone(&self.newest), Arc::clone(&self.one_at_a_time));
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
            if newest.load(Ordering::SeqCst) == request && root.exists() {
                // The clips are safe whatever happens here, and the next change tries again.
                let _ = sync(&dir, &wanted);
            }
        });
    }
}

/// A file name that isn't taken yet. Windows doesn't tell capitals apart.
fn free_name(taken: &mut HashSet<String>, name: &str) -> String {
    let name = sanitize_filename_segment(name);
    let numbered = (2..).map(|n| format!("{name} ({n})"));
    std::iter::once(name.clone())
        .chain(numbered)
        .find(|n| taken.insert(n.to_lowercase()))
        .unwrap_or(name)
}

fn wanted(dir: &Path, clips: &[ClipMetadata]) -> Links {
    // In a fixed order, so that clips with the same title keep their numbers.
    let mut oldest_first: Vec<&ClipMetadata> = clips.iter().collect();
    oldest_first.sort_by_key(|c| (c.created_at, &c.file_path));

    let (mut links, mut folders) = (Links::new(), HashSet::new());
    for album in albums(clips) {
        let folder = dir.join(free_name(&mut folders, &album));
        let mut names = HashSet::new();
        for clip in oldest_first.iter().filter(|c| c.tags.iter().any(|t| same_tag(t, &album))) {
            let name = free_name(&mut names, &clip.title);
            links.insert(folder.join(format!("{name}.lnk")), clip.file_path.clone());
        }
    }
    links
}

fn sync(dir: &Path, wanted: &Links) -> windows::core::Result<()> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let done = sync_here(dir, wanted);
    unsafe { CoUninitialize() };
    done
}

fn sync_here(dir: &Path, wanted: &Links) -> windows::core::Result<()> {
    let key = |path: &Path| path.to_string_lossy().to_lowercase();
    // One place can be written in several ways, such as `C:\Users\RUNNER~1`.
    let place = |video: &Path| key(&std::fs::canonicalize(video).unwrap_or_else(|_| video.into()));
    let targets: BTreeMap<String, String> = wanted.iter().map(|(l, v)| (key(l), place(v))).collect();
    let folders = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    for folder in folders.filter(|p| p.is_dir()) {
        let mut removed = false;
        for link in std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()) {
            let Some(target) = our_target(&link) else { continue };
            if targets.get(&key(&link)) != Some(&place(&target)) {
                removed |= std::fs::remove_file(&link).is_ok();
            }
        }
        if removed {
            // Only works on an empty folder, so nothing of anyone's is lost.
            let _ = std::fs::remove_dir(&folder);
        }
    }
    for (link, video) in wanted.iter().filter(|(link, _)| !link.exists()) {
        if let Some(folder) = link.parent() {
            std::fs::create_dir_all(folder)?;
        }
        make_shortcut(link, video)?;
    }
    Ok(())
}

fn make_shortcut(link: &Path, video: &Path) -> windows::core::Result<()> {
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        shell.SetPath(&HSTRING::from(video))?;
        shell.SetDescription(&HSTRING::from(OURS))?;
        shell.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)
    }
}

/// The video a shortcut of ours points to. `None` for any other file.
fn our_target(link: &Path) -> Option<PathBuf> {
    if !link.extension()?.eq_ignore_ascii_case("lnk") {
        return None;
    }
    let text = |buf: &[u16]| String::from_utf16_lossy(buf.split(|c| *c == 0).next().unwrap_or(&[]));
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).ok()?;
        shell.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let (mut about, mut path) = ([0u16; 1024], [0u16; 1024]);
        shell.GetDescription(&mut about).ok()?;
        if ![OURS, OURS_BEFORE].contains(&text(&about).as_str()) {
            return None;
        }
        // Without a path it's broken, so it doesn't match and is made again.
        let _ = shell.GetPath(&mut path, std::ptr::null_mut(), 0);
        Some(PathBuf::from(text(&path)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(dir: &Path, file: &str, title: &str, tags: &[&str]) -> ClipMetadata {
        let file_path = dir.join("Game").join(file);
        std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
        std::fs::write(&file_path, file).unwrap();
        let tags = tags.iter().map(|t| (*t).to_owned()).collect();
        ClipMetadata { title: title.into(), file_path, tags, ..ClipMetadata::default() }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|folder| {
                let name = folder.file_name().into_string().unwrap();
                let inside = std::fs::read_dir(folder.path()).unwrap().flatten();
                let named = move |f: std::fs::DirEntry| format!("{name}/{}", f.file_name().to_string_lossy());
                inside.map(named).collect::<Vec<_>>()
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn the_folders_follow_the_albums_and_leave_everything_else_alone() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(ALBUMS_DIR);
        let update = |clips: &[ClipMetadata]| sync(&dir, &wanted(&dir, clips)).unwrap();
        let mut a = clip(root.path(), "a.mp4", "Ace: 1/2", &["Best", "Freunde ❤ 東京"]);
        let b = clip(root.path(), "b.mp4", "ace: 1/2", &["best"]);
        update(&[b.clone(), a.clone()]);
        assert_eq!(
            files(&dir),
            ["Best/Ace_ 1_2.lnk", "Best/ace_ 1_2 (2).lnk", "Freunde ❤ 東京/Ace_ 1_2.lnk"]
        );
        let target = |link: &str| {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
            std::fs::canonicalize(our_target(&dir.join(link)).unwrap()).unwrap()
        };
        assert_eq!(target("Freunde ❤ 東京/Ace_ 1_2.lnk"), std::fs::canonicalize(&a.file_path).unwrap());
        let made = |link: &str| std::fs::metadata(dir.join(link)).unwrap().modified().unwrap();
        let before = made("Best/Ace_ 1_2 (2).lnk");
        update(&[b.clone(), a.clone()]);
        assert_eq!(made("Best/Ace_ 1_2 (2).lnk"), before, "nothing changed, so it isn't made again");

        // Someone's own files stay, also a shortcut to the same clip.
        std::fs::write(dir.join("Best/notes.txt"), "mine").unwrap();
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).unwrap();
            shell.SetPath(&HSTRING::from(b.file_path.as_path())).unwrap();
            let file = HSTRING::from(dir.join("Best/mine.lnk").as_path());
            shell.cast::<IPersistFile>().unwrap().Save(&file, true).unwrap();
        }
        std::fs::create_dir(dir.join("Empty")).unwrap();
        // One from before the app's new name is ours too, and isn't wanted any more.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).unwrap();
            shell.SetPath(&HSTRING::from(b.file_path.as_path())).unwrap();
            shell.SetDescription(&HSTRING::from(OURS_BEFORE)).unwrap();
            let file = HSTRING::from(dir.join("Best/old.lnk").as_path());
            shell.cast::<IPersistFile>().unwrap().Save(&file, true).unwrap();
        }

        // Renamed, and taken out of one album.
        a.title = "Clutch".into();
        a.tags = vec!["Best".into()];
        update(&[b.clone(), a.clone()]);
        assert_eq!(
            files(&dir),
            ["Best/Clutch.lnk", "Best/ace_ 1_2.lnk", "Best/mine.lnk", "Best/notes.txt"]
        );
        assert!(dir.join("Empty").exists());

        // The video's file got another name.
        let renamed = a.file_path.with_file_name("clutch.mp4");
        std::fs::rename(&a.file_path, &renamed).unwrap();
        a.file_path = renamed;
        update(&[b.clone(), a.clone()]);
        assert_eq!(target("Best/Clutch.lnk"), std::fs::canonicalize(&a.file_path).unwrap());

        update(&[]);
        assert_eq!(files(&dir), ["Best/mine.lnk", "Best/notes.txt"]);
        assert!(b.file_path.exists(), "the clips themselves are never touched");
    }
}
