//! On-demand, bounded filename index of the current user's known folders.
//! The worker never reads file contents or follows reparse-point directories.
use crate::{
    bus::Event,
    file_search::ranked_matches,
    types::{FileEntry, FileSearchResult},
};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::Win32::{Foundation::HANDLE, System::Com::CoTaskMemFree, UI::Shell::*};

pub struct Request {
    pub id: u64,
    pub query: String,
    pub refresh: bool,
}
const MAX_FILES: usize = 60_000;
const INDEX_TIME: Duration = Duration::from_secs(6);
fn roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    unsafe {
        for id in [
            &FOLDERID_Desktop,
            &FOLDERID_Documents,
            &FOLDERID_Downloads,
            &FOLDERID_Pictures,
            &FOLDERID_Music,
            &FOLDERID_Videos,
        ] {
            if let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()) {
                if let Ok(s) = p.to_string() {
                    roots.push(PathBuf::from(s));
                }
                CoTaskMemFree(Some(p.0 as *const _));
            }
        }
    }
    roots
}
fn index() -> (Vec<FileEntry>, bool) {
    let start = Instant::now();
    let roots = roots();
    let mut entries = roots
        .iter()
        .filter_map(|p| {
            Some(FileEntry {
                name: p.file_name()?.to_string_lossy().into_owned(),
                path: p.clone(),
                folder: true,
            })
        })
        .collect::<Vec<_>>();
    let mut queue: VecDeque<(PathBuf, u8)> = roots.into_iter().map(|p| (p, 0)).collect();
    let mut seen = HashSet::new();
    let mut limited = false;
    // Folders deeper than the cap are not indexed; this must not end the scan.
    let mut depth_truncated = false;
    while let Some((folder, depth)) = queue.pop_front() {
        if start.elapsed() > INDEX_TIME || entries.len() >= MAX_FILES {
            limited = true;
            break;
        }
        if !seen.insert(crate::types::key_of(&folder)) {
            continue;
        }
        let Ok(items) = fs::read_dir(&folder) else {
            continue;
        };
        for item in items.flatten() {
            if start.elapsed() > INDEX_TIME || entries.len() >= MAX_FILES {
                limited = true;
                break;
            }
            let Ok(meta) = item.metadata() else { continue };
            let flags = meta.file_attributes();
            // FILE_ATTRIBUTE_HIDDEN/SYSTEM/REPARSE_POINT.
            if flags & (0x2 | 0x4) != 0 {
                continue;
            }
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            let folder = meta.is_dir();
            if folder && flags & 0x400 == 0 && depth < 16 {
                queue.push_back((path.clone(), depth + 1));
            } else if folder && depth >= 16 {
                depth_truncated = true;
            }
            entries.push(FileEntry { name, path, folder });
        }
        if limited {
            break;
        }
    }
    (entries, limited || depth_truncated)
}
fn exact_path(query: &str) -> Option<FileEntry> {
    let p = Path::new(query.trim().trim_matches('"'));
    // Only local drive paths. Network (UNC, including `//server/share`),
    // device and verbatim-UNC paths would open a network connection while the
    // user is merely typing.
    let local_drive = matches!(
        p.components().next(),
        Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
    );
    if !p.is_absolute() || !local_drive {
        return None;
    }
    let meta = fs::metadata(p).ok()?;
    Some(FileEntry {
        name: p.file_name()?.to_string_lossy().into_owned(),
        path: p.to_owned(),
        folder: meta.is_dir(),
    })
}
pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        let mut cache: Option<(Vec<FileEntry>, bool, Instant)> = None;
        while let Ok(mut req) = rx.recv() {
            // Coalesce typing bursts rather than starting disk scans for each key.
            while let Ok(next) = rx.recv_timeout(Duration::from_millis(100)) {
                req = next;
            }
            if req.query.trim().is_empty() {
                continue;
            }
            if let Some(hit) = exact_path(&req.query) {
                let _ = bus.send(Event::FileSearch(FileSearchResult {
                    request: req.id,
                    query: req.query,
                    files: vec![hit],
                    busy: false,
                    limited: false,
                }));
                continue;
            }
            if req.refresh
                || cache
                    .as_ref()
                    .is_none_or(|(_, _, at)| at.elapsed() > Duration::from_secs(90))
            {
                let _ = bus.send(Event::FileSearch(FileSearchResult {
                    request: req.id,
                    query: req.query.clone(),
                    busy: true,
                    ..Default::default()
                }));
                let (files, limited) = index();
                cache = Some((files, limited, Instant::now()));
                // Latest request wins; the UI also rejects stale request IDs.
                while let Ok(next) = rx.try_recv() {
                    req = next;
                }
            }
            if req.query.trim().is_empty() {
                continue;
            }
            if let Some((entries, limited, _)) = &cache {
                let files = exact_path(&req.query)
                    .map(|hit| vec![hit])
                    .unwrap_or_else(|| ranked_matches(entries, &req.query, 100));
                let _ = bus.send(Event::FileSearch(FileSearchResult {
                    request: req.id,
                    query: req.query,
                    files,
                    busy: false,
                    limited: *limited,
                }));
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::exact_path;

    #[test]
    fn network_and_device_paths_are_never_probed() {
        for query in [
            "//198.51.100.7/share/a.txt",
            r"\\198.51.100.7\share\a.txt",
            r#""\\198.51.100.7\share\a.txt""#,
            r"\\?\UNC\198.51.100.7\share\a.txt",
            r"\\.\pipe\x",
            "relative/path.txt",
        ] {
            assert!(exact_path(query).is_none(), "{query}");
        }
    }
}
