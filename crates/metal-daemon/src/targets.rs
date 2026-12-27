use crate::monitor_names::monitor_names;
use crate::voice_app::{running_processes, Process};
use crate::wgc::CaptureTarget;
use metal_core::games::GameDetector;
use metal_core::models::{CaptureSource, CaptureTargets, DisplayTarget, WindowTarget};
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, CloseHandle, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR,
    MONITORINFOEXW,
};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenElevation,
    TokenIntegrityLevel, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    GWL_EXSTYLE, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};

const EXCLUDED_CLASSES: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "DV2ControlHost",
    "MsgrIMEWindowClass",
    "SysShadow",
    "Button",
];

fn utf16_slice_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

pub fn query_window_exe_path(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_handle);
        if ok && len > 0 {
            return Some(String::from_utf16_lossy(&buf[..len as usize]));
        }
    }
    None
}

fn exe_basename(path_or_name: &str) -> String {
    Path::new(path_or_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path_or_name)
        .to_string()
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    hr.is_ok() && cloaked != 0
}

fn format_window_label(title: &str, exe: &str) -> String {
    let max_title = 48;
    let clean_title: String = if title.chars().count() > max_title {
        let mut t: String = title.chars().take(max_title - 1).collect();
        t.push('…');
        t
    } else {
        title.to_string()
    };
    if exe.is_empty() {
        clean_title
    } else {
        format!("{clean_title} — {exe}")
    }
}

/// An open top-level window with layout info needed to pick the active game in Auto-Detect mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowCandidate {
    pub target: WindowTarget,
    pub width: u32,
    pub height: u32,
    pub minimized: bool,
}

impl WindowCandidate {
    pub fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    pub fn has_capturable_size(&self) -> bool {
        self.width >= 64 && self.height >= 64
    }
}

/// Resolves a window's executable basename from `QueryFullProcessImageNameW`, falling back to a
/// Toolhelp32 process snapshot when an anti-cheat or protected process denies `OpenProcess`.
pub fn resolve_exe_for_pid(
    pid: u32,
    queried_path: Option<String>,
    processes: &[Process],
) -> String {
    if let Some(path) = queried_path.filter(|p| !p.trim().is_empty()) {
        return exe_basename(&path);
    }
    processes
        .iter()
        .find(|p| p.pid == pid && !p.exe.trim().is_empty())
        .map(|p| exe_basename(&p.exe))
        .unwrap_or_default()
}

