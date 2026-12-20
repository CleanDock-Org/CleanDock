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
}
pub enum Update {
    Folder(PathBuf, Result<Vec<Entry>, String>),
    Folders(Vec<PathBuf>),
    Recent(Vec<Entry>),
    Recycle(Option<u64>),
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
