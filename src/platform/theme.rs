//! Light/dark theme: registry change notification (read-only), no polling.
use crate::bus::Event;
use std::ffi::c_void;
use tokio::sync::broadcast::Sender;
use windows::{
    core::w,
    Win32::{Foundation::*, System::Registry::*},
};

pub fn spawn(bus: Sender<Event>) {
    std::thread::spawn(move || unsafe {
        let mut key = HKEY::default();
        let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_NOTIFY | KEY_READ, &mut key)
            != ERROR_SUCCESS
        {
            return;
        }
        loop {
            let mut v = 1u32;
            let mut sz = 4u32;
            let _ = RegGetValueW(
                key,
                None,
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut u32 as *mut c_void),
                Some(&mut sz),
            );
            let _ = bus.send(Event::Theme { light: v != 0 });
            if RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_LAST_SET, None, false)
                != ERROR_SUCCESS
            {
                break;
            }
        }
    });
}

pub fn read() -> Option<bool> {
    unsafe {
        let mut v = 0u32;
        let mut sz = 4u32;
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut sz),
        );
        (result == ERROR_SUCCESS).then_some(v != 0)
    }
}
