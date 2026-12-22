//! Enumerate the current user's actual AppsFolder namespace. Launch selected
//! items by PIDL, not by invoking the old Start/taskbar.
use crate::{bus::Event, platform::wide, types::LauncherEntry};
use std::{
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE},
        System::{Com::*, Registry::*},
        UI::Shell::{Common::ITEMIDLIST, *},
        UI::WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

unsafe fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    let p = item.GetDisplayName(kind).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

const MAX_APPS: usize = 4096;

unsafe fn catalogue(deadline: Instant) -> anyhow::Result<Vec<LauncherEntry>> {
    let mut list = Vec::new();
    let folder: IShellItem =
        SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, HANDLE::default())?;
    let enumerator: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
    while Instant::now() < deadline && list.len() < MAX_APPS {
        let mut items = [None];
        let mut fetched = 0u32;
        if enumerator.Next(&mut items, Some(&mut fetched)).is_err() || fetched != 1 {
            break;
        }
        let Some(item) = items[0].take() else {
            continue;
        };
        let (Some(label), Some(target)) = (
            name(&item, SIGDN_NORMALDISPLAY),
            name(&item, SIGDN_DESKTOPABSOLUTEPARSING),
        ) else {
            continue;
        };
        if !label.is_empty() && !target.is_empty() {
            // Qualify bare AppUserModelIDs, including unpackaged desktop
            // IDs without a '!'. Store the actual namespace target.
            let target = if !target.contains(['\\', '/', ':']) {
                format!("shell:AppsFolder\\{target}")
            } else {
                target
            };
            list.push(LauncherEntry {
                name: label,
                target: PathBuf::from(target),
                args: String::new(),
            });
        }
    }
    Ok(list)
}
fn shortcuts(root: &Path, entries: &mut Vec<LauncherEntry>, depth: usize, deadline: Instant) {
    if depth > 8
        || Instant::now() >= deadline
        || entries.len() >= MAX_APPS
        || !super::file_search::plain_path(root)
    {
        return;
    }
    let Ok(dir) = std::fs::read_dir(root) else {
        return;
    };
    for item in dir.flatten() {
        if Instant::now() >= deadline || entries.len() >= MAX_APPS {
            break;
        }
        let path = item.path();
        if !item.metadata().is_ok_and(|m| {
            m.file_attributes() & (0x2 | 0x4 | 0x400 | 0x1000 | 0x40000 | 0x400000) == 0
        }) {
            continue;
        }
        let Ok(kind) = item.file_type() else { continue };
        if kind.is_dir() {
            shortcuts(&path, entries, depth + 1, deadline);
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk") || x.eq_ignore_ascii_case("exe"))
        {
            if let Some(stem) = path.file_stem() {
                let (target, args) = if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                {
                    super::shell::resolve_lnk(&path)
                        .filter(|(target, _)| {
                            super::file_search::plain_path(target)
                                && (target.is_file() || target.is_dir())
                        })
                        .unwrap_or_else(|| (path.clone(), String::new()))
                } else {
                    (path.clone(), String::new())
                };
                if !target
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                {
                    continue;
                }
                entries.push(LauncherEntry {
                    name: stem.to_string_lossy().into_owned(),
                    target,
                    args,
                });
            }
        }
    }
}

/// System namespace items aren't all part of AppsFolder. Use their actual
/// Shell parsing names, so opening them and extracting their icons both work.
fn system_entries() -> Vec<LauncherEntry> {
    [
        ("Recycle Bin", "shell:RecycleBinFolder"),
        ("This PC", "shell:MyComputerFolder"),
        ("Control Panel", "shell:ControlPanelFolder"),
        ("Network", "shell:NetworkPlacesFolder"),
    ]
    .into_iter()
    .map(|(name, target)| LauncherEntry {
        name: name.to_owned(),
        target: PathBuf::from(target),
        args: String::new(),
    })
    .collect()
}

const APP_PATHS: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths");

/// Win32 applications may register their executable without a Start shortcut.
/// Enumerate both registry views for both machine-wide and per-user apps.
unsafe fn registered_apps(entries: &mut Vec<LauncherEntry>, deadline: Instant) {
    let mut seen: std::collections::HashSet<_> = entries
        .iter()
        .map(|e| crate::types::key_of(&e.target))
        .collect();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, APP_PATHS, 0, KEY_READ | view, &mut key) != ERROR_SUCCESS {
                continue;
            }
            for index in 0.. {
                if Instant::now() >= deadline || entries.len() >= MAX_APPS {
                    break;
                }
                let mut sub = [0u16; 256];
                let mut length = sub.len() as u32;
                let result = RegEnumKeyExW(
                    key,
                    index,
                    PWSTR(sub.as_mut_ptr()),
                    &mut length,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                );
                if result == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if result != ERROR_SUCCESS {
                    break;
                }
                let filename = String::from_utf16_lossy(&sub[..length as usize]);
                let subkey = wide(&filename);
                let mut value = vec![0u16; 32768];
                let mut bytes = (value.len() * 2) as u32;
                if RegGetValueW(
                    key,
                    PCWSTR(subkey.as_ptr()),
                    PCWSTR::null(),
                    RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                    None,
                    Some(value.as_mut_ptr().cast()),
                    Some(&mut bytes),
                ) != ERROR_SUCCESS
                {
                    continue;
                }
                let target = String::from_utf16_lossy(&value[..(bytes / 2) as usize]);
                let target = PathBuf::from(target.trim_matches('\0').trim().trim_matches('"'));
                if !target.is_absolute()
                    || !target
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                    || !super::file_search::plain_path(&target)
                    || !target.is_file()
                    || !seen.insert(crate::types::key_of(&target))
                {
                    continue;
                }
                entries.push(LauncherEntry {
                    name: crate::types::display_name(Path::new(&filename)),
                    target,
                    args: String::new(),
                });
            }
            let _ = RegCloseKey(key);
        }
    }
}

