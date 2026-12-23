//! What uploading needs from the user's Google Drive. The app only ever asks for `drive.file`, so
//! it sees the files Metal TV made and nothing else.

use std::path::Path;

/// The folder on Drive that everything goes in.
pub const FOLDER_NAME: &str = "Metal TV";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveError {
    /// `on_progress` said to stop. What was sent so far is kept, and the upload can go on later.
    Cancelled,
    /// The sign-in no longer works. Only signing in again helps.
    SignedOut,
    /// Google says there's no room left.
    Full,
    /// The file or the unfinished upload isn't there any more.
    Gone,
    /// A file with this ID was already made.
    Exists,
    /// Worth trying again: no connection, or Google is busy. The text is for the user.
    Later(String),
    /// Trying again won't help. The text is for the user.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// Google's own ID for the account, which stays the same if the address changes.
    pub account: String,
    pub email: String,
    /// Bytes left. `None` if the account has no limit.
    pub free: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Video,
    /// Title, tags, note, edits and so on, as JSON.
    Details,
    /// The small preview picture, with hidden parts covered.
    Picture,
}

/// A file to make on Drive. Its ID is asked for and saved first, so trying again after a lost
/// reply gives `Exists` instead of a second copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    pub id: String,
    pub name: String,
    pub parent: String,
    /// `ClipMetadata::id` of the clip this belongs to.
    pub clip_id: String,
    pub kind: FileKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub size: u64,
    /// Lowercase hex.
    pub md5: String,
    pub trashed: bool,
}

/// The one implementation is `GoogleDrive`; tests of the upload queue use a pretend one.
pub trait Drive {
    fn about(&self) -> Result<About, DriveError>;
    /// The `FOLDER_NAME` folder this app made, or a new one.
    fn folder(&self) -> Result<String, DriveError>;
    fn new_id(&self) -> Result<String, DriveError>;
    /// `Gone` if it was deleted for good.
    fn file(&self, id: &str) -> Result<RemoteFile, DriveError>;
    /// Starts an upload and returns its address, which works like a password: never log it.
    fn start_upload(&self, file: &NewFile, size: u64) -> Result<String, DriveError>;
    /// Sends what's still missing of `path` to an address from `start_upload`, also after the
    /// program was closed. `on_progress` gets the bytes Google has so far and returns `false` to
    /// stop.
    fn upload(
        &self,
        address: &str,
        path: &Path,
        on_progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), DriveError>;
    /// Makes a small file, or replaces its contents if it's already there.
    fn put_small(&self, file: &NewFile, contents: &[u8]) -> Result<(), DriveError>;
}
