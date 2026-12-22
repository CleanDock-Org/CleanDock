//! Guarded, bounded file operations for CleanDock-owned data.
//! Do not use this module to overwrite arbitrary user-selected files.
#[cfg(windows)]
use std::os::windows::{
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NONCE: AtomicU64 = AtomicU64::new(0);

/// The user's own roaming profile folder is trusted even when an administrator
/// redirects it to a network share. Any other UNC or network path is still refused.
fn in_profile_data(path: &Path) -> bool {
    dirs::config_dir().is_some_and(|root| path.starts_with(root))
}

fn denied(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn valid_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(' ')
        && !name.ends_with('.')
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !(["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(*p).is_some_and(|s| {
                s.len() == 1 && s.as_bytes()[0].is_ascii_digit() || matches!(s, "¹" | "²" | "³")
            })
        }))
}

/// Reject devices, relative paths, alternate data streams, UNC paths and
/// traversal before any filesystem operation.
fn validate(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(denied("Protected storage requires an absolute path"));
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !in_profile_data(path)
            && !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err(denied(
                "Protected storage does not support device or network paths",
            ));
        }
    }
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => {}
            Component::Normal(name) if valid_name(name) => {}
            _ => return Err(denied("Unsafe path component")),
        }
    }
    Ok(())
}

/// Keep ancestor handles open without FILE_SHARE_DELETE. This prevents
/// ordinary renames/deletions of checked directories while an operation runs.
pub(crate) struct DirectoryGuard {
    _handles: Vec<File>,
}

pub(crate) fn directory(path: &Path, create: bool) -> io::Result<DirectoryGuard> {
    validate(path)?;
    let mut handles = Vec::new();
    let mut current = PathBuf::new();
    for part in path.components() {
        current.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) {
            continue;
        }
        #[cfg(windows)]
        if matches!(part, Component::RootDir) {
            use std::os::windows::ffi::OsStrExt;
            use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetDriveTypeW};
            let root: Vec<u16> = current.as_os_str().encode_wide().chain(Some(0)).collect();
            // 2=removable, 3=fixed; never write to mapped network drives.
            let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
            if !matches!(kind, 2 | 3) && !in_profile_data(path) {
                return Err(denied("Protected storage requires a local disk"));
            }
        }
        if create {
            match fs::symlink_metadata(&current) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                },
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        #[cfg(windows)]
        let file = OpenOptions::new()
            .read(true)
            .access_mode(0)
            .share_mode(3)
            .custom_flags(0x02000000 | 0x00200000)
            .open(&current)?;
        #[cfg(not(windows))]
        let file = {
            if fs::symlink_metadata(&current)?.file_type().is_symlink() {
                return Err(denied("Directory links are not permitted"));
            }
            File::open(&current)?
        };
        let info = file.metadata()?;
        if !info.is_dir() || info.file_type().is_symlink() {
            return Err(denied("Not a regular directory"));
        }
        #[cfg(windows)]
        if info.file_attributes() & 0x400 != 0 {
            return Err(denied("Directory redirection or reparse point blocked"));
        }
        handles.push(file);
    }
    Ok(DirectoryGuard { _handles: handles })
}

fn parent(path: &Path, create: bool) -> io::Result<DirectoryGuard> {
    validate(path)?;
    directory(
        path.parent().ok_or_else(|| denied("File has no parent"))?,
        create,
    )
}

fn plain_file(file: &File) -> io::Result<()> {
    let info = file.metadata()?;
    if !info.is_file() || info.file_type().is_symlink() {
        return Err(denied("Not a regular file"));
    }
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION},
        };
        if info.file_attributes() & 0x400 != 0 {
            return Err(denied("File redirection or reparse point blocked"));
        }
        let mut native = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the File owns a live handle throughout this call.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut native) }
            .map_err(|e| io::Error::other(e.to_string()))?;
        if native.nNumberOfLinks != 1 {
            return Err(denied("Protected file has multiple hard links"));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.nlink() != 1 {
            return Err(denied("Protected file has multiple hard links"));
        }
    }
    Ok(())
}

/// Open a regular file with no write/delete sharing, and preserve its ancestry.
pub(crate) fn open_read(path: &Path) -> io::Result<(DirectoryGuard, File)> {
    let guard = parent(path, false)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    options.share_mode(1).custom_flags(0x00200000);
    #[cfg(not(windows))]
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(denied("File links are not permitted"));
    }
    let file = options.open(path)?;
    plain_file(&file)?;
    Ok((guard, file))
}

