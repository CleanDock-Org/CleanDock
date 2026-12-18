//! "Start with Windows" via HKCU\...\Run (per-user, no elevation).
use crate::platform::wide;
use windows::{
    core::w,
    Win32::{Foundation::*, System::Registry::*},
};

const KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: windows::core::PCWSTR = w!("CleanDock");

pub fn is_enabled() -> bool {
    unsafe {
        let mut size = 0u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        ) == ERROR_SUCCESS
            && size > 2
    }
}

pub fn set(on: bool) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, KEY, 0, KEY_SET_VALUE, &mut k) != ERROR_SUCCESS {
            return;
        }
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let v = wide(format!("\"{}\"", exe.display()));
                let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
                let _ = RegSetValueExW(k, NAME, 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(k, NAME);
        }
        let _ = RegCloseKey(k);
    }
}
