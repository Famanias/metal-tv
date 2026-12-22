use crate::engine::toast_exe;
use metal_core::config::{AppConfig, ToastCorner};
use metal_ffmpeg::job_object::JobObject;
use std::process::{Command, Stdio};

/// Starts and stops the on-screen status, which is `metal-toast.exe` running in another mode.
pub struct Hud {
    pipe: String,
    /// Closing the job ends the process, even if the recorder crashes.
    running: Option<(JobObject, ToastCorner)>,
}

impl Hud {
    /// `pipe` is where the HUD asks this recorder for its status.
    pub fn new(pipe: String) -> Self {
        Self { pipe, running: None }
    }

    /// Brings the HUD in line with the settings.
    pub fn sync(&mut self, config: &AppConfig) {
        let wanted = config.hud_enabled.then_some(config.hud_corner);
        if self.running.as_ref().map(|(_, corner)| *corner) == wanted {
            return;
        }
        self.running = None;
        let (Some(corner), Some(exe)) = (wanted, toast_exe()) else {
            return;
        };
        let mut cmd = Command::new(exe);
        cmd.args(["--hud", &self.pipe, "--corner", corner.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match JobObject::new().and_then(|job| job.spawn_hidden(&mut cmd).map(|_| job)) {
            Ok(job) => self.running = Some((job, corner)),
            Err(e) => tracing::warn!("Couldn't start the status HUD: {e}"),
        }
    }
}