/// AppsFolder may return a bare application model ID. Use the same parsing
/// name for icons and execution, not a relative filesystem path.
pub(super) fn parsing_name(target: &Path) -> Vec<u16> {
    let value = target.to_string_lossy();
    if value.contains('!') && !value.contains(['\\', '/']) && !value.starts_with("shell:") {
        wide(format!("shell:AppsFolder\\{value}"))
    } else {
        wide(target)
    }
}

pub(super) fn read_catalogue() -> (Vec<LauncherEntry>, bool) {
    // SAFETY: called on the initialized COM child thread; returned entries own their data.
    unsafe {
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut entries = catalogue(deadline).unwrap_or_default();
        // Merge real Win32 shortcuts with the AppsFolder catalogue, preferring
        // a resolved executable path for matching names (dock running-window
        // tracking uses the executable path). Packaged apps keep their namespace target.
        let mut start = Vec::new();
        for id in [
            &FOLDERID_StartMenu,
            &FOLDERID_CommonStartMenu,
            &FOLDERID_Desktop,
            &FOLDERID_PublicDesktop,
        ] {
            if Instant::now() >= deadline {
                break;
            }
            if let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, HANDLE::default()) {
                if let Ok(s) = p.to_string() {
                    shortcuts(Path::new(&s), &mut start, 0, deadline);
                }
                CoTaskMemFree(Some(p.0 as *const _));
            }
        }
        for shortcut in start {
            if let Some(existing) = entries
                .iter_mut()
                .find(|e| e.name.eq_ignore_ascii_case(&shortcut.name))
            {
                if shortcut
                    .target
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                    && shortcut.target.is_file()
                {
                    *existing = shortcut;
                }
            } else if entries.len() < MAX_APPS {
                entries.push(shortcut);
            }
        }
        registered_apps(&mut entries, deadline);
        if !entries
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case("File Explorer"))
        {
            if let Some(root) = std::env::var_os("SystemRoot") {
                let target = PathBuf::from(root).join("explorer.exe");
                if target.is_file() {
                    entries.push(LauncherEntry {
                        name: "File Explorer".into(),
                        target,
                        args: String::new(),
                    });
                }
            }
        }
        for system in system_entries() {
            if let Some(existing) = entries
                .iter_mut()
                .find(|e| e.name.eq_ignore_ascii_case(&system.name))
            {
                if system.name == "Recycle Bin" {
                    *existing = system;
                }
            } else {
                entries.push(system);
            }
        }
        entries.sort_by_cached_key(|e| e.name.to_lowercase());
        let mut seen = std::collections::HashSet::new();
        entries.retain(|e| seen.insert((crate::types::key_of(&e.target), e.args.clone())));
        (entries, Instant::now() >= deadline)
    }
}

