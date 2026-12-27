//! Where the webcam goes on the picture. The recorder and the settings screen both use this, so
//! what's shown while placing it is what gets recorded.

use serde::{Deserialize, Serialize};

/// Narrowest and widest the webcam can be, as a part of the picture's width.
pub const MIN_WIDTH: f32 = 0.1;
pub const MAX_WIDTH: f32 = 0.6;

/// Place and size, independent of the resolution and of the camera's shape.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebcamSpot {
    /// How far across the room that's left over: 0 is against the left edge, 1 against the right.
    pub x: f32,
    /// The same from top (0) to bottom (1).
    pub y: f32,
    /// Part of the picture's width.
    pub width: f32,
}

impl Default for WebcamSpot {
    fn default() -> Self {
        Self { x: 1.0, y: 1.0, width: 0.25 }
    }
}

impl WebcamSpot {
    /// Left, top, width and height in pixels, for a webcam of size `cam` on a picture of size
    /// `frame`. Always inside the picture and in the camera's shape, whatever the settings say.
    pub fn place(self, frame: (u32, u32), cam: (u32, u32)) -> (u32, u32, u32, u32) {
        let or = |v: f32, default: f32| if v.is_finite() { v } else { default };
        let (fw, fh) = (frame.0.max(1) as f32, frame.1.max(1) as f32);
        let shape = cam.1.max(1) as f32 / cam.0.max(1) as f32;
        let wanted = or(self.width, Self::default().width).clamp(MIN_WIDTH, MAX_WIDTH) * fw;
        let w = wanted.min(fh / shape);
        let (w, h) = (w.round().clamp(1.0, fw), (w * shape).round().clamp(1.0, fh));
        let at = |part: f32, room: f32| (or(part, 1.0).clamp(0.0, 1.0) * room).round() as u32;
        (at(self.x, fw - w), at(self.y, fh - h), w as u32, h as u32)
    }
}
