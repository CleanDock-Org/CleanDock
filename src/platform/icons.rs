//! Icon extraction through IShellItemImageFactory (the same path Explorer uses): 128px, alpha, no GDI hacks.
use crate::{bus::Event, platform::wide};
use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::PCWSTR,
    Win32::{Foundation::SIZE, Graphics::Gdi::*, System::Com::*, UI::Shell::*},
};

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<PathBuf> {
    let (tx, rx) = mpsc::channel::<PathBuf>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        while let Ok(p) = rx.recv() {
            let key = crate::types::key_of(&p);
            if let Some((w, h, rgba)) = load(&p, 128) {
                let _ = bus.send(Event::Icon {
                    key,
                    size: [w, h],
                    rgba: Arc::new(rgba),
                });
            }
        }
    });
    tx
}

fn load(path: &Path, px: i32) -> Option<(usize, usize, Vec<u8>)> {
    unsafe {
        let w = wide(path);
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None::<&IBindCtx>).ok()?;
        let hbm = item
            .GetImage(
                SIZE { cx: px, cy: px },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(
            HGDIOBJ(hbm.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut c_void),
        );
        let (bw, bh) = (bm.bmWidth, bm.bmHeight);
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
        if got == 0 {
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
}
