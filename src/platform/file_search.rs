//! On-demand, bounded filename index of the current user's known folders.
//!
//! The worker never reads file contents and never follows symlinks or
//! junctions. Searches are answered from a cached index; when the cache is
//! stale the old results are shown immediately while a fresh index is built.
use crate::{
    bus::Event,
    file_search::ranked_matches,
    types::{FileEntry, FileSearchResult},
};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    os::windows::fs::MetadataExt,
    panic::{catch_unwind, AssertUnwindSafe},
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

/// Bounds that keep one index pass cheap no matter how large the user's disk is.
struct Limits {
    time: Duration,
    files: usize,
    depth: u8,
}
const LIMITS: Limits = Limits {
    time: Duration::from_secs(6),
    files: 60_000,
    depth: 16,
};
/// How long an index is trusted before it is rebuilt in the background.
const CACHE_TTL: Duration = Duration::from_secs(90);
/// Keystrokes closer together than this are collapsed into one search.
const DEBOUNCE: Duration = Duration::from_millis(100);
const MAX_RESULTS: usize = 100;
/// Only look at the clock this often while walking a folder.
const CLOCK_EVERY: u32 = 256;

const ATTR_HIDDEN: u32 = 0x2;
const ATTR_SYSTEM: u32 = 0x4;
const ATTR_DIRECTORY: u32 = 0x10;

struct Cache {
    entries: Vec<FileEntry>,
    limited: bool,
    at: Instant,
}

struct Indexed {
    entries: Vec<FileEntry>,
    /// True when the index is known to be incomplete (time, size or depth cap).
    limited: bool,
}

// ---------------------------------------------------------------------------
// Indexing
// ---------------------------------------------------------------------------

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

/// Breadth-first walk so every root gets a fair share of the budget.
fn walk(roots: Vec<PathBuf>, limits: &Limits) -> Indexed {
    let start = Instant::now();
    let mut entries = Vec::new();
    let mut queue: VecDeque<(PathBuf, u8)> = VecDeque::new();

    // Known folders can be redirected to the same place; list each only once.
    let mut unique = HashSet::new();
    for root in roots {
        if !root.is_dir() || !unique.insert(crate::types::key_of(&root)) {
            continue;
        }
        if let Some(name) = root.file_name() {
            entries.push(FileEntry {
                name: name.to_string_lossy().into_owned(),
                path: root.clone(),
                folder: true,
            });
        }
        queue.push_back((root, 0));
    }

    let mut seen = HashSet::new();
    let mut limited = false;
    // Folders deeper than the cap are not indexed; this must not end the scan.
    let mut depth_truncated = false;
    let mut tick = 0u32;

    'scan: while let Some((folder, depth)) = queue.pop_front() {
        if start.elapsed() > limits.time || entries.len() >= limits.files {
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
            tick = tick.wrapping_add(1);
            if entries.len() >= limits.files
                || (tick % CLOCK_EVERY == 0 && start.elapsed() > limits.time)
            {
                limited = true;
                break 'scan;
            }
            let Ok(meta) = item.metadata() else { continue };
            let flags = meta.file_attributes();
            if flags & (ATTR_HIDDEN | ATTR_SYSTEM) != 0 {
                continue;
            }
            // Use the attribute rather than `is_dir()`: a symlink or junction to
            // a folder is still a folder as far as the user is concerned.
            let is_folder = flags & ATTR_DIRECTORY != 0;
            let path = item.path();
            // Never traverse symlinks/junctions (loops, network redirects).
            // Cloud placeholders (OneDrive) are ordinary directories and are
            // still walked; their contents are never read, so nothing is
            // downloaded.
            let is_link = item.file_type().map(|t| t.is_symlink()).unwrap_or(false);
            if is_folder && !is_link {
                if depth < limits.depth {
                    queue.push_back((path.clone(), depth + 1));
                } else {
                    depth_truncated = true;
                }
            }
            entries.push(FileEntry {
                name: item.file_name().to_string_lossy().into_owned(),
                path,
                folder: is_folder,
            });
        }
    }
    Indexed {
        entries,
        limited: limited || depth_truncated,
    }
}

/// A typed absolute local path resolves directly, without the index.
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
        // Drive roots such as `C:\` have no file name.
        name: p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string()),
        path: p.to_owned(),
        folder: meta.is_dir(),
    })
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

fn publish(
    bus: &Sender<Event>,
    request: u64,
    query: String,
    files: Vec<FileEntry>,
    busy: bool,
    limited: bool,
) {
    let _ = bus.send(Event::FileSearch(FileSearchResult {
        request,
        query,
        files,
        busy,
        limited,
    }));
}

/// Results that need no index: an empty query, or a typed local path.
fn instant(query: &str) -> Option<Vec<FileEntry>> {
    if query.trim().is_empty() {
        return Some(Vec::new());
    }
    exact_path(query).map(|hit| vec![hit])
}

fn matches_in(cache: &Cache, query: &str) -> Vec<FileEntry> {
    ranked_matches(&cache.entries, query, MAX_RESULTS)
}

