//! Keep Windows Widgets accessible without injecting into Explorer or hosting
//! other apps' widgets. TaskbarDa is a read-only Windows preference hint.
use windows::{
    core::w,
    Win32::{Foundation::ERROR_SUCCESS, System::Registry::*},
};

pub fn enabled() -> bool {
    unsafe {
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            w!("TaskbarDa"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        );
        // Builds where this setting does not exist still have Win+W.
        status != ERROR_SUCCESS || value != 0
    }
}