struct EnumWindowsCtx<'a> {
    own_pid: u32,
    detector: &'a GameDetector,
    /// Loaded lazily only if `OpenProcess` is denied for a visible window.
    processes: Option<Vec<Process>>,
    out: Vec<WindowCandidate>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumWindowsCtx<'_>);

    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.own_pid {
        return BOOL(1);
    }

    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }

    if is_cloaked(hwnd) {
        return BOOL(1);
    }

    let mut class_buf = [0u16; 128];
    let class_len = GetClassNameW(hwnd, &mut class_buf);
    let class_name = if class_len > 0 {
        String::from_utf16_lossy(&class_buf[..class_len as usize])
    } else {
        String::new()
    };
    if EXCLUDED_CLASSES.iter().any(|&c| c == class_name) {
        return BOOL(1);
    }

    let minimized = IsIconic(hwnd).as_bool();
    let mut rect = RECT::default();
    let (width, height) = if GetWindowRect(hwnd, &mut rect).is_ok() {
        (
            (rect.right - rect.left).max(0) as u32,
            (rect.bottom - rect.top).max(0) as u32,
        )
    } else {
        (0, 0)
    };
    let has_size = width >= 64 && height >= 64;
    if !has_size && !minimized {
        return BOOL(1);
    }

    let title_len = GetWindowTextLengthW(hwnd);
    let mut title = if title_len > 0 {
        let mut title_buf = vec![0u16; (title_len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut title_buf);
        if copied > 0 {
            String::from_utf16_lossy(&title_buf[..copied as usize])
                .trim()
                .to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    if title.eq_ignore_ascii_case("Program Manager") {
        return BOOL(1);
    }

    let queried = query_window_exe_path(hwnd);
    let exe = if queried.is_some() {
        resolve_exe_for_pid(pid, queried, &[])
    } else {
        let procs = ctx.processes.get_or_insert_with(running_processes);
        resolve_exe_for_pid(pid, None, procs)
    };
    let known_game = ctx.detector.lookup_exe(&exe);
    let is_known_game = known_game.is_some();

    if title.is_empty() {
        if let Some(name) = known_game.filter(|_| has_size && !minimized) {
            title = name.to_string();
        } else {
            return BOOL(1);
        }
    }

    let display_label = format_window_label(&title, &exe);
    ctx.out.push(WindowCandidate {
        target: WindowTarget {
            hwnd: hwnd.0 as isize,
            title,
            exe,
            display_label,
            is_known_game,
        },
        width,
        height,
        minimized,
    });
    BOOL(1)
}

/// Enumerates visible top-level windows in Win32 Z-order (front-most first).
pub fn enumerate_window_candidates(detector: &GameDetector) -> Vec<WindowCandidate> {
    let mut ctx = EnumWindowsCtx {
        own_pid: std::process::id(),
        detector,
        processes: None,
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM((&mut ctx as *mut EnumWindowsCtx<'_>) as isize),
        );
    }
    ctx.out
}

pub fn enumerate_windows(detector: &GameDetector) -> Vec<WindowTarget> {
    let mut windows: Vec<WindowTarget> = enumerate_window_candidates(detector)
        .into_iter()
        .map(|c| c.target)
        .collect();
    windows.sort_by(|a, b| {
        b.is_known_game
            .cmp(&a.is_known_game)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    windows
}

unsafe extern "system" fn enum_monitors_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<DisplayTarget>);

    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(hmonitor, &mut mi.monitorInfo as *mut _).as_bool() {
        return BOOL(1);
    }

    let device_name = utf16_slice_to_string(&mi.szDevice);
    let rc = mi.monitorInfo.rcMonitor;
    let width = (rc.right - rc.left).max(0) as u32;
    let height = (rc.bottom - rc.top).max(0) as u32;
    let is_primary = (mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

    let mut friendly_name = String::new();
    let device_wide: Vec<u16> = device_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut dd = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    if EnumDisplayDevicesW(PCWSTR(device_wide.as_ptr()), 0, &mut dd, 0).as_bool() {
        friendly_name = utf16_slice_to_string(&dd.DeviceString);
    }
    if friendly_name.is_empty() {
        friendly_name = device_name.clone();
    }

    out.push(DisplayTarget {
        hmonitor: hmonitor.0 as isize,
        index: 0,
        device_name,
        friendly_name,
        width,
        height,
        is_primary,
        display_label: String::new(),
    });
    BOOL(1)
}

pub fn enumerate_displays() -> Vec<DisplayTarget> {
    let mut out: Vec<DisplayTarget> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitors_proc),
            LPARAM((&mut out as *mut Vec<DisplayTarget>) as isize),
        );
    }
    out.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.device_name.cmp(&b.device_name))
    });
    let mut names = monitor_names();
    for (idx, d) in out.iter_mut().enumerate() {
        if let Some(name) = names.remove(&d.device_name) {
            d.friendly_name = name;
        }
        d.index = (idx + 1) as u32;
        let primary_tag = if d.is_primary { " • Primary" } else { "" };
        d.display_label = format!(
            "Display {} — {} ({}×{}){}",
            d.index, d.friendly_name, d.width, d.height, primary_tag
        );
    }
    out
}

pub fn enumerate_targets(detector: &GameDetector) -> CaptureTargets {
    let windows = enumerate_windows(detector);
    let displays = enumerate_displays();
    let microphones = crate::wasapi::enumerate_microphones();
    let voice_apps = crate::voice_app::enumerate_voice_apps(&windows);
    CaptureTargets {
        windows,
        displays,
        microphones,
        voice_apps,
        webcams: crate::camera::list_cameras(),
    }
}

/// A capture source that's on screen and ready to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    pub target: CaptureTarget,
    pub label: String,
    /// What clips are filed under. `None` for a display, which can show anything.
    pub game: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Ready(ResolvedSource),
    /// The chosen source isn't available. Completes "Waiting for …": `Discord to open`.
    Waiting(String),
}

/// Readable app name from an executable: `Discord.exe` → `Discord`, `brave.exe` → `Brave`.
pub fn app_name(exe: &str, title: &str) -> String {
    let base = exe_basename(exe);
    let stem = base
        .strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".EXE"))
        .unwrap_or(&base);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => title.to_string(),
    }
}

