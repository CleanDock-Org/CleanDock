//! Read-only detection of known taskbar customizers in the current session.
//! No process injection, registry modifications, elevation, or process termination.
use std::mem::size_of;
use windows::Win32::{
    Foundation::{CloseHandle, HWND},
    System::{Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId},
    UI::WindowsAndMessaging::GetWindowThreadProcessId,
};

pub(crate) fn process_name(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "taskbarx.exe" | "taskbarx configurator.exe" => Some("TaskbarX"),
        "roundedtb.exe" => Some("RoundedTB"),
        "translucenttb.exe" => Some("TranslucentTB"),
        "startallbackcfg.exe" => Some("StartAllBack"),
        "start11config.exe" | "start11.exe" | "start11_64.exe" => Some("Start11"),
        "ep_gui.exe" | "ep_setup.exe" => Some("ExplorerPatcher"),
        "windhawk.exe" | "windhawk-engine.exe" => Some("Windhawk (check installed mods)"),
        _ => None,
    }
}

fn module_name(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("ep_taskbar.") && lower.ends_with(".dll") {
        return Some("ExplorerPatcher");
    }
    match lower.as_str() {
        "explorerpatcher.amd64.dll" | "explorerpatcher.arm64.dll" => Some("ExplorerPatcher"),
        "startallbackx64.dll" | "startisback64.dll" => Some("StartAllBack"),
        "start11_64.dll" | "start11.dll" => Some("Start11"),
        "windhawk.dll" | "windhawk-mod-engine.dll" => Some("Windhawk (check installed mods)"),
        _ => None,
    }
}

fn name_from_wide(name: &[u16]) -> String {
    let end = name.iter().position(|&ch| ch == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

/// Scan names only. The snapshot handles are closed even if enumeration fails.
/// None means an unavailable scan, not proof that no customizers are running.
pub(super) fn processes() -> Option<Vec<&'static str>> {
    // SAFETY: each entry is initialized with its documented size; snapshots
    // and output pointers are valid for the corresponding synchronous calls.
    unsafe {
        let mut session = 0;
        ProcessIdToSessionId(std::process::id(), &mut session).ok()?;
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Vec::new();
        let first = Process32FirstW(snapshot, &mut entry);
        if first.is_ok() {
            loop {
                if let Some(name) = process_name(&name_from_wide(&entry.szExeFile)) {
                    let mut other_session = 0;
                    if ProcessIdToSessionId(entry.th32ProcessID, &mut other_session).is_ok()
                        && other_session == session
                    {
                        found.push(name);
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        first.ok()?;
        Some(found)
    }
}

/// Restrict module enumeration to the actual Windows taskbar host.
/// A generic DLL name such as dxgi.dll is intentionally not treated as evidence.
pub(super) fn explorer_modules(shell: isize) -> Option<Vec<&'static str>> {
    // SAFETY: the shell handle came from FindWindowW; check its PID before
    // creating a read-only module snapshot. Every acquired handle is closed.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(HWND(shell as *mut _), Some(&mut pid)) == 0 || pid == 0 {
            return None;
        }
        // The loader can change while taking a snapshot; retry a bounded number
        // of times on this worker, never on the rendering thread.
        let snapshot = (0..3).find_map(|_| {
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid).ok()
        })?;
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Vec::new();
        let first = Module32FirstW(snapshot, &mut entry);
        if first.is_ok() {
            loop {
                if let Some(name) = module_name(&name_from_wide(&entry.szModule)) {
                    found.push(name);
                }
                if Module32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        first.ok()?;
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_require_specific_matches() {
        assert_eq!(process_name("TRANSLUCENTTB.EXE"), Some("TranslucentTB"));
        assert_eq!(process_name("NotTaskbarX.exe"), None);
        assert_eq!(
            module_name("ExplorerPatcher.amd64.dll"),
            Some("ExplorerPatcher")
        );
        assert_eq!(module_name("ep_taskbar.7.dll"), Some("ExplorerPatcher"));
        assert_eq!(module_name("dxgi.dll"), None);
        assert_eq!(module_name("unrelated.dll"), None);
    }
}
