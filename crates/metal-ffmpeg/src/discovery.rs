use metal_core::brand::APPDATA_DIR_NAME;
use std::path::PathBuf;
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

fn find_binary(name: &str) -> Option<PathBuf> {
    // 1. Next to current executable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // 2. PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // 3. %LOCALAPPDATA%\MetalTV\bin\
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let candidate = PathBuf::from(local_app_data)
            .join(APPDATA_DIR_NAME)
            .join("bin")
            .join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

pub fn discover_ffmpeg() -> Result<FfmpegPaths, DiscoveryError> {
    let ffmpeg = find_binary("ffmpeg.exe").ok_or(DiscoveryError::FfmpegNotFound)?;
    let ffprobe = find_binary("ffprobe.exe");
    Ok(FfmpegPaths { ffmpeg, ffprobe })
}
