use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use thiserror::Error;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PRIORITY_CLASS,
};
use windows::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Error)]
pub enum JobError {
    #[error("Win32 job object error: {0}")]
    Win32(#[from] windows::core::Error),
    #[error("Process spawn error: {0}")]
    Io(#[from] std::io::Error),
}

/// Win32 Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Dropping this handle automatically terminates all assigned child processes.
pub struct JobObject {
    handle: HANDLE,
    stopped: AtomicBool,
}

unsafe impl Send for JobObject {}
unsafe impl Sync for JobObject {}

impl JobObject {
    pub fn new() -> Result<Self, JobError> {
        Self::with(JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default())
    }

    /// Whatever runs in it lets a game go first.
    pub fn in_background() -> Result<Self, JobError> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PRIORITY_CLASS;
        info.BasicLimitInformation.PriorityClass = BELOW_NORMAL_PRIORITY_CLASS.0;
        Self::with(info)
    }

    fn with(mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION) -> Result<Self, JobError> {
        unsafe {
            let handle = CreateJobObjectW(None, None)?;
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::addr_of!(info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )?;
            Ok(Self { handle, stopped: AtomicBool::new(false) })
        }
    }

    pub fn assign(&self, child: &Child) -> Result<(), JobError> {
        let raw = child.as_raw_handle();
        unsafe {
            AssignProcessToJobObject(self.handle, HANDLE(raw))?;
        }
        Ok(())
    }

    pub fn spawn_hidden(&self, cmd: &mut Command) -> Result<Child, JobError> {
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn()?;
        self.assign(&child)?;
        // Starting it can take a while, and `stop` can't reach what isn't in the job yet.
        if self.stopped.load(Ordering::SeqCst) {
            let _ = child.kill();
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
        }
        Ok(child)
    }

    /// Ends everything running in the job, also while other threads wait for it, and lets nothing
    /// new start.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        unsafe {
            let _ = TerminateJobObject(self.handle, 1);
        }
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}
