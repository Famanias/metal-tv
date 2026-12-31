//! Updates from GitHub Releases, through Velopack. It checks and downloads by itself, but installs
//! only when the user says so, and never while something is being recorded or exported.
//!
//! Velopack kills every process in the install folder before it swaps the files. The recorder has
//! to be shut down properly first, or it would lose what it's writing.

use crate::ipc_client::DaemonIpcClient;
use metal_core::brand::{APP_NAME, DAEMON_MUTEX_NAME, OLD_APP_NAME, UPDATE_REPO};
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::CaptureState;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use velopack::sources::AutoSource;
use velopack::{UpdateCheck, UpdateManager, VelopackAsset};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Finishing a long recording means copying all of it once.
const STOP_PATIENCE: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub enum UpdateStatus {
    /// This build has no release feed, or wasn't installed by our installer.
    Unavailable,
    TurnedOff,
    Checking,
    UpToDate,
    Downloading(String),
    /// Downloaded, waiting for the user.
    Ready(Box<VelopackAsset>),
    Failed(String),
}

impl UpdateStatus {
    pub fn text(&self) -> String {
        match self {
            Self::Unavailable => "This copy doesn't check for updates".into(),
            Self::TurnedOff => "Off".into(),
            Self::Checking => "Checking...".into(),
            Self::UpToDate => "Up to date".into(),
            Self::Downloading(version) => format!("Downloading {version}..."),
            Self::Ready(asset) => format!("{APP_NAME} {} is ready to install", asset.Version),
            Self::Failed(e) => format!("Couldn't check: {e}"),
        }
    }
}

pub struct Updates {
    manager: Option<UpdateManager>,
    pub status: UpdateStatus,
    /// Why the last attempt to install didn't go ahead.
    pub problem: Option<String>,
    /// "Later" was chosen. The update stays available in Settings.
    pub dismissed: bool,
    last_check: Option<Instant>,
    check: Option<Receiver<UpdateStatus>>,
    stopping: Option<Receiver<Result<(), String>>>,
}

impl Updates {
    pub fn new(manager: Option<UpdateManager>) -> Self {
        Self {
            manager,
            status: UpdateStatus::Unavailable,
            problem: None,
            dismissed: false,
            last_check: None,
            check: None,
            stopping: None,
        }
    }

    pub fn from_release_feed() -> Self {
        Self::new(UPDATE_REPO.and_then(|repo| {
            UpdateManager::new(AutoSource::new(repo), None, None).ok()
        }))
    }

