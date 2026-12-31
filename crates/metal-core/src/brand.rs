//! Centralized brand identity constants for Metal.
//! All user-visible product names, folder names, pipe names, and mutex names live here.

pub const APP_NAME: &str = "Metal";
/// What the app was called up to 0.5. Things that installed copies already made are still found
/// under it: the startup entry, the window's saved size, the clips folder and album shortcuts.
/// The other names below that say "TV" stay for the same reason, and nobody sees them.
pub const OLD_APP_NAME: &str = "Metal TV";
/// 256 x 256. The programs, tray and installer use `packaging/metal-tv.ico`, the same picture.
pub const ICON_PNG: &[u8] = include_bytes!("../../../assets/metal-tv.png");
pub const SAVE_DIR_NAME: &str = "Metal";
pub const IPC_PIPE_NAME: &str = r"\\.\pipe\metal-tv-daemon-v1";
pub const DAEMON_MUTEX_NAME: &str = "Global\\MetalTvDaemonV1Mutex";
pub const APPDATA_DIR_NAME: &str = "MetalTV";

/// Installer identity and install folder: `%LOCALAPPDATA%\<PACK_ID>`. Installed copies only find
/// updates under the same id, so it can't change after the first release. It must differ from
/// `APPDATA_DIR_NAME`, because uninstalling deletes that whole folder.
pub const PACK_ID: &str = "MetalTV-App";

/// Public GitHub repository to get updates from, such as `https://github.com/owner/repo`. `None`
/// turns update checks off completely. Leave it so while the repository is private. A folder with
/// release files also works, to try an update without publishing anything.
pub const UPDATE_REPO: Option<&str> = Some("https://github.com/Famanias/metal-tv");