pub fn spawn(bus: Sender<Event>) -> mpsc::SyncSender<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut worker = super::shell_worker::Worker::default();
        let mut previous = system_entries();
        loop {
            match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    worker.release();
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            match worker.request(
                super::shell_worker::Request::Catalogue,
                Duration::from_secs(12),
            ) {
                Some(super::shell_worker::Reply::Catalogue(entries, limited)) => {
                    previous = entries;
                    let _ = bus.send(Event::Launcher(previous.clone()));
                    if limited {
                        let _ = bus.send(Event::Notice(
                            "App catalogue reached its time budget; some entries may be missing."
                                .into(),
                        ));
                    }
                }
                _ => {
                    let _ = bus.send(Event::Launcher(previous.clone()));
                    let _ = bus.send(Event::Notice("App catalogue temporarily unavailable; showing cached apps. Retry after 30 seconds.".into()));
                }
            }
        }
    });
    tx
}

pub fn launch(target: &Path, args: &str) -> anyhow::Result<()> {
    let s = wide(target);
    unsafe {
        if !args.is_empty() || target.is_file() || target.is_dir() {
            let a = wide(args);
            let result = ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(s.as_ptr()),
                if args.is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR(a.as_ptr())
                },
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            anyhow::ensure!(
                result.0 as isize > 32,
                "Windows could not launch this application."
            );
            return Ok(());
        }
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        let parsing = parsing_name(target);
        SHParseDisplayName(
            PCWSTR(parsing.as_ptr()),
            None::<&IBindCtx>,
            &mut pidl,
            0,
            None,
        )?;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST,
            lpVerb: w!("open"),
            lpIDList: pidl as *mut _,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let result = ShellExecuteExW(&mut info);
        CoTaskMemFree(Some(pidl as *const _));
        result?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycle_bin_is_a_launchable_shell_item() {
        let entries = system_entries();
        assert!(entries.iter().any(|entry| {
            entry.name == "Recycle Bin" && entry.target == Path::new("shell:RecycleBinFolder")
        }));
    }

    #[test]
    fn packaged_apps_use_shell_parsing_names() {
        let id = "Vendor.Product_abc!App";
        assert_eq!(
            parsing_name(Path::new(id)),
            wide(format!("shell:AppsFolder\\{id}"))
        );
        assert_eq!(
            parsing_name(Path::new("shell:RecycleBinFolder")),
            wide("shell:RecycleBinFolder")
        );
    }
}

// Only offer unique, fixed-drive executable replacements with matching names.
// Do not resolve arbitrary moved files, shell targets, arguments or network paths.
pub(crate) fn repair_pins(
    pins: &[crate::settings::PinnedApp],
    apps: &[LauncherEntry],
) -> Vec<(crate::settings::PinnedApp, crate::settings::PinnedApp)> {
    let mut result = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    for pin in pins.iter().take(128) {
        if result.len() >= 5 || Instant::now() >= deadline {
            break;
        }
        if !pin.args.is_empty()
            || !pin
                .path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            || !pin
                .path
                .parent()
                .is_some_and(super::file_search::plain_path)
            || !std::fs::symlink_metadata(&pin.path)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        let mut candidates = apps.iter().filter(|a| {
            a.args.is_empty()
                && a.name.eq_ignore_ascii_case(&pin.name)
                && a.target
                    .file_name()
                    .zip(pin.path.file_name())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                && super::file_search::plain_path(&a.target)
                && a.target.is_file()
        });
        if let Some(app) = candidates.next() {
            if candidates.next().is_none() {
                let mut new = pin.clone();
                new.path = app.target.clone();
                result.push((pin.clone(), new));
            }
        }
    }
    result
}