/// Finds a saved window among the open ones. Window handles don't survive an app restart and are
/// eventually reused, so the handle only counts together with the program. After that comes the
/// same title, then any window of the same program that `usable` accepts.
pub fn match_saved_window<'a>(
    (hwnd, title, exe): (isize, &str, &str),
    windows: &'a [WindowTarget],
    usable: impl Fn(&WindowTarget) -> bool,
) -> Option<&'a WindowTarget> {
    let same_app: Vec<&WindowTarget> = windows
        .iter()
        .filter(|w| w.exe.eq_ignore_ascii_case(exe))
        .collect();
    let exact = same_app
        .iter()
        .find(|w| w.hwnd == hwnd)
        .or_else(|| same_app.iter().find(|w| w.title == title));
    match exact {
        Some(w) => Some(w),
        // Without a program name there's nothing left to tell windows apart by.
        None if exe.is_empty() => None,
        None => same_app.into_iter().find(|w| usable(w)),
    }
}

fn is_minimized(w: &WindowTarget) -> bool {
    is_window_minimized(w.hwnd)
}

pub fn is_window_minimized(hwnd: isize) -> bool {
    unsafe { IsIconic(HWND(hwnd as *mut std::ffi::c_void)).as_bool() }
}

/// ID of the process a window belongs to.
pub fn window_process(hwnd: isize) -> Option<u32> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut std::ffi::c_void), Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// High integrity RID (`SECURITY_MANDATORY_HIGH_RID`, Administrator).
const HIGH_INTEGRITY_RID: u32 = 0x3000;
/// Win32 `STILL_ACTIVE` exit code for a running process.
const STILL_ACTIVE: u32 = 259;

/// Checks whether a Win32 access token is elevated (Administrator / High integrity or above).
fn is_token_elevated(token: HANDLE) -> bool {
    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    if ok.is_ok() && elevation.TokenIsElevated != 0 {
        return true;
    }

    let mut label_len = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut label_len) };
    if label_len == 0 {
        return false;
    }
    let mut buf = vec![0u8; label_len as usize];
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buf.as_mut_ptr().cast()),
            label_len,
            &mut label_len,
        )
    };
    if ok.is_err() || (label_len as usize) < std::mem::size_of::<TOKEN_MANDATORY_LABEL>() {
        return false;
    }
    unsafe {
        let label = &*(buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>());
        let sid = label.Label.Sid;
        if sid.0.is_null() {
            return false;
        }
        let count_ptr = GetSidSubAuthorityCount(sid);
        if count_ptr.is_null() || *count_ptr == 0 {
            return false;
        }
        let rid_ptr = GetSidSubAuthority(sid, u32::from(*count_ptr - 1));
        !rid_ptr.is_null() && *rid_ptr >= HIGH_INTEGRITY_RID
    }
}

/// Whether the current process is running elevated as Administrator.
pub fn is_current_process_elevated() -> bool {
    let mut token = HANDLE::default();
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let elevated = is_token_elevated(token);
        let _ = CloseHandle(token);
        elevated
    }
}

/// Whether `pid` is verified to be running elevated as Administrator.
/// Returns `false` when token access is denied so protected non-admin games never false-positive.
pub fn is_process_elevated(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut token = HANDLE::default();
        let elevated = if OpenProcessToken(proc_handle, TOKEN_QUERY, &mut token).is_ok() {
            let result = is_token_elevated(token);
            let _ = CloseHandle(token);
            result
        } else {
            false
        };
        let _ = CloseHandle(proc_handle);
        elevated
    }
}

/// Whether the process owning `hwnd` is running elevated as Administrator.
pub fn is_window_elevated(hwnd: isize) -> bool {
    window_process(hwnd).is_some_and(is_process_elevated)
}

/// Whether `pid` is still running.
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut exit_code = 0u32;
        let alive =
            GetExitCodeProcess(proc_handle, &mut exit_code).is_ok() && exit_code == STILL_ACTIVE;
        let _ = CloseHandle(proc_handle);
        alive
    }
}

fn window_source(w: &WindowTarget, detector: &GameDetector, prefix: &str) -> ResolvedSource {
    let known = detector.lookup_exe(&w.exe);
    let game = known.map_or_else(|| app_name(&w.exe, &w.title), str::to_string);
    // Auto-detect uses the canonical game title so the status pill stays concise and readable.
    let label = if !prefix.is_empty() && known.is_some() {
        format!("{prefix}{game}")
    } else {
        format!("{prefix}{}", w.display_label)
    };
    ResolvedSource {
        target: CaptureTarget::Window(w.hwnd),
        label,
        game: Some(game),
    }
}

