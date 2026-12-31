//! The app's part of uploading to Google Drive: signing in and out, asking for a clip, and knowing
//! what's there. The recorder does the uploading.

use crate::ipc_client::BackgroundDaemonClient;
use crate::win_shell::open_url;
use metal_cloud::secrets::{SecretKind, SecretStore};
use metal_cloud::signin;
use metal_cloud::state::{state_path, CloudState};
use metal_core::ipc::{IpcRequest, IpcResponse};
use metal_core::models::{ClipMetadata, DriveActivity, DriveStatus};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

pub type SignIn =
    fn(&SecretStore, &dyn Fn(&str) -> Result<(), String>, &dyn Fn() -> bool) -> Result<(), String>;

/// Signing in, on its own thread.
struct Waiting {
    cancelled: Arc<AtomicBool>,
    result: Receiver<Result<(), String>>,
}

/// What the library shows on a clip while Google Drive is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveBadge {
    Waiting,
    Uploading { percent: u8 },
    Done,
    Failed,
}

pub struct DriveLink {
    /// Whether this copy was built with what signing in needs.
    pub available: bool,
    /// A sign-in is kept on this PC. Whether it still works is in `DriveStatus`.
    pub connected: bool,
    pub cloud: CloudState,
    cloud_path: PathBuf,
    /// The `DriveStatus::version` that `cloud` reflects.
    version: u64,
    /// ID of the clip that's uploading now, and how far it is.
    uploading: Option<(String, u8)>,
    /// Replaced in tests.
    pub sign_in: SignIn,
    waiting: Option<Waiting>,
    /// How connecting or disconnecting went.
    pub message: Option<String>,
    /// What stopped the uploads, once the user has been told.
    problem: Option<String>,
    /// The same for what was asked for on the phone.
    phone_problem: Option<String>,
    adding: Option<Receiver<Result<IpcResponse, String>>>,
}

impl DriveLink {
    pub fn new(config_path: &Path, secrets: &SecretStore) -> Self {
        let cloud_path = state_path(config_path);
        let mut link = Self {
            available: signin::is_available(),
            connected: false,
            cloud: CloudState::load(&cloud_path).unwrap_or_default(),
            cloud_path,
            version: 0,
            uploading: None,
            sign_in: signin::sign_in,
            waiting: None,
            message: None,
            problem: None,
            phone_problem: None,
            adding: None,
        };
        link.refresh(secrets);
        link
    }

    /// Looks up whether there's a sign-in. Reads Credential Manager and contacts nobody.
    pub fn refresh(&mut self, secrets: &SecretStore) {
        self.connected = matches!(secrets.load(SecretKind::GoogleDrive), Ok(Some(_)));
    }

    /// Whether the browser has the sign-in page open.
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn is_adding(&self) -> bool {
        self.adding.is_some()
    }

    /// Whether the whole clip is on some account's Drive, also after disconnecting.
    pub fn has_copy(&self, clip_id: &str) -> bool {
        self.cloud.accounts.values().any(|a| a.clips.get(clip_id).is_some_and(|c| c.done))
    }

    /// `None` for a clip that isn't going to upload.
    pub fn badge(&self, clip: &ClipMetadata) -> Option<DriveBadge> {
        match &self.uploading {
            Some((id, percent)) if *id == clip.id => Some(DriveBadge::Uploading { percent: *percent }),
            _ if self.cloud.has_video(&clip.id) => Some(DriveBadge::Done),
            _ if self.cloud.has_failed(clip) => Some(DriveBadge::Failed),
            _ => self.cloud.is_waiting(clip).then_some(DriveBadge::Waiting),
        }
    }

