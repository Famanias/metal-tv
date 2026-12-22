use crate::engine::spawn_toast;
use metal_core::config::AppConfig;
use std::path::PathBuf;
use std::sync::Arc;

/// Folder for screenshots inside the clips folder. The library only looks at videos.
pub const SCREENSHOTS_DIR: &str = "Screenshots";

/// One captured picture, at the size of its source.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<Vec<u8>>,
}

/// A picture ready to be written without holding up the recorder.
pub struct Screenshot {
    pub frame: Frame,
    pub dest: PathBuf,
    pub game: String,
    pub config: AppConfig,
}

impl Screenshot {
    pub fn save(self) -> Result<PathBuf, String> {
        let result = self.write();
        let key = &self.config.screenshot_hotkey;
        match &result {
            Ok(()) => {
                tracing::info!("Screenshot saved: {}", self.dest.display());
                let detail = format!(
                    "{}×{} • {}",
                    self.frame.width, self.frame.height, self.game
                );
                spawn_toast(&self.config, "Screenshot Saved", &detail, key, false);
            }
            Err(e) => {
                tracing::error!("Screenshot not saved: {e}");
                spawn_toast(&self.config, "Screenshot Not Saved", e, key, true);
            }
        }
        result.map(|()| self.dest)
    }

    fn write(&self) -> Result<(), String> {
        if let Some(dir) = self.dest.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
        }
        let rgb: Vec<u8> = self
            .frame
            .bgra
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let (w, h) = (self.frame.width, self.frame.height);
        image::save_buffer(&self.dest, &rgb, w, h, image::ColorType::Rgb8).map_err(|e| {
            let _ = std::fs::remove_file(&self.dest);
            e.to_string()
        })
    }
}