    /// Call every frame. Starts a check when one is due, and picks up results.
    pub fn poll(&mut self, enabled: bool) {
        let Some(manager) = self.manager.as_ref() else {
            return;
        };
        if !enabled {
            self.check = None;
            self.last_check = None;
            self.status = UpdateStatus::TurnedOff;
            return;
        }
        if let Some(rx) = &self.check {
            loop {
                match rx.try_recv() {
                    Ok(status) => self.status = status,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            self.check = None;
        }
        let due = self.last_check.is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        if due && !matches!(self.status, UpdateStatus::Ready(_)) {
            let (tx, rx) = channel();
            let manager = manager.clone();
            std::thread::spawn(move || check_and_download(&manager, &tx));
            self.check = Some(rx);
            self.last_check = Some(Instant::now());
            self.status = UpdateStatus::Checking;
        }
    }

    pub fn check_now(&mut self) {
        self.last_check = None;
    }

    pub fn is_installing(&self) -> bool {
        self.stopping.is_some()
    }

    /// The user agreed. Shuts the recorder down on another thread; `recorder_stopped` says when.
    pub fn begin_install(&mut self) {
        if self.is_installing() || !matches!(self.status, UpdateStatus::Ready(_)) {
            return;
        }
        self.problem = None;
        let (tx, rx) = channel();
        self.stopping = Some(rx);
        std::thread::spawn(move || {
            let client = DaemonIpcClient::default();
            let _ = tx.send(stop_recorder(|r| client.send(r), recorder_running, STOP_PATIENCE));
        });
    }

    pub fn recorder_stopped(&mut self) -> Option<Result<(), String>> {
        let result = self.stopping.as_ref()?.try_recv().ok()?;
        self.stopping = None;
        Some(result)
    }

    /// Starts the installer, which waits for this process to exit and then opens the new version.
    pub fn launch_installer(&self) -> Result<(), String> {
        let (Some(manager), UpdateStatus::Ready(asset)) = (&self.manager, &self.status) else {
            return Err("There's no update to install".into());
        };
        manager
            .wait_exit_then_apply_updates(&**asset, false, true, Vec::<String>::new())
            .map_err(|e| format!("The installer didn't start: {e}"))
    }
}

fn check_and_download(manager: &UpdateManager, tx: &Sender<UpdateStatus>) {
    let result = manager.check_for_updates().and_then(|found| {
        let UpdateCheck::UpdateAvailable(update) = found else {
            return Ok(UpdateStatus::UpToDate);
        };
        let version = update.TargetFullRelease.Version.clone();
        // Nobody is listening if updates were turned off meanwhile.
        if tx.send(UpdateStatus::Downloading(version)).is_ok() {
            manager.download_updates(&update, None)?;
        }
        Ok(UpdateStatus::Ready(Box::new(update.TargetFullRelease)))
    });
    let _ = tx.send(result.unwrap_or_else(|e| UpdateStatus::Failed(e.to_string())));
}

/// Why installing has to wait, if it does.
pub fn install_blocker(state: CaptureState, exporting: bool) -> Option<&'static str> {
    if state == CaptureState::Recording {
        Some("Stop the recording first")
    } else if exporting {
        Some("Wait for the export to finish")
    } else {
        None
    }
}

/// Asks the recorder to finish and exit, and waits until it has. Refuses if it's recording.
pub fn stop_recorder(
    send: impl Fn(&IpcRequest) -> Result<IpcResponse, String>,
    is_running: impl Fn() -> bool,
    patience: Duration,
) -> Result<(), String> {
    if !is_running() {
        return Ok(());
    }
    // The state on screen can be two seconds old, so ask again.
    match send(&IpcRequest::GetStatus) {
        Ok(IpcResponse::Status { status }) => {
            if let Some(why) = install_blocker(status.state, false) {
                return Err(why.into());
            }
        }
        _ => return Err("The recorder isn't answering. Try again in a moment".into()),
    }
    if send(&IpcRequest::Shutdown) != Ok(IpcResponse::Ok) {
        return Err("The recorder didn't stop. Try again in a moment".into());
    }
    let deadline = Instant::now() + patience;
    while is_running() {
        if Instant::now() >= deadline {
            return Err("The recorder is still saving a clip. Try again in a few minutes".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The recorder holds this mutex until everything is saved.
pub fn recorder_running() -> bool {
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(DAEMON_MUTEX_NAME)) } {
        Ok(handle) => {
            let _ = unsafe { CloseHandle(handle) };
            true
        }
        // Anything but "no such mutex", such as no access, means it exists.
        Err(e) => e.code() != ERROR_FILE_NOT_FOUND.to_hresult(),
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager keeps whether a startup entry is turned off.
const RUN_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Called by the uninstaller, which only removes the install folder and shortcuts. Clips and
/// settings are kept elsewhere and stay.
pub fn remove_startup_entry() {
    for key in [RUN_KEY, RUN_APPROVED_KEY] {
        delete_user_value(key, OLD_APP_NAME);
    }
}

fn delete_user_value(key: &str, name: &str) {
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{
        RegDeleteKeyW, RegGetValueW, RegSetKeyValueW, REG_SZ, RRF_RT_REG_SZ,
    };

    #[test]
    fn removing_a_startup_entry_leaves_the_others() {
        let key = format!(r"Software\metal-tv-test-{}", std::process::id());
        let wide_key = HSTRING::from(&key);
        let exists = |name: &str| unsafe {
            let name = HSTRING::from(name);
            RegGetValueW(HKEY_CURRENT_USER, &wide_key, &name, RRF_RT_REG_SZ, None, None, None).is_ok()
        };
        for name in ["ours", "theirs"] {
            let data = [0u16];
            let set = unsafe {
                let name = HSTRING::from(name);
                RegSetKeyValueW(HKEY_CURRENT_USER, &wide_key, &name, REG_SZ.0, Some(data.as_ptr().cast()), 2)
            };
            assert!(set.is_ok());
        }
        delete_user_value(&key, "ours");
        let left = (exists("ours"), exists("theirs"));
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &wide_key) };
        assert_eq!(left, (false, true));
    }
}