fn answer(bus: &Sender<Event>, cache: &Cache, req: Request) {
    let files = instant(&req.query).unwrap_or_else(|| matches_in(cache, &req.query));
    publish(bus, req.id, req.query, files, false, cache.limited);
}

fn handle(bus: &Sender<Event>, rx: &mpsc::Receiver<Request>, cache: &mut Option<Cache>, mut req: Request) {
    if let Some(files) = instant(&req.query) {
        publish(bus, req.id, req.query, files, false, false);
        return;
    }
    let stale =
        req.refresh || cache.as_ref().is_none_or(|c| c.at.elapsed() > CACHE_TTL);
    if !stale {
        if let Some(c) = cache.as_ref() {
            answer(bus, c, req);
        }
        return;
    }
    // Stale-while-revalidate: show what we already know while re-indexing, so
    // typing never sits on an empty list when a usable cache exists.
    let (early, early_limited) = cache
        .as_ref()
        .map(|c| (matches_in(c, &req.query), c.limited))
        .unwrap_or_default();
    publish(bus, req.id, req.query.clone(), early, true, early_limited);

    let fresh = walk(roots(), &LIMITS);
    *cache = Some(Cache {
        entries: fresh.entries,
        limited: fresh.limited,
        at: Instant::now(),
    });
    // Latest request wins; the UI also rejects stale request IDs.
    while let Ok(next) = rx.try_recv() {
        req = next;
    }
    if let Some(c) = cache.as_ref() {
        answer(bus, c, req);
    }
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        let mut cache: Option<Cache> = None;
        while let Ok(mut req) = rx.recv() {
            // Coalesce typing bursts rather than starting disk scans for each
            // key, without losing a refresh request that got coalesced away.
            while let Ok(mut next) = rx.recv_timeout(DEBOUNCE) {
                next.refresh |= req.refresh;
                req = next;
            }
            let (id, query) = (req.id, req.query.clone());
            // A panic must not kill the worker and silently end all searching.
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                handle(&bus, &rx, &mut cache, req)
            }));
            if outcome.is_err() {
                cache = None;
                publish(&bus, id, query, Vec::new(), false, false);
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// A throwaway directory tree that cleans up after itself.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "cleandock-index-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"x").unwrap();
            p
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const BIG: Limits = Limits {
        time: Duration::from_secs(30),
        files: 1_000,
        depth: 16,
    };
    fn names(i: &Indexed) -> Vec<String> {
        i.entries.iter().map(|e| e.name.clone()).collect()
    }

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

    #[test]
    fn exact_path_resolves_local_files_and_folders() {
        let s = Scratch::new();
        let f = s.file("note.txt");
        let hit = exact_path(&format!("\"{}\"", f.display())).unwrap();
        assert_eq!(hit.name, "note.txt");
        assert!(!hit.folder);
        assert!(exact_path(&s.0.display().to_string()).unwrap().folder);
        assert!(exact_path(&s.0.join("missing.txt").display().to_string()).is_none());
    }

    #[test]
    fn instant_handles_empty_and_exact_only() {
        assert_eq!(instant("   ").map(|v| v.len()), Some(0));
        assert!(instant("just some words").is_none());
    }

    #[test]
    fn walk_indexes_nested_files_and_folders() {
        let s = Scratch::new();
        s.file("a/b/deep.txt");
        s.file("top.txt");
        let out = walk(vec![s.0.clone()], &BIG);
        let n = names(&out);
        for want in ["a", "b", "deep.txt", "top.txt"] {
            assert!(n.contains(&want.to_string()), "{want} in {n:?}");
        }
        assert!(!out.limited);
        let folder = out.entries.iter().find(|e| e.name == "a").unwrap();
        assert!(folder.folder);
    }

    #[test]
    fn walk_lists_duplicate_roots_once() {
        let s = Scratch::new();
        s.file("x.txt");
        let out = walk(vec![s.0.clone(), s.0.clone()], &BIG);
        assert_eq!(names(&out).iter().filter(|n| *n == "x.txt").count(), 1);
    }

    #[test]
    fn walk_stops_at_the_file_cap() {
        let s = Scratch::new();
        for i in 0..20 {
            s.file(&format!("f{i}.txt"));
        }
        let limits = Limits { files: 5, ..BIG };
        let out = walk(vec![s.0.clone()], &limits);
        assert!(out.limited);
        assert!(out.entries.len() <= 5);
    }

    #[test]
    fn walk_flags_depth_truncation_without_stopping() {
        let s = Scratch::new();
        s.file("a/b/c/deep.txt");
        s.file("a/shallow.txt");
        let limits = Limits { depth: 1, ..BIG };
        let out = walk(vec![s.0.clone()], &limits);
        let n = names(&out);
        assert!(out.limited);
        assert!(n.contains(&"shallow.txt".to_string()));
        assert!(!n.contains(&"deep.txt".to_string()));
    }

    #[test]
    fn walk_respects_the_time_cap() {
        let s = Scratch::new();
        s.file("a.txt");
        let limits = Limits {
            time: Duration::ZERO,
            ..BIG
        };
        assert!(walk(vec![s.0.clone()], &limits).limited);
    }
}