pub(crate) fn read(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let (_guard, file) = open_read(path)?;
    if file.metadata()?.len() > max as u64 {
        return Err(denied("Protected file exceeds its size limit"));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(denied("Protected file exceeds its size limit"));
    }
    Ok(bytes)
}

pub(crate) fn read_text(path: &Path, max: usize) -> io::Result<String> {
    String::from_utf8(read(path, max)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub(crate) fn create_new(path: &Path) -> io::Result<File> {
    validate(path)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    options.share_mode(0).custom_flags(0x00200000);
    options.open(path)
}

/// Never truncate an existing file, even if its name is predictable.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _guard = parent(path, true)?;
    let mut file = create_new(path)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = remove_file(path);
    }
    result
}

fn available_destination(path: &Path) -> io::Result<()> {
    match open_read(path) {
        Ok((_guard, _file)) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn move_file(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::*};
        let from: Vec<_> = from.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<_> = to.as_os_str().encode_wide().chain(Some(0)).collect();
        let flags = if replace {
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
        } else {
            MOVEFILE_WRITE_THROUGH
        };
        // SAFETY: both paths are checked local paths, with live ancestor guards.
        unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), flags) }
            .map_err(|e| io::Error::other(e.to_string()))
    }
    #[cfg(not(windows))]
    {
        if !replace && fs::symlink_metadata(to).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }
}

fn temporary_name(path: &Path) -> io::Result<PathBuf> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    Ok(path.with_file_name(format!(
        ".cleandock-{}-{nonce}-{}.tmp",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    )))
}

/// Same-directory, flushed, exclusive-create temporary file; never write
/// through an existing destination, a hard link or a symbolic link.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _guard = parent(path, true)?;
    available_destination(path)?;
    let tmp = temporary_name(path)?;
    let mut file = create_new(&tmp)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result
        .and_then(|_| available_destination(path))
        .and_then(|_| move_file(&tmp, path, true));
    if result.is_err() {
        let _ = remove_file(&tmp);
    }
    result
}

/// Move a checked file into a new backup slot without replacing anything.
pub(crate) fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    let (_source_guard, file) = open_read(from)?;
    let _guard = parent(to, true)?;
    drop(file);
    move_file(from, to, false)
}

/// Only remove a checked, single-link regular file. No recursive deletion.
pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
    let (_guard, file) = open_read(path)?;
    drop(file);
    fs::remove_file(path)
}

/// Copies from an already opened input to a fresh file; never replaces an
/// existing name. Keep the parent checked through cleanup.
pub(crate) fn copy_new(source: &Path, target: &Path, max: u64) -> io::Result<()> {
    let (_source_guard, input) = open_read(source)?;
    let _target_guard = parent(target, false)?;
    if input.metadata()?.len() > max {
        return Err(denied("File exceeds copy size limit"));
    }
    let mut output = create_new(target)?;
    let result = io::copy(&mut input.take(max + 1), &mut output).and_then(|n| {
        if n > max {
            Err(denied("File exceeds copy size limit"))
        } else {
            output.sync_all()
        }
    });
    drop(output);
    if result.is_err() {
        if let Err(cleanup) = remove_file(target) {
            return Err(io::Error::other(format!(
                "Copy failed; partial output could not be removed: {cleanup}"
            )));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_alternate_streams_reserved_names_and_traversal() {
        for name in [
            "CON",
            "aux.txt",
            "foo:stream",
            "COM1.dat",
            "name ",
            "LPT².txt",
        ] {
            assert!(!valid_name(std::ffi::OsStr::new(name)), "{name}");
        }
        assert!(valid_name(std::ffi::OsStr::new("settings.toml")));
        assert!(validate(Path::new("relative/file")).is_err());
    }
    #[test]
    fn exclusive_writes_and_hardlink_protection() {
        let root = std::env::temp_dir().join(format!(
            "CleanDock-sec-test-{}-{}",
            std::process::id(),
            NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("settings.toml");
        assert!(!in_profile_data(Path::new(
            r"\\server\share\CleanDock\x.txt"
        )));
        write_new(&file, b"original").unwrap();
        assert!(write_new(&file, b"bad").is_err());
        let alias = root.join("alias.txt");
        fs::hard_link(&file, &alias).unwrap();
        assert!(write_atomic(&file, b"bad").is_err());
        assert_eq!(fs::read(&alias).unwrap(), b"original");
        fs::remove_file(alias).unwrap();
        write_atomic(&file, b"new").unwrap();
        assert_eq!(read(&file, 3).unwrap(), b"new");
        assert!(read(&file, 2).is_err());
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
