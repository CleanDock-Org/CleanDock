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

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<PathBuf> {
    let (tx, rx) = mpsc::channel::<PathBuf>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        // Bounded, time-limited cache. Failed extractions remain retryable.
        let mut cache: VecDeque<(String, Instant, [usize; 2], Arc<Vec<u8>>)> = VecDeque::new();
        while let Ok(p) = rx.recv() {
            let key = crate::types::key_of(&p);
            cache.retain(|(_, at, _, _)| at.elapsed() < Duration::from_secs(300));
            if let Some(index) = cache.iter().position(|(k, _, _, _)| k == &key) {
                if let Some(entry) = cache.remove(index) {
                    let _ = bus.send(Event::Icon {
                        key,
                        size: entry.2,
                        rgba: entry.3.clone(),
                    });
                    cache.push_back(entry);
                    continue;
                }
            }
            if let Some((w, h, rgba)) = load(&p, 128) {
                let rgba = Arc::new(rgba);
                // Oversized Shell results may be displayed but not retained twice.
                if rgba.len() <= 128 * 128 * 4 {
                    if cache.len() >= 64 {
                        cache.pop_front();
                    }
                    cache.push_back((key.clone(), Instant::now(), [w, h], rgba.clone()));
                }
                let _ = bus.send(Event::Icon {
                    key,
                    size: [w, h],
                    rgba,
                });
            }
        }
    });
    tx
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

fn load(path: &Path, px: i32) -> Option<(usize, usize, Vec<u8>)> {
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
    Some((bw as usize, bh as usize, buf))
}
