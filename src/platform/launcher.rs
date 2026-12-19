//! Enumerate the current user's actual AppsFolder namespace. Launch selected
//! items by PIDL, not by invoking the old Start/taskbar.
use crate::{bus::Event, platform::wide, types::LauncherEntry};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::HANDLE,
        System::Com::*,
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

unsafe fn catalogue() -> anyhow::Result<Vec<LauncherEntry>> {
    let mut list = Vec::new();
    let folder: IShellItem =
        SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, HANDLE::default())?;
    let enumerator: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
    loop {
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
            list.push(LauncherEntry {
                name: label,
                target: PathBuf::from(target),
                args: String::new(),
            });
        }
        if list.len() > 4000 {
            break;
        }
    }
    Ok(list)
}
fn shortcuts(root: &Path, entries: &mut Vec<LauncherEntry>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(dir) = std::fs::read_dir(root) else {
        return;
    };
    for item in dir.flatten() {
        let path = item.path();
        let Ok(kind) = item.file_type() else { continue };
        if kind.is_dir() {
            shortcuts(&path, entries, depth + 1);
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
                        .unwrap_or_else(|| (path.clone(), String::new()))
                } else {
                    (path.clone(), String::new())
                };
                entries.push(LauncherEntry {
                    name: stem.to_string_lossy().into_owned(),
                    target,
                    args,
                });
            }
        }
    }
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        while rx.recv().is_ok() {
            let mut entries = if initialized {
                catalogue().unwrap_or_default()
            } else {
                vec![]
            };
            // Merge real Win32 shortcuts with the AppsFolder catalogue, preferring
            // a resolved executable path for matching names (dock running-window
            // tracking uses the executable path). Packaged apps keep their namespace target.
            let mut start = Vec::new();
            for id in [
                &FOLDERID_Programs,
                &FOLDERID_CommonPrograms,
                &FOLDERID_Desktop,
                &FOLDERID_PublicDesktop,
            ] {
                if let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()) {
                    if let Ok(s) = p.to_string() {
                        shortcuts(Path::new(&s), &mut start, 0);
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
                } else {
                    entries.push(shortcut);
                }
            }
            entries.sort_by_key(|e| e.name.to_lowercase());
            let mut seen = std::collections::HashSet::new();
            entries.retain(|e| {
                seen.insert((crate::types::key_of(&e.target), e.args.clone()))
            });
            let _ = bus.send(Event::Launcher(entries));
        }
        if initialized {
            CoUninitialize();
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
        // Some AppsFolder items return a bare AUMID rather than an absolute
        // desktop parsing name; explicitly qualify it as a Shell namespace.
        let target_string = target.to_string_lossy();
        let parsing = if target_string.contains('!')
            && !target_string.contains('\\')
            && !target_string.starts_with("shell:")
        {
            wide(format!("shell:AppsFolder\\{target_string}"))
        } else {
            s
        };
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
