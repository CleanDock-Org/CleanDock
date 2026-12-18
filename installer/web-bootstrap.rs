//! SDK-free, Windows-x64 launcher for the auditable web-bootstrap.ps1.
//! Compile with the MSVC Rust target and rust-lld (no Windows SDK needed).
//! The script is encoded only to preserve quoting on the CreateProcess command line.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};

#[link(name = "kernel32", kind = "raw-dylib")]
extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        pa: *mut u8,
        ta: *mut u8,
        inherit: i32,
        flags: u32,
        env: *mut u8,
        cwd: *const u16,
        startup: *mut StartupInfo,
        info: *mut ProcessInfo,
    ) -> i32;
    fn CloseHandle(h: isize) -> i32;
    fn ExitProcess(code: u32) -> !;
}
#[link(name = "user32", kind = "raw-dylib")]
extern "system" {
    fn MessageBoxA(hwnd: isize, text: *const u8, title: *const u8, flags: u32) -> i32;
}
#[repr(C)]
struct StartupInfo {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_chars: u32,
    y_chars: u32,
    fill: u32,
    flags: u32,
    show: u16,
    reserved_bytes: u16,
    reserved2: *mut u8,
    stdin: isize,
    stdout: isize,
    stderr: isize,
}
#[repr(C)]
struct ProcessInfo {
    process: isize,
    thread: isize,
    pid: u32,
    tid: u32,
}

const SCRIPT: &str = include_str!("web-bootstrap.ps1");
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const MAX: usize = 32767;
static mut CMD: [u16; MAX + 1] = [0; MAX + 1];

fn fail(message: &[u8]) -> ! {
    unsafe {
        MessageBoxA(
            0,
            message.as_ptr(),
            b"CleanDock Web Installer\0".as_ptr(),
            0x10,
        );
        ExitProcess(1)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail(b"The installer launcher encountered an internal error.\0")
}

unsafe fn append(cmd: *mut u16, n: &mut usize, c: u16) {
    if *n >= MAX {
        fail(b"The installer command line is too long.\0");
    }
    cmd.add(*n).write(c);
    *n += 1;
}
unsafe fn emit_group(cmd: *mut u16, n: &mut usize, bytes: &[u8; 3], count: usize) {
    let a = bytes[0];
    let b = bytes[1];
    let c = bytes[2];
    append(cmd, n, B64[(a >> 2) as usize] as u16);
    append(cmd, n, B64[(((a & 3) << 4) | (b >> 4)) as usize] as u16);
    append(
        cmd,
        n,
        if count > 1 {
            B64[(((b & 15) << 2) | (c >> 6)) as usize] as u16
        } else {
            b'=' as u16
        },
    );
    append(
        cmd,
        n,
        if count > 2 {
            B64[(c & 63) as usize] as u16
        } else {
            b'=' as u16
        },
    );
}

#[no_mangle]
pub extern "system" fn mainCRTStartup() -> ! {
    unsafe {
        let mut ps = [0u16; 1024];
        let mut len = GetSystemDirectoryW(ps.as_mut_ptr(), ps.len() as u32) as usize;
        if len == 0 || len + 64 >= ps.len() {
            fail(b"Could not find the Windows system directory.\0");
        }
        for ch in "\\WindowsPowerShell\\v1.0\\powershell.exe".encode_utf16() {
            ps[len] = ch;
            len += 1;
        }
        ps[len] = 0;
        let cmd = core::ptr::addr_of_mut!(CMD).cast::<u16>();
        let mut n = 0;
        append(cmd, &mut n, b'"' as u16);
        for &ch in &ps[..len] {
            append(cmd, &mut n, ch);
        }
        for ch in "\" -NoLogo -NoProfile -STA -EncodedCommand ".encode_utf16() {
            append(cmd, &mut n, ch);
        }
        let mut group = [0u8; 3];
        let mut used = 0;
        for line in SCRIPT.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            for unit in line.encode_utf16().chain(core::iter::once(10)) {
                for byte in unit.to_le_bytes() {
                    group[used] = byte;
                    used += 1;
                    if used == 3 {
                        emit_group(cmd, &mut n, &group, 3);
                        group = [0; 3];
                        used = 0;
                    }
                }
            }
        }
        if used != 0 {
            emit_group(cmd, &mut n, &group, used);
        }
        cmd.add(n).write(0);
        let mut startup: StartupInfo = core::mem::zeroed();
        startup.cb = core::mem::size_of::<StartupInfo>() as u32;
        let mut info: ProcessInfo = core::mem::zeroed();
        // No console window: the child creates an ordinary visible WinForms dialog.
        if CreateProcessW(
            ps.as_ptr(),
            cmd,
            null_mut(),
            null_mut(),
            0,
            0x08000000,
            null_mut(),
            null(),
            &mut startup,
            &mut info,
        ) == 0
        {
            fail(b"Could not start the Windows PowerShell installer. No files were installed.\0");
        }
        CloseHandle(info.thread);
        CloseHandle(info.process);
        ExitProcess(0)
    }
}

// A few compiler-generated memory operations are resolved without requiring
// any third-party runtime DLL. Volatile loops avoid recursive compiler lowering.
#[no_mangle]
pub unsafe extern "C" fn memset(dest: *mut c_void, value: i32, n: usize) -> *mut c_void {
    let mut i = 0;
    while i < n {
        dest.cast::<u8>().add(i).write_volatile(value as u8);
        i += 1;
    }
    dest
}
#[no_mangle]
pub unsafe extern "C" fn memcpy(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let mut i = 0;
    while i < n {
        dest.cast::<u8>()
            .add(i)
            .write_volatile(src.cast::<u8>().add(i).read_volatile());
        i += 1;
    }
    dest
}
#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let x = a.cast::<u8>().add(i).read_volatile();
        let y = b.cast::<u8>().add(i).read_volatile();
        if x != y {
            return i32::from(x) - i32::from(y);
        }
        i += 1;
    }
    0
}
