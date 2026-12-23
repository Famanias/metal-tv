//! Signing in to Google in the user's own browser. The app does this; the recorder only uses the
//! sign-in that was saved.

/// Whether this copy was built with a Google client, without which signing in isn't possible.
pub fn is_available() -> bool {
    client().is_some()
}

/// Google's ID and "secret" for this program. Google doesn't treat a desktop program's as
/// confidential, but the repository is public, so they're passed in when building.
pub(crate) fn client() -> Option<(&'static str, &'static str)> {
    let id = option_env!("GOOGLE_PC_CLIENT_ID").filter(|v| !v.is_empty())?;
    let secret = option_env!("GOOGLE_PC_CLIENT_SECRET").filter(|v| !v.is_empty())?;
    Some((id, secret))
}

// ---- STUB: `feat/drive-client` has the real one. Take that whole file when merging. ----

/// Signs in with Google in the user's browser, and keeps the sign-in in `secrets`.
pub fn sign_in(
    _secrets: &crate::secrets::SecretStore,
    _open_browser: &dyn Fn(&str) -> Result<(), String>,
    _keep_waiting: &dyn Fn() -> bool,
) -> Result<(), String> {
    Err("Signing in to Google isn't built yet.".into())
}
