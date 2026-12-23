//! Webhook address, S3 secret key, upload token and Google sign-in, kept in Windows Credential Manager.

use metal_core::brand::APPDATA_DIR_NAME;
use metal_core::config::default_config_path;
use metal_core::share::ShareService;
use std::fmt;
use std::path::Path;
use std::time::Duration;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_MAX_CREDENTIAL_BLOB_SIZE,
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

/// Text that never shows up in debug output.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() { "Secret(empty)" } else { "Secret(hidden)" })
    }
}

/// What a secret is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    Share(ShareService),
    /// The refresh token, which keeps the user signed in.
    GoogleDrive,
}

impl From<ShareService> for SecretKind {
    fn from(service: ShareService) -> Self {
        Self::Share(service)
    }
}

#[derive(Debug, Clone)]
pub struct SecretStore {
    prefix: String,
}

impl SecretStore {
    pub fn new() -> Self {
        Self::named(APPDATA_DIR_NAME)
    }

    /// A separate set of secrets, so tests and QA runs never see or change the user's.
    pub fn named(prefix: &str) -> Self {
        Self { prefix: prefix.to_owned() }
    }

    /// The user's secrets, unless a test recorder was started with settings of its own.
    pub fn for_config(config_path: &Path) -> Self {
        if config_path == default_config_path() {
            Self::new()
        } else {
            Self::named(&format!("{APPDATA_DIR_NAME}-isolated/{}", config_path.display()))
        }
    }

    fn target(&self, kind: SecretKind) -> HSTRING {
        HSTRING::from(match kind {
            SecretKind::Share(service) => format!("{}/share/{service:?}", self.prefix),
            SecretKind::GoogleDrive => format!("{}/google-drive", self.prefix),
        })
    }

    pub fn load(&self, kind: impl Into<SecretKind>) -> Result<Option<Secret>, String> {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            match CredReadW(&self.target(kind.into()), CRED_TYPE_GENERIC, 0, &mut found) {
                Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
                Err(e) => return Err(format!("Couldn't read from Credential Manager: {e}")),
                Ok(()) => {}
            }
            let blob = match (*found).CredentialBlobSize as usize {
                0 => &[][..],
                len => std::slice::from_raw_parts((*found).CredentialBlob, len),
            };
            let secret = String::from_utf8(blob.to_vec());
            CredFree(found.cast());
            secret
                .map(|s| Some(Secret(s)))
                .map_err(|_| "The saved secret can't be read. Enter it again.".into())
        }
    }

    /// Runs `change` until it lasts. If another program changes something at the same moment,
    /// Credential Manager can undo ours without an error, measured up to 0.1 seconds later. A
    /// deleted sign-in would then be back.
    fn make_sure(
        &self,
        kind: SecretKind,
        wanted: Option<&Secret>,
        change: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        for _ in 0..10 {
            change()?;
            let mut lasts = true;
            for _ in 0..6 {
                std::thread::sleep(Duration::from_millis(40));
                lasts = lasts && self.load(kind)?.as_ref() == wanted;
            }
            if lasts {
                return Ok(());
            }
        }
        Err("Credential Manager didn't keep the change. Try again.".into())
    }

    pub fn save(&self, kind: impl Into<SecretKind>, secret: &Secret) -> Result<(), String> {
        let kind = kind.into();
        let mut blob = secret.0.clone().into_bytes();
        if blob.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err("That's too long to be a key or token".into());
        }
        let target = self.target(kind);
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr().cast_mut()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        self.make_sure(kind, Some(secret), || {
            unsafe { CredWriteW(&credential, 0) }
                .map_err(|e| format!("Couldn't save to Credential Manager: {e}"))
        })
    }

    pub fn delete(&self, kind: impl Into<SecretKind>) -> Result<(), String> {
        let kind = kind.into();
        self.make_sure(kind, None, || {
            match unsafe { CredDeleteW(&self.target(kind), CRED_TYPE_GENERIC, 0) } {
                Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => {
                    Err(format!("Couldn't remove it from Credential Manager: {e}"))
                }
                _ => Ok(()),
            }
        })
    }
}

impl Default for SecretStore {
    fn default() -> Self {
        Self::new()
    }
}
