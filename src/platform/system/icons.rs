//! Icon extraction through IShellItemImageFactory (the same path Explorer uses): 128px, alpha, no GDI hacks.
use crate::{bus::Event, platform::wide};
use std::{
    collections::VecDeque,
    ffi::c_void,
    io::Read,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::*,
        System::Com::*,
        UI::Shell::{Common::ITEMIDLIST, *},
    },
};

// Only local executable/artwork icons are persisted. Shell namespace items,
// shortcuts and folders may change independently of their source file.
const CACHE_BYTES: usize = 128 * 128 * 4;
const CACHE_HEADER: usize = 32 + 2 + 2 + 32;
const CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const CACHE_LIMIT: usize = 240;
static CLEAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DISK_BYTES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn request_clear() {
    CLEAR.store(true, std::sync::atomic::Ordering::Release);
}
pub(crate) fn disk_bytes() -> u64 {
    DISK_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

fn fingerprint(path: &Path) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Prefix};
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        || !path.extension().is_some_and(|e| {
            ["exe", "ico", "png"]
                .iter()
                .any(|ext| e.eq_ignore_ascii_case(ext))
        })
    {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(b"DesktopUI icon cache v1 / 128px");
    hash.update(crate::types::key_of(path).as_bytes());
    hash.update(meta.file_size().to_le_bytes());
    hash.update(meta.last_write_time().to_le_bytes());
    hash.update(meta.creation_time().to_le_bytes());
    Some(hash.finalize().into())
}

fn cache_name(key: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}.cdicon", Sha256::digest(key.as_bytes()))
}

fn encode_icon(stamp: &[u8; 32], size: [usize; 2], rgba: &[u8]) -> Option<Vec<u8>> {
    use sha2::{Digest, Sha256};
    let [w, h] = size;
    if !(1..=128).contains(&w) || !(1..=128).contains(&h) || rgba.len() != w * h * 4 {
        return None;
    }
    let mut data = Vec::with_capacity(CACHE_HEADER + rgba.len());
    data.extend_from_slice(stamp);
    data.extend_from_slice(&(w as u16).to_le_bytes());
    data.extend_from_slice(&(h as u16).to_le_bytes());
    data.extend_from_slice(&Sha256::digest(rgba));
    data.extend_from_slice(rgba);
    Some(data)
}

fn decode_icon(stamp: &[u8; 32], data: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    use sha2::{Digest, Sha256};
    if data.len() < CACHE_HEADER || data[..32] != stamp[..] {
        return None;
    }
    let w = u16::from_le_bytes(data[32..34].try_into().ok()?) as usize;
    let h = u16::from_le_bytes(data[34..36].try_into().ok()?) as usize;
    let rgba = &data[CACHE_HEADER..];
    if !(1..=128).contains(&w)
        || !(1..=128).contains(&h)
        || rgba.len() != w * h * 4
        || Sha256::digest(rgba)[..] != data[36..68]
    {
        return None;
    }
    Some((w, h, rgba.to_vec()))
}

