//! Read-only taskbar compatibility observations. These are not a safety verdict.
//! No injection, registry changes, elevation, executable loading or termination.
use crate::bus::Event;
use std::{
    collections::HashMap,
    ffi::{c_void, OsString},
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    },
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{HRESULT, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES, HWND},
        Storage::FileSystem::{GetDriveTypeW, FILE_ATTRIBUTE_REPARSE_POINT},
        System::{
            Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId,
            SystemInformation::GetWindowsDirectoryW,
        },
        UI::WindowsAndMessaging::GetWindowThreadProcessId,
    },
};

// The documented winver.h ABI keeps the version-resource calls independent of
// windows-rs wrapper signature changes. These calls read resources, not code.
#[link(name = "version")]
extern "system" {
    fn GetFileVersionInfoSizeW(filename: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(filename: *const u16, handle: u32, len: u32, data: *mut c_void) -> i32;
    fn VerQueryValueW(
        data: *const c_void,
        sub_block: *const u16,
        value: *mut *mut c_void,
        len: *mut u32,
    ) -> i32;
}

const MAX_VERSION_BYTES: usize = 256 * 1024;
const MAX_CACHE_ENTRIES: usize = 4096;
const CACHE_TTL: Duration = Duration::from_secs(180);
const SCAN_INTERVAL: Duration = Duration::from_secs(30);
static REFRESH: AtomicBool = AtomicBool::new(true);

/// Only these allowlisted product names and aggregate coverage are sent to the UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub found: Vec<&'static str>,
    pub limited: bool,
    pub unidentified_external_modules: bool,
}

impl Report {
    fn finish(&mut self) {
        self.found.sort_unstable();
        self.found.dedup();
    }
}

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

fn product_name(name: &str) -> Option<&'static str> {
    match name.trim_matches('\0').trim().to_ascii_lowercase().as_str() {
        "taskbarx" | "taskbarx configurator" => Some("TaskbarX"),
        "roundedtb" => Some("RoundedTB"),
        "translucenttb" => Some("TranslucentTB"),
        "startallback" | "startisback" => Some("StartAllBack"),
        "start11" | "stardock start11" => Some("Start11"),
        "explorerpatcher" => Some("ExplorerPatcher"),
        "windhawk" => Some("Windhawk (check installed mods)"),
        _ => None,
    }
}

fn path_name(path: &Path) -> Option<&'static str> {
    // Exact names/components only: unrelated files such as NotTaskbarX.dll
    // and generic proxy DLL names are not sufficient evidence.
    let file = path.file_name()?.to_str()?;
    process_name(file)
        .or_else(|| module_name(file))
        .or_else(|| {
            path.parent()?
                .components()
                .find_map(|component| match component {
                    Component::Normal(name) => product_name(name.to_str()?),
                    _ => None,
                })
        })
}

fn name_from_wide(name: &[u16]) -> String {
    let end = name.iter().position(|&ch| ch == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

fn local_regular_image(path: &Path) -> Option<()> {
    let value = path.to_str()?;
    let bytes = value.as_bytes();
    // Do not inspect network/mapped drives, device paths or paths requiring
    // traversal. Check each ancestor before touching the image itself.
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || bytes[2] != b'\\'
        || value
            .split(['\\', '/'])
            .any(|part| part == "." || part == "..")
    {
        return None;
    }
    let root: Vec<u16> = value[..3].encode_utf16().chain(Some(0)).collect();
    // SAFETY: the root is an absolute, NUL-terminated drive root.
    if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != 3 {
        // DRIVE_FIXED, as defined by the documented GetDriveTypeW API.
        return None;
    }
    let ancestors: Vec<_> = path
        .ancestors()
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    for ancestor in ancestors.into_iter().rev() {
        let metadata = std::fs::symlink_metadata(ancestor).ok()?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return None;
        }
        if ancestor == path && !metadata.is_file() {
            return None;
        }
    }
    Some(())
}

/// Query a resource field; validate that the returned pointer and length stay
/// inside the owned allocation before taking a slice. No raw paths leave here.
fn version_field<'a>(block: &'a [u8], key: &str, wide_string: bool) -> Option<&'a [u8]> {
    let key: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let mut value = std::ptr::null_mut();
    let mut len = 0;
    // SAFETY: a successfully initialized version block and NUL-terminated key
    // remain alive through the call; outputs point to initialized variables.
    if unsafe { VerQueryValueW(block.as_ptr().cast(), key.as_ptr(), &mut value, &mut len) } == 0 {
        return None;
    }
    let offset = (value as usize).checked_sub(block.as_ptr() as usize)?;
    let bytes = (len as usize).checked_mul(if wide_string { 2 } else { 1 })?;
    block.get(offset..offset.checked_add(bytes)?)
}

