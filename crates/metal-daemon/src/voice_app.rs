//! Finds the voice chat program whose sound gets its own track.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

pub fn running_processes() -> Vec<Process> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            found.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(&entry.szExeFile[..len]),
            });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// The process that started all the others of the same program. Apps like Discord play sound from
/// a child process, and Windows picks sound by process tree, so the tree has to start at the top.
pub fn root_process(processes: &[Process], pid: u32) -> u32 {
    let find = |pid: u32| processes.iter().find(|p| p.pid == pid);
    let mut root = pid;
    // Bounded because process IDs get reused, which can make parents form a loop.
    for _ in 0..processes.len() {
        let Some(process) = find(root) else { break };
        match find(process.parent) {
            Some(parent) if parent.pid != root && parent.exe.eq_ignore_ascii_case(&process.exe) => {
                root = parent.pid;
            }
            _ => break,
        }
    }
    root
}

/// Root process of the first program in `apps` that's running.
pub fn find_voice_app<'a>(processes: &[Process], apps: &'a [String]) -> Option<(u32, &'a str)> {
    apps.iter().find_map(|app| {
        let process = processes.iter().find(|p| p.exe.eq_ignore_ascii_case(app))?;
        Some((root_process(processes, process.pid), app.as_str()))
    })
}
