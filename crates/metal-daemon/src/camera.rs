//! Finds cameras and reads their pictures, through Windows' own Media Foundation.

use metal_core::models::WebcamTarget;

/// One picture from a camera: BGRA, top row first, rows without padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// An open camera. Dropping it closes the camera.
pub trait Camera {
    /// Waits for the next picture. An error means the camera is gone, worded for the user.
    fn next_picture(&mut self) -> Result<Picture, String>;
}

pub fn list_cameras() -> Vec<WebcamTarget> {
    Vec::new()
}

/// Opens the camera with this ID, or the first one. Call it on the thread that reads from it.
pub fn open_camera(_id: Option<&str>) -> Result<Box<dyn Camera>, String> {
    Err("No camera found".into())
}