fn version_identity(path: &Path) -> Result<Option<&'static str>, ()> {
    local_regular_image(path).ok_or(())?;
    let filename: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut unused = 0;
    // SAFETY: filename is absolute and NUL-terminated and out pointer valid.
    let size = unsafe { GetFileVersionInfoSizeW(filename.as_ptr(), &mut unused) } as usize;
    if size == 0 {
        // Missing version resources are ordinary; access failures are not.
        // Win32 ERROR_RESOURCE_DATA/TYPE/NAME/LANG_NOT_FOUND (1812–1815).
        let error = unsafe { GetLastError() }.0;
        return if (1812..=1815).contains(&error) {
            Ok(None)
        } else {
            Err(())
        };
    }
    if size > MAX_VERSION_BYTES {
        return Err(());
    }
    // Aligned storage for the opaque version block; include a partial final word.
    let mut words = vec![0u32; size.div_ceil(size_of::<u32>())];
    // SAFETY: the allocated buffer contains at least size writable bytes.
    if unsafe { GetFileVersionInfoW(filename.as_ptr(), 0, size as u32, words.as_mut_ptr().cast()) }
        == 0
    {
        return Err(());
    }
    // SAFETY: all bytes in this initialized allocation are readable.
    let block = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), size) };
    let Some(translations) = version_field(block, "\\VarFileInfo\\Translation", false) else {
        return Err(());
    };
    for translation in translations.chunks_exact(4).take(16) {
        let language = u16::from_le_bytes([translation[0], translation[1]]);
        let codepage = u16::from_le_bytes([translation[2], translation[3]]);
        for key in ["OriginalFilename", "ProductName", "InternalName"] {
            let query = format!("\\StringFileInfo\\{language:04x}{codepage:04x}\\{key}");
            if let Some(value) = version_field(block, &query, true) {
                let units: Vec<u16> = value
                    .chunks_exact(2)
                    .take(256)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect();
                let name = name_from_wide(&units);
                if let Some(product) = process_name(&name)
                    .or_else(|| module_name(&name))
                    .or_else(|| product_name(&name))
                {
                    return Ok(Some(product));
                }
            }
        }
    }
    Ok(None)
}

type IdentityCache = HashMap<PathBuf, (Instant, Result<Option<&'static str>, ()>)>;

struct Scan<'a> {
    report: Report,
    cache: &'a mut IdentityCache,
    remaining: usize,
    deadline: Instant,
}

impl Scan<'_> {
    fn inspect(&mut self, path: &Path) -> bool {
        if let Some(product) = path_name(path) {
            self.report.found.push(product);
            return true;
        }
        let result = if let Some((_, result)) = self.cache.get(path) {
            *result
        } else {
            if self.remaining == 0
                || Instant::now() >= self.deadline
                || self.cache.len() >= MAX_CACHE_ENTRIES
            {
                self.report.limited = true;
                return false;
            }
            self.remaining -= 1;
            let result = version_identity(path);
            // Cache locally only; failures expire more quickly on the next pass.
            self.cache.insert(path.to_owned(), (Instant::now(), result));
            result
        };
        match result {
            Ok(Some(product)) => {
                self.report.found.push(product);
                true
            }
            Ok(None) => false,
            Err(()) => {
                self.report.limited = true;
                false
            }
        }
    }

    fn processes(&mut self) -> Option<()> {
        // SAFETY: initialized ToolHelp entries match the documented layout;
        // each acquired snapshot is closed before returning.
        unsafe {
            let mut session = 0;
            ProcessIdToSessionId(std::process::id(), &mut session).ok()?;
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let first = Process32FirstW(snapshot, &mut entry);
            if first.is_ok() {
                loop {
                    let pid = entry.th32ProcessID;
                    let mut other_session = 0;
                    if pid != 0 && pid != std::process::id() {
                        if ProcessIdToSessionId(pid, &mut other_session).is_err() {
                            self.report.limited = true;
                        } else if other_session == session {
                            if let Some(name) = process_name(&name_from_wide(&entry.szExeFile)) {
                                self.report.found.push(name);
                            } else if let Some(path) = super::winwatch::executable_path(pid) {
                                self.inspect(&path);
                            } else {
                                self.report.limited = true;
                            }
                        }
                    }
                    match Process32NextW(snapshot, &mut entry) {
                        Ok(()) => {}
                        Err(e) => {
                            if e.code() != HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                                self.report.limited = true;
                            }
                            break;
                        }
                    }
                }
            }
            let _ = CloseHandle(snapshot);
            first.ok()
        }
    }

    fn taskbar_modules(&mut self, shell: isize) -> Option<()> {
        // SAFETY: shell was obtained by FindWindowW; validate its PID and the
        // host executable before enumeration, close every acquired snapshot.
        unsafe {
            let mut pid = 0;
            if GetWindowThreadProcessId(HWND(shell as *mut _), Some(&mut pid)) == 0 || pid == 0 {
                return None;
            }
            let host = super::winwatch::executable_path(pid)?;
            let mut windows = [0u16; 32768];
            let length = GetWindowsDirectoryW(Some(&mut windows)) as usize;
            if length == 0 || length >= windows.len() {
                return None;
            }
            let windows_dir = String::from_utf16_lossy(&windows[..length]);
            let expected = PathBuf::from(&windows_dir).join("explorer.exe");
            let system_prefix =
                format!("{}\\", windows_dir.trim_end_matches('\\')).to_ascii_lowercase();
            if !host
                .to_string_lossy()
                .eq_ignore_ascii_case(&expected.to_string_lossy())
            {
                self.report.found.push("Nonstandard taskbar host");
                // A custom host is a possible conflict, not trusted Explorer.
                return None;
            }
            let snapshot = (0..3).find_map(|_| {
                CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid).ok()
            })?;
            let mut entry = MODULEENTRY32W {
                dwSize: size_of::<MODULEENTRY32W>() as u32,
                ..Default::default()
            };
            let first = Module32FirstW(snapshot, &mut entry);
            if first.is_ok() {
                loop {
                    if let Some(name) = module_name(&name_from_wide(&entry.szModule)) {
                        self.report.found.push(name);
                    } else {
                        let end = entry
                            .szExePath
                            .iter()
                            .position(|&ch| ch == 0)
                            .unwrap_or(entry.szExePath.len());
                        let path = PathBuf::from(OsString::from_wide(&entry.szExePath[..end]));
                        if !self.inspect(&path)
                            && path.is_absolute()
                            && !path
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .starts_with(&system_prefix)
                        {
                            // Ordinary shell extensions can be present. This is
                            // a diagnostic clue, never proof of interference.
                            self.report.unidentified_external_modules = true;
                        }
                    }
                    match Module32NextW(snapshot, &mut entry) {
                        Ok(()) => {}
                        Err(e) => {
                            if e.code() != HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                                self.report.limited = true;
                            }
                            break;
                        }
                    }
                }
            }
            let _ = CloseHandle(snapshot);
            let mut current_pid = 0;
            if GetWindowThreadProcessId(HWND(shell as *mut _), Some(&mut current_pid)) == 0
                || current_pid != pid
            {
                self.report.limited = true;
            }
            first.ok()
        }
    }
}

