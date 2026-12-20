//! Optional, read-only shell and filesystem metadata. Work is bounded and
//! performed away from the renderer; no file content or notification audio.
use std::{
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, SystemTime},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND,
        UI::Shell::{SHEmptyRecycleBinW, SHQueryRecycleBinW, SHQUERYRBINFO},
    },
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
}
pub enum Command {
    Folder(PathBuf),
    Inspect(Vec<PathBuf>),
    Recent,
    Recycle(bool),
    AppRecent(u64, Option<String>, Option<crate::types::AppWindow>),
}
pub enum Update {
    Folder(PathBuf, Result<Vec<Entry>, String>),
    Folders(Vec<PathBuf>),
    Recent(Vec<Entry>),
    Recycle(Option<u64>),
    AppRecent(u64, Result<Vec<Entry>, String>),
}

// MS-SHLLINK ShellLinkHeader: cached target attributes are at offset 24.
// Read only the fixed header from regular recent shortcuts, never resolve or
// access the target (which can be a disconnected drive or remote location).
fn recent_folder_header(header: &[u8; 76]) -> bool {
    const PREFIX: [u8; 20] = [
        0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
    ];
    header[..20] == PREFIX && (header[24] & 0x10) != 0
}

fn recent_folder(path: &Path) -> bool {
    // Skip reparse points rather than following them just to display a glyph.
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0_u8; 76];
    file.read_exact(&mut header).is_ok() && recent_folder_header(&header)
}

fn entries(path: &std::path::Path, recent: bool) -> Result<Vec<Entry>, String> {
    let mut list = Vec::new();
    for entry in std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .take(512)
        .flatten()
    {
        let path = entry.path();
        if recent
            && !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            continue;
        }
        let folder = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let name = if recent {
            path.file_stem()
        } else {
            path.file_name()
        }
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
        let modified = if recent {
            entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH)
        } else {
            SystemTime::UNIX_EPOCH
        };
        list.push((Entry { path, name, folder }, modified));
    }
    if recent {
        list.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    } else {
        list.sort_by_key(|(e, _)| (!e.folder, e.name.to_lowercase()));
    }
    Ok(list
        .into_iter()
        .take(if recent { 12 } else { 100 })
        .map(|(mut e, _)| {
            if recent {
                e.folder = recent_folder(&e.path);
            }
            e
        })
        .collect())
}
// Read only explicitly associated recent destinations via the public Shell
// interface. Do not parse private Jump List files or execute ShellLink tasks.
fn app_recent(
    id: Option<String>,
    window: Option<crate::types::AppWindow>,
) -> Result<Vec<Entry>, String> {
    use windows::{
        core::{Interface, GUID, HRESULT},
        Win32::{
            System::Com::{StructuredStorage::PropVariantToStringAlloc, *},
            UI::Shell::{Common::IObjectArray, PropertiesSystem::*, *},
        },
    };
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(
            hwnd: HWND,
            riid: *const GUID,
            ppv: *mut *mut std::ffi::c_void,
        ) -> HRESULT;
    }
    fn shell_id(window: &crate::types::AppWindow) -> Option<String> {
        if !super::shell::window_matches(window) {
            return None;
        }
        // SAFETY: the Shell returns an owned COM interface pointer on success.
        // Query only the AppUserModelID property; never change another process.
        unsafe {
            let mut raw = std::ptr::null_mut();
            SHGetPropertyStoreForWindow(
                HWND(window.hwnd as *mut _),
                &IPropertyStore::IID,
                &mut raw,
            )
            .ok()
            .ok()?;
            if raw.is_null() {
                return None;
            }
            let store = IPropertyStore::from_raw(raw);
            // PKEY_AppUserModel_ID (System.AppUserModel.ID).
            let mut key = windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
            key.fmtid = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);
            key.pid = 5;
            let value = store.GetValue(&key).ok()?;
            let p = PropVariantToStringAlloc(&value).ok()?;
            let id = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            id.filter(|s| !s.trim().is_empty())
        }
    }
    // Each request is on the worker. Balance a successful COM initialization
    // even when the shell has no history or denies the query.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| "Windows recent destinations are unavailable.".to_owned())?;
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    let _apartment = Apartment;
    let id = window.as_ref().and_then(shell_id)
        .or_else(|| window.as_ref().and_then(|w| w.app_id.clone()))
        .or(id)
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains('\0'))
        .ok_or_else(|| "This app has no exposed Windows application identity. Recent destinations are not available.".to_owned())?;
    let recent = (|| -> anyhow::Result<Vec<Entry>> {
        unsafe {
            let lists: IApplicationDocumentLists =
                CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
            let wide = crate::platform::wide(&id);
            lists.SetAppID(PCWSTR(wide.as_ptr()))?;
            let items: IObjectArray = lists.GetList(ADLT_RECENT, 12)?;
            let mut entries = Vec::new();
            for i in 0..items.GetCount()?.min(12) {
                // Only filesystem ShellItems, not arbitrary shortcut command
                // lines, scripts, executable tasks or remote URLs.
                let Ok(item) = items.GetAt::<IShellItem>(i) else {
                    continue;
                };
                let Ok(p) = item.GetDisplayName(SIGDN_FILESYSPATH) else {
                    continue;
                };
                let path = p.to_string().ok().map(PathBuf::from);
                CoTaskMemFree(Some(p.0 as *const _));
                let Some(path) = path else {
                    continue;
                };
                if !supported_recent_document(&path) {
                    continue;
                }
                let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                    continue;
                };
                if !entries.iter().any(|e: &Entry| e.path == path) {
                    entries.push(Entry {
                        path,
                        name,
                        folder: false,
                    });
                }
            }
            Ok(entries)
        }
    })();
    recent.map_err(|_| "Windows could not retrieve recent documents for this app. Check Windows recent-item preferences.".to_owned())
}