fn foreground_window_hwnd() -> Option<isize> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.0.is_null()).then_some(hwnd.0 as isize)
}

/// Picks the best running game from Z-ordered candidates (front-most first):
/// 1. The foreground known game, if usable.
/// 2. Otherwise the front-most usable known game in Z-order (preferring the largest window when
///    that game has multiple visible windows, such as a dialog alongside the main viewport).
/// 3. If a known game is open but minimized (e.g. Alt-Tabbed out of exclusive fullscreen),
///    reports it as waiting to be restored instead of claiming no game is open.
pub fn resolve_auto_candidates(
    candidates: &[WindowCandidate],
    foreground_hwnd: Option<isize>,
    detector: &GameDetector,
) -> Resolution {
    let usable: Vec<&WindowCandidate> = candidates
        .iter()
        .filter(|c| c.target.is_known_game && !c.minimized && c.has_capturable_size())
        .collect();

    if let Some(fg) = foreground_hwnd {
        if let Some(active) = usable.iter().find(|c| c.target.hwnd == fg) {
            return Resolution::Ready(window_source(&active.target, detector, "Auto • "));
        }
    }

    if let Some(&top) = usable.first() {
        let mut best = top;
        if !top.target.exe.is_empty() {
            for &cand in &usable[1..] {
                if cand.target.exe.eq_ignore_ascii_case(&top.target.exe)
                    && cand.area() > best.area()
                {
                    best = cand;
                }
            }
        }
        return Resolution::Ready(window_source(&best.target, detector, "Auto • "));
    }

    if let Some(min_game) = candidates
        .iter()
        .find(|c| c.target.is_known_game && c.minimized)
    {
        let name = detector
            .lookup_exe(&min_game.target.exe)
            .map_or_else(|| app_name(&min_game.target.exe, &min_game.target.title), str::to_string);
        return Resolution::Waiting(format!("{name} to be restored"));
    }

    Resolution::Waiting("a game to open".into())
}

/// Finds what to record for a configured `CaptureSource`. A missing window or game is reported as
/// such; it's never replaced with the whole screen.
pub fn resolve_capture_source(source: &CaptureSource, detector: &GameDetector) -> Resolution {
    match source {
        CaptureSource::Window { hwnd, title, exe } => {
            let windows = enumerate_windows(detector);
            match match_saved_window((*hwnd, title, exe), &windows, |w| !is_minimized(w)) {
                Some(w) if !is_minimized(w) => {
                    Resolution::Ready(window_source(w, detector, ""))
                }
                found => {
                    let name = detector
                        .lookup_exe(exe)
                        .map_or_else(|| app_name(exe, title), str::to_string);
                    let what = if found.is_some() { "to be restored" } else { "to open" };
                    Resolution::Waiting(format!("{name} {what}"))
                }
            }
        }
        CaptureSource::Display {
            device_name,
            friendly_name,
            width,
            height,
            is_primary,
        } => {
            let target = enumerate_displays()
                .iter()
                .find(|d| d.device_name == *device_name)
                .map(|d| (CaptureTarget::Display(d.hmonitor), d.friendly_name.clone()));
            // Another display could be showing anything, so don't stand in with the primary one.
            let Some((target, friendly_name)) = target else {
                return Resolution::Waiting(format!("{friendly_name} to be connected"));
            };
            let primary_tag = if *is_primary { " • Primary" } else { "" };
            Resolution::Ready(ResolvedSource {
                target,
                label: format!("{friendly_name} ({width}×{height}){primary_tag}"),
                game: None,
            })
        }
        // Only ever a game. With none open there's nothing the user asked to record.
        CaptureSource::Auto => resolve_auto_candidates(
            &enumerate_window_candidates(detector),
            foreground_window_hwnd(),
            detector,
        ),
    }
}

/// The active known game with a window on screen, if any.
pub fn find_running_game(detector: &GameDetector) -> Option<ResolvedSource> {
    match resolve_auto_candidates(
        &enumerate_window_candidates(detector),
        foreground_window_hwnd(),
        detector,
    ) {
        Resolution::Ready(source) => Some(source),
        Resolution::Waiting(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_elevation_and_liveness_helpers_handle_own_and_invalid_pids() {
        let own = std::process::id();
        assert!(is_process_alive(own));
        assert!(!is_process_alive(0));
        assert_eq!(is_process_elevated(own), is_current_process_elevated());
        assert!(!is_process_elevated(0));
        assert!(!is_window_elevated(0));
    }
}
