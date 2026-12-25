//! Finds the voice chat program whose sound gets its own track.

use metal_core::config::{voice_app_label, COMMON_VOICE_APPS};
use metal_core::models::{VoiceAppTarget, WindowTarget};
use std::collections::HashSet;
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
pub fn find_voice_app<'a, S: AsRef<str>>(
    processes: &[Process],
    apps: &'a [S],
) -> Option<(u32, &'a str)> {
    apps.iter().find_map(|app| {
        let app = app.as_ref();
        let process = processes.iter().find(|p| p.exe.eq_ignore_ascii_case(app))?;
        Some((root_process(processes, process.pid), app))
    })
}

/// System and Metal TV executables excluded from the voice app picker.
const EXCLUDED_EXES: &[&str] = &[
    "metal-ui.exe",
    "metal-daemon.exe",
    "metal-toast.exe",
    "svchost.exe",
    "explorer.exe",
    "applicationframehost.exe",
    "textinputhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
    "lockapp.exe",
    "systemsettings.exe",
    "dwm.exe",
    "csrss.exe",
    "winlogon.exe",
    "runtimebroker.exe",
    "sihost.exe",
    "ctfmon.exe",
    "taskmgr.exe",
    "conhost.exe",
    "openconsole.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "widgets.exe",
    "gamebar.exe",
    "screenclippinghost.exe",
    "snippingtool.exe",
    "msiexec.exe",
    "dllhost.exe",
    "rundll32.exe",
];

/// Additional voice chat executables detected when running (e.g. minimized to tray).
const EXTRA_KNOWN_VOICE_EXES: &[&str] = &[
    "Vesktop.exe",
    "ts3client_win32.exe",
    "Teams.exe",
    "SkypeApp.exe",
    "Ventrilo.exe",
    "Revolt.exe",
    "Signal.exe",
    "Viber.exe",
    "CiscoCollabHost.exe",
    "Battle.net.exe",
];

fn is_excluded_voice_exe(exe: &str) -> bool {
    let trimmed = exe.trim();
    trimmed.is_empty()
        || EXCLUDED_EXES
            .iter()
            .any(|&excluded| trimmed.eq_ignore_ascii_case(excluded))
}

/// Builds deduplicated voice app choices from open windows, running processes, and common voice apps.
/// Running known voice apps come first, then other running windowed apps alphabetically, then
/// common voice apps that aren't currently open.
pub fn collect_voice_apps(windows: &[WindowTarget], processes: &[Process]) -> Vec<VoiceAppTarget> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut running_known = Vec::new();

    for &known in COMMON_VOICE_APPS.iter().chain(EXTRA_KNOWN_VOICE_EXES.iter()) {
        if processes.iter().any(|p| p.exe.eq_ignore_ascii_case(known))
            && seen.insert(known.to_ascii_lowercase())
        {
            running_known.push(VoiceAppTarget {
                exe: known.to_string(),
                label: voice_app_label(known),
                running: true,
            });
        }
    }

    let mut running_other = Vec::new();
    for win in windows {
        let exe = win.exe.trim();
        if is_excluded_voice_exe(exe) {
            continue;
        }
        if seen.insert(exe.to_ascii_lowercase()) {
            running_other.push(VoiceAppTarget {
                exe: exe.to_string(),
                label: voice_app_label(exe),
                running: true,
            });
        }
    }
    running_other.sort_by(|a, b| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a.exe.to_lowercase().cmp(&b.exe.to_lowercase()))
    });

    let mut not_running = Vec::new();
    for &exe in COMMON_VOICE_APPS {
        if seen.insert(exe.to_ascii_lowercase()) {
            not_running.push(VoiceAppTarget {
                exe: exe.to_string(),
                label: voice_app_label(exe),
                running: false,
            });
        }
    }

    running_known.extend(running_other);
    running_known.extend(not_running);
    running_known
}

/// Enumerates voice app choices on this machine using the already-enumerated open windows.
pub fn enumerate_voice_apps(windows: &[WindowTarget]) -> Vec<VoiceAppTarget> {
    collect_voice_apps(windows, &running_processes())
}