/// Only remove files matching the cache's own naming convention; protected
/// storage rejects reparse points and hard links. Never sweep user data.
fn clean_cache(dir: &Path) -> std::io::Result<()> {
    maintain_cache(dir, false)
}
fn maintain_cache(dir: &Path, clear: bool) -> std::io::Result<()> {
    let _guard = crate::protected_storage::directory(dir, true)?;
    let mut keep = Vec::new();
    for (index, entry) in std::fs::read_dir(dir)?.enumerate() {
        if index >= 4096 {
            return Err(std::io::Error::other(
                "Icon cache exceeds maintenance limit",
            ));
        }
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().and_then(|n| n.strip_suffix(".cdicon")) else {
            continue;
        };
        if name.len() != 64 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let meta = entry.path().symlink_metadata()?;
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified()?;
        if clear
            || meta.len() > (CACHE_HEADER + CACHE_BYTES) as u64
            || modified.elapsed().map_or(true, |age| age >= CACHE_TTL)
        {
            crate::protected_storage::remove_file(&entry.path())?;
        } else {
            keep.push((modified, entry.path(), meta.len()));
        }
    }
    keep.sort_unstable();
    let excess = keep.len().saturating_sub(CACHE_LIMIT);
    let bytes = keep.iter().skip(excess).map(|(_, _, len)| *len).sum();
    for (_, path, _) in keep.into_iter().take(excess) {
        crate::protected_storage::remove_file(&path)?;
    }
    DISK_BYTES.store(bytes, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

fn load_cached(dir: &Path, key: &str, stamp: &[u8; 32]) -> Option<(usize, usize, Vec<u8>)> {
    let path = dir.join(cache_name(key));
    let age = path
        .symlink_metadata()
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()?;
    if age >= CACHE_TTL {
        return None;
    }
    let bytes = crate::protected_storage::read(&path, CACHE_HEADER + CACHE_BYTES).ok()?;
    decode_icon(stamp, &bytes)
}

pub fn spawn(bus: Sender<Event>) -> mpsc::SyncSender<PathBuf> {
    let (tx, rx) = mpsc::sync_channel::<PathBuf>(128);
    std::thread::spawn(move || {
        let mut worker = super::shell_worker::Worker::default();
        let mut disk = dirs::cache_dir().map(|dir| dir.join("DesktopUI").join("icons-v1"));
        if disk.as_ref().is_some_and(|dir| clean_cache(dir).is_err()) {
            tracing::warn!("Persistent icon cache unavailable; using memory cache");
            disk = None;
        }
        let mut writes = 0usize;
        let mut disk_budget = crate::write_budget::Window::new(16, Duration::from_secs(300));
        let mut maintenance_at = Instant::now();
        let mut cache: VecDeque<(String, Option<[u8; 32]>, Instant, [usize; 2], Arc<Vec<u8>>)> =
            VecDeque::new();
        loop {
            let clear_cache = |cache: &mut VecDeque<_>| {
                if CLEAR.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    cache.clear();
                    if let Some(dir) =
                        dirs::cache_dir().map(|dir| dir.join("DesktopUI").join("icons-v1"))
                    {
                        if let Err(error) = maintain_cache(&dir, true) {
                            tracing::warn!("Icon cache cleanup incomplete: {:?}", error.kind());
                        }
                    }
                }
            };
            clear_cache(&mut cache);
            let p = match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(path) => path,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    worker.release();
                    if maintenance_at.elapsed() >= Duration::from_secs(600) {
                        if disk.as_ref().is_some_and(|dir| clean_cache(dir).is_err()) {
                            tracing::warn!("Icon cache maintenance failed; disabling disk cache");
                            disk = None;
                        }
                        writes = 0;
                        maintenance_at = Instant::now();
                        cache.clear();
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            clear_cache(&mut cache);
            let limit = if crate::platform::constrained_resources() {
                24
            } else {
                64
            };
            while cache.len() > limit {
                cache.pop_front();
            }
            let key = crate::types::key_of(&p);
            let stamp = fingerprint(&p);
            cache.retain(|(k, st, at, _, _)| {
                at.elapsed() < Duration::from_secs(300) && (k != &key || st == &stamp)
            });
            if let Some(index) = cache.iter().position(|(k, _, _, _, _)| k == &key) {
                if let Some(entry) = cache.remove(index) {
                    let _ = bus.send(Event::Icon {
                        key,
                        size: entry.3,
                        rgba: entry.4.clone(),
                    });
                    cache.push_back(entry);
                    continue;
                }
            }
            let cached = disk
                .as_ref()
                .zip(stamp.as_ref())
                .and_then(|(dir, stamp)| load_cached(dir, &key, stamp));
            let hit = cached.is_some();
            if let Some((w, h, rgba)) = cached.or_else(|| {
                match worker.request(
                    super::shell_worker::Request::Icon(p.clone()),
                    Duration::from_secs(4),
                ) {
                    Some(super::shell_worker::Reply::Icon(icon)) => icon.filter(|(w, h, rgba)| {
                        (1..=128).contains(w)
                            && (1..=128).contains(h)
                            && rgba.len() == (*w) * (*h) * 4
                    }),
                    _ => None,
                }
            }) {
                let rgba = Arc::new(rgba);
                if rgba.len() <= CACHE_BYTES {
                    let limit = if crate::platform::constrained_resources() {
                        24
                    } else {
                        64
                    };
                    while cache.len() >= limit {
                        cache.pop_front();
                    }
                    cache.push_back((key.clone(), stamp, Instant::now(), [w, h], rgba.clone()));
                }
                // Deliver first; durable cache writes must not delay the
                // first paint of the icon that has just been extracted.
                let _ = bus.send(Event::Icon {
                    key: key.clone(),
                    size: [w, h],
                    rgba: rgba.clone(),
                });
                // Do not cache an extraction if the source changed during it.
                if !hit
                    && stamp.is_some()
                    && disk.is_some()
                    && disk_budget.delay(Instant::now()).is_zero()
                    && fingerprint(&p) == stamp
                {
                    if let Some((dir, stamp)) = disk.as_ref().zip(stamp.as_ref()) {
                        if let Some(data) = encode_icon(stamp, [w, h], &rgba)
                            .filter(|_| disk_budget.take(Instant::now()))
                        {
                            if let Err(e) = crate::protected_storage::write_atomic(
                                &dir.join(cache_name(&key)),
                                &data,
                            ) {
                                tracing::debug!("Icon cache write skipped: {:?}", e.kind());
                            }
                            writes += 1;
                        }
                    }
                }
            } else {
                let _ = bus.send(Event::Icon {
                    key,
                    size: [0, 0],
                    rgba: Arc::new(Vec::new()),
                });
            }
            if writes >= 16 || maintenance_at.elapsed() >= Duration::from_secs(600) {
                if disk.as_ref().is_some_and(|dir| clean_cache(dir).is_err()) {
                    tracing::warn!("Icon cache maintenance failed; disabling disk cache");
                    disk = None;
                }
                writes = 0;
                maintenance_at = Instant::now();
            }
        }
        worker.release();
    });
    tx
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn cache_names_do_not_disclose_source_paths() {
        let name = cache_name(r"C:\Users\Example\app.exe");
        let digest = name.strip_suffix(".cdicon").unwrap();
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn validates_size_source_and_payload() {
        let stamp = [7; 32];
        let pixels = vec![255; 4 * 16 * 16];
        let mut data = encode_icon(&stamp, [16, 16], &pixels).unwrap();
        assert_eq!(decode_icon(&stamp, &data), Some((16, 16, pixels)));
        assert!(decode_icon(&[8; 32], &data).is_none());
        assert!(decode_icon(&stamp, &data[..30]).is_none());
        data[CACHE_HEADER] = 0;
        assert!(decode_icon(&stamp, &data).is_none());
        assert!(encode_icon(&stamp, [129, 1], &[0; 516]).is_none());
    }
}

/// A source identity from the Windows media session is either a registered
/// AppsFolder application ID or, for some desktop players, a local EXE path.
/// Never interpret arbitrary source IDs as shell commands or network paths.
pub(super) fn media_source_name(id: &str) -> Option<String> {
    let path = Path::new(id);
    let bytes = id.as_bytes();
    let local_exe = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && path.is_file();
    let parsing = if local_exe {
        id.to_owned()
    } else if !id.is_empty()
        && id.len() <= 512
        && !id
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '"'))
    {
        format!("shell:AppsFolder\\{id}")
    } else {
        return None;
    };
    unsafe {
        let parsing = wide(parsing);
        let item: IShellItem =
            match SHCreateItemFromParsingName(PCWSTR(parsing.as_ptr()), None::<&IBindCtx>) {
                Ok(item) => item,
                Err(_) => return None,
            };
        item.GetDisplayName(SIGDN_NORMALDISPLAY)
            .ok()
            .and_then(|name| {
                let result = name.to_string().ok();
                CoTaskMemFree(Some(name.0 as *const _));
                result.filter(|s| !s.trim().is_empty())
            })
    }
}

pub(super) fn load(path: &Path, px: i32) -> Option<(usize, usize, Vec<u8>)> {
    // Custom artwork is decoded from a bounded local file, never through
    // an executable or a shell verb. Invalid artwork leaves the app fallback.
    if matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        let format = path.extension().and_then(|ext| {
            if ext.eq_ignore_ascii_case("ico") {
                Some(image::ImageFormat::Ico)
            } else if ext.eq_ignore_ascii_case("png") {
                Some(image::ImageFormat::Png)
            } else {
                None
            }
        });
        if let Some(format) = format {
            let mut bytes = Vec::new();
            const MAX_BYTES: usize = 4 * 1024 * 1024;
            std::fs::File::open(path)
                .ok()?
                .take((MAX_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > MAX_BYTES {
                return None;
            }
            let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc = Some(64 * 1024 * 1024);
            reader.limits(limits);
            let rgba = reader
                .decode()
                .ok()?
                .thumbnail(px as u32, px as u32)
                .into_rgba8();
            return Some((
                rgba.width() as usize,
                rgba.height() as usize,
                rgba.into_raw(),
            ));
        }
    }
    unsafe {
        let w = super::launcher::parsing_name(path);
        let item: IShellItemImageFactory =
            match SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None::<&IBindCtx>) {
                Ok(factory) => factory,
                Err(_) => {
                    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                    SHParseDisplayName(PCWSTR(w.as_ptr()), None::<&IBindCtx>, &mut pidl, 0, None)
                        .ok()?;
                    let factory: windows::core::Result<IShellItemImageFactory> =
                        SHCreateItemFromIDList(pidl);
                    CoTaskMemFree(Some(pidl as *const _));
                    factory.ok()?
                }
            };
        load_image(&item, px)
    }
}

unsafe fn load_image(item: &IShellItemImageFactory, px: i32) -> Option<(usize, usize, Vec<u8>)> {
    let hbm = item
        .GetImage(
            SIZE { cx: px, cy: px },
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        )
        .ok()?;
    let mut bm = BITMAP::default();
    let object_size = GetObjectW(
        HGDIOBJ(hbm.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut c_void),
    );
    let (bw, bh) = (bm.bmWidth, bm.bmHeight);
    if object_size == 0 || !(1..=1024).contains(&bw) || !(1..=1024).contains(&bh) {
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        return None;
    }
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: bw,
        biHeight: -bh,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    let dc = GetDC(None);
    if dc.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        return None;
    }
    let got = GetDIBits(
        dc,
        hbm,
        0,
        bh as u32,
        Some(buf.as_mut_ptr() as *mut c_void),
        &mut bi,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    let _ = DeleteObject(HGDIOBJ(hbm.0));
    if got != bh {
        return None;
    }
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2);
    } // BGRA -> RGBA (premultiplied)
    if buf.chunks_exact(4).all(|p| p[3] == 0) {
        for p in buf.chunks_exact_mut(4) {
            p[3] = 255;
        }
    }
    if bw > px || bh > px {
        let image = image::RgbaImage::from_raw(bw as u32, bh as u32, buf)?;
        let reduced = image::DynamicImage::ImageRgba8(image)
            .thumbnail(px as u32, px as u32)
            .into_rgba8();
        return Some((
            reduced.width() as usize,
            reduced.height() as usize,
            reduced.into_raw(),
        ));
    }
    Some((bw as usize, bh as usize, buf))
}