pub(super) fn refresh() {
    REFRESH.store(true, Ordering::Release);
}

/// Disk identity checks happen on their own low-frequency worker, never the
/// render thread or time-sensitive window watcher. A failed/partial scan is
/// explicitly reported rather than silently presented as a clean result.
pub(super) fn spawn(bus: Sender<Event>) {
    let fallback = bus.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("cleandock-compatibility".into())
        .spawn(move || {
            let mut cache = IdentityCache::new();
            let mut previous_shell = None;
            let mut scanned = None::<Instant>;
            loop {
                let shell = super::taskbar::shell_handle();
                if REFRESH.swap(false, Ordering::AcqRel)
                    || shell != previous_shell
                    || scanned.is_none_or(|at| at.elapsed() >= SCAN_INTERVAL)
                {
                    cache.retain(|_, (at, result)| {
                        at.elapsed()
                            < if result.is_ok() {
                                CACHE_TTL
                            } else {
                                SCAN_INTERVAL
                            }
                    });
                    if shell != previous_shell {
                        cache.clear();
                        previous_shell = shell;
                    }
                    let mut scan = Scan {
                        report: Report::default(),
                        cache: &mut cache,
                        remaining: 320,
                        deadline: Instant::now() + Duration::from_secs(5),
                    };
                    // Prioritize loaded shell modules before other processes.
                    if shell
                        .and_then(|handle| scan.taskbar_modules(handle))
                        .is_none()
                    {
                        scan.report.limited = true;
                    }
                    if scan.processes().is_none() {
                        scan.report.limited = true;
                    }
                    scan.report.finish();
                    let _ = bus.send(Event::TaskbarConflicts(scan.report));
                    scanned = Some(Instant::now());
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        })
    {
        tracing::warn!("Could not start compatibility worker: {error}");
        let _ = fallback.send(Event::TaskbarConflicts(Report {
            limited: true,
            ..Report::default()
        }));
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
        assert_eq!(product_name(" StartAllBack "), Some("StartAllBack"));
        assert_eq!(product_name("Not StartAllBack"), None);
        assert_eq!(
            path_name(Path::new(r"C:\Program Files\Windhawk\renamed.dll")),
            Some("Windhawk (check installed mods)")
        );
        assert_eq!(
            path_name(Path::new(r"C:\Program Files\NotWindhawk\other.dll")),
            None
        );
    }

    #[test]
    fn report_keeps_partial_coverage_and_deduplicates() {
        let mut report = Report {
            found: vec!["TaskbarX", "TaskbarX", "Start11"],
            limited: true,
            ..Report::default()
        };
        report.finish();
        assert_eq!(report.found, vec!["Start11", "TaskbarX"]);
        assert!(report.limited);
    }
}
