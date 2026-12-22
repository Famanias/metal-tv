use metal_core::brand::APPDATA_DIR_NAME;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("ffmpeg.exe not found next to executable, in PATH, or in %LOCALAPPDATA%\\{APPDATA_DIR_NAME}\\bin")]
    FfmpegNotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
}

/// Looks beside the app first, so the copy we ship always wins, then in PATH, then in
/// `%LOCALAPPDATA%\MetalTV\bin`.
fn find_binary(
    name: &str,
    app_dir: Option<&Path>,
    path_var: Option<&OsStr>,
    local_app_data: Option<&OsStr>,
) -> Option<PathBuf> {
    let path_dirs = path_var.into_iter().flat_map(std::env::split_paths);
    let own_bin = local_app_data.map(|dir| Path::new(dir).join(APPDATA_DIR_NAME).join("bin"));
    app_dir
        .map(Path::to_path_buf)
        .into_iter()
        .chain(path_dirs)
        .chain(own_bin)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

pub fn discover_ffmpeg() -> Result<FfmpegPaths, DiscoveryError> {
    let exe = std::env::current_exe().ok();
    let app_dir = exe.as_deref().and_then(Path::parent);
    let path_var = std::env::var_os("PATH");
    let local = std::env::var_os("LOCALAPPDATA");
    let find = |name| find_binary(name, app_dir, path_var.as_deref(), local.as_deref());
    let ffmpeg = find("ffmpeg.exe").ok_or(DiscoveryError::FfmpegNotFound)?;
    let ffprobe = find("ffprobe.exe");
    Ok(FfmpegPaths { ffmpeg, ffprobe })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_beside_the_app_wins() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let on_path = root.path().join("on_path");
        let own_bin = root.path().join(APPDATA_DIR_NAME).join("bin");
        for dir in [&app, &on_path, &own_bin] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("ffmpeg.exe"), b"").unwrap();
        }
        let path_var = std::env::join_paths([root.path(), on_path.as_path()]).unwrap();
        let find = || {
            find_binary("ffmpeg.exe", Some(&app), Some(&path_var), Some(root.path().as_os_str()))
        };
        for dir in [&app, &on_path, &own_bin] {
            assert_eq!(find(), Some(dir.join("ffmpeg.exe")));
            std::fs::remove_file(dir.join("ffmpeg.exe")).unwrap();
        }
        assert_eq!(find(), None);
    }
}
