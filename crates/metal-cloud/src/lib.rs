//! Everything that goes onto the network, shared by the app and the recorder: the HTTP client,
//! the stored secrets, and the user's own Google Drive.

pub mod details;
pub mod drive;
pub mod http;
pub mod secrets;
pub mod signin;
pub mod state;