fn supported_recent_document(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
        && path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "txt"
                    | "md"
                    | "pdf"
                    | "docx"
                    | "xlsx"
                    | "pptx"
                    | "csv"
                    | "rtf"
                    | "odt"
                    | "ods"
                    | "odp"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "webp"
                    | "gif"
                    | "bmp"
                    | "mp3"
                    | "wav"
                    | "flac"
                    | "mp4"
                    | "mkv"
                    | "mov"
            )
        })
}

fn recycle_count() -> Option<u64> {
    let mut info = SHQUERYRBINFO::default();
    info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
    unsafe {
        SHQueryRecycleBinW(PCWSTR::null(), &mut info).ok()?;
    }
    Some(info.i64NumItems.max(0) as u64)
}
/// Windows owns the confirmation dialog and actual deletion.
pub fn empty_recycle(hwnd: HWND) -> bool {
    unsafe { SHEmptyRecycleBinW(hwnd, PCWSTR::null(), 0).is_ok() }
}
pub fn spawn(ctx: eframe::egui::Context) -> (Sender<Command>, Receiver<Update>) {
    let (tx, rx) = mpsc::channel();
    let (out, updates) = mpsc::channel();
    std::thread::spawn(move || {
        let mut recycle = false;
        loop {
            let message = rx.recv_timeout(Duration::from_secs(15));
            let update = match message {
                Ok(Command::Folder(path)) => Update::Folder(path.clone(), entries(&path, false)),
                Ok(Command::Inspect(paths)) => {
                    Update::Folders(paths.into_iter().take(256).filter(|p| p.is_dir()).collect())
                }
                Ok(Command::Recent) => Update::Recent(
                    std::env::var_os("APPDATA")
                        .and_then(|p| {
                            entries(&PathBuf::from(p).join("Microsoft/Windows/Recent"), true).ok()
                        })
                        .unwrap_or_default(),
                ),
                Ok(Command::AppRecent(request, id, window)) => {
                    Update::AppRecent(request, app_recent(id, window))
                }
                Ok(Command::Recycle(on)) => {
                    recycle = on;
                    Update::Recycle(if on { recycle_count() } else { None })
                }
                Err(mpsc::RecvTimeoutError::Timeout) if recycle => Update::Recycle(recycle_count()),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if out.send(update).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_documents_are_local_and_not_executable() {
        assert!(supported_recent_document(Path::new(r"C:\Docs\report.pdf")));
        assert!(supported_recent_document(Path::new(r"D:\Photos\image.PNG")));
        assert!(!supported_recent_document(Path::new(
            r"C:\Apps\fake.pdf.exe"
        )));
        assert!(!supported_recent_document(Path::new(r"C:\Docs\link.lnk")));
        assert!(!supported_recent_document(Path::new(
            r"\\server\share\report.pdf"
        )));
        assert!(!supported_recent_document(Path::new("report.pdf")));
    }

    #[test]
    fn recent_folder_requires_valid_shortcut_header_and_directory_bit() {
        let mut header = [0_u8; 76];
        header[..20].copy_from_slice(&[
            0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
        ]);
        assert!(!recent_folder_header(&header));
        header[24] = 0x10;
        assert!(recent_folder_header(&header));
        header[4] = 0;
        assert!(!recent_folder_header(&header));
    }
}