    /// Opens Google's page in the browser and waits for the user on another thread.
    pub fn connect(&mut self, secrets: &SecretStore, ctx: &egui::Context) {
        if self.is_waiting() {
            return;
        }
        self.message = None;
        let cancelled = Arc::new(AtomicBool::new(false));
        let (tx, result) = channel();
        self.waiting = Some(Waiting { cancelled: Arc::clone(&cancelled), result });
        let (sign_in, secrets, ctx) = (self.sign_in, secrets.clone(), ctx.clone());
        std::thread::spawn(move || {
            // Opening a page can need it, depending on the browser.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            // Its own error could contain the address.
            let open = |url: &str| open_url(url).map_err(|_| "Your browser couldn't be opened.".to_owned());
            let mut result = sign_in(&secrets, &open, &|| !cancelled.load(Ordering::Relaxed));
            // Cancelled at the last moment, so it shouldn't stay.
            if result.is_ok() && cancelled.load(Ordering::Relaxed) {
                result = secrets.delete(SecretKind::GoogleDrive);
            }
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn cancel(&self) {
        if let Some(waiting) = &self.waiting {
            waiting.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn disconnect(&mut self, secrets: &SecretStore, ipc: &BackgroundDaemonClient) {
        self.message = Some(match secrets.delete(SecretKind::GoogleDrive) {
            Ok(()) => "Disconnected. What's on Google Drive stays there.".into(),
            Err(e) => e,
        });
        self.refresh(secrets);
        ipc.send_async(IpcRequest::DriveChanged);
    }

    /// Asks the recorder to upload a clip. `poll` says how that went.
    pub fn upload(&mut self, ipc: &BackgroundDaemonClient, path: PathBuf) {
        self.adding = Some(ipc.ask(IpcRequest::UploadClip { path }));
    }

    /// Follows the sign-in and the recorder. Returns something the user should hear, wherever they
    /// are in the app.
    pub fn poll(
        &mut self,
        online: bool,
        status: &DriveStatus,
        secrets: &SecretStore,
        ipc: &BackgroundDaemonClient,
    ) -> Option<String> {
        let ended = self.waiting.as_ref().and_then(|w| match w.result.try_recv() {
            Err(TryRecvError::Empty) => None,
            result => {
                let result = result.unwrap_or_else(|_| Err("Signing in didn't work. Try again.".into()));
                Some((w.cancelled.load(Ordering::Relaxed), result))
            }
        });
        if let Some((cancelled, result)) = ended {
            self.waiting = None;
            self.message = result.err().filter(|_| !cancelled);
            self.refresh(secrets);
            ipc.send_async(IpcRequest::DriveChanged);
        }

        self.uploading = match &status.activity {
            DriveActivity::Uploading { percent, clip, .. } if online => Some((clip.clone(), *percent)),
            _ => None,
        };
        let mut notice = None;
        if online {
            if status.version != self.version {
                self.version = status.version;
                if let Ok(cloud) = CloudState::load(&self.cloud_path) {
                    self.cloud = cloud;
                }
            }
            let problem = match &status.activity {
                DriveActivity::SignedOut => Some(
                    "Uploads to Google Drive stopped, because the sign-in no longer works. Connect \
                     again in Settings > Sharing."
                        .to_owned(),
                ),
                DriveActivity::Stopped { why } => Some(format!("Uploads to Google Drive stopped. {why}")),
                _ => None,
            };
            if problem != self.problem {
                notice.clone_from(&problem);
                self.problem = problem;
            }
            if status.phone_problem != self.phone_problem {
                self.phone_problem.clone_from(&status.phone_problem);
                notice = status.phone_problem.clone().or(notice);
            }
        }

        let answer = match self.adding.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return notice,
            Some(answer) => answer,
        };
        self.adding = None;
        Some(match answer {
            Ok(Ok(IpcResponse::Error { message })) => format!("This clip can't be uploaded: {message}"),
            Ok(Ok(_)) => match &status.activity {
                DriveActivity::SignedOut => {
                    "Added, but the Google sign-in no longer works. Connect again in Settings > Sharing."
                        .into()
                }
                DriveActivity::Stopped { why } => format!("Added, but uploads have stopped. {why}"),
                DriveActivity::Waiting { why } => {
                    format!("Added to your Google Drive uploads. Waiting {why}.")
                }
                _ => "Added to your Google Drive uploads.".into(),
            },
            _ => "The recorder can't be reached, so this clip isn't uploaded. Restart Metal TV and try \
                  again."
                .into(),
        })
    }
}
