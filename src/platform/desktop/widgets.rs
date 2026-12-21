//! Keep Windows Widgets accessible without injecting into Explorer or hosting
//! other apps' widgets. Read-only registry hints plus the documented Win+W
//! shortcut. We never change the user's settings.
//!
//! Public API: availability(), enabled(), activate().
//!
//! windows crate 0.58 features: Win32_Foundation, Win32_System_Registry,
//! Win32_UI_Input_KeyboardAndMouse
#![allow(dead_code)]

use std::process::Command;

use windows::{
    core::{w, PCWSTR},
    Win32::{Foundation::ERROR_SUCCESS, System::Registry::*, UI::Input::KeyboardAndMouse::*},
};

// First Windows 11 build. Widgets (and Win+W opening it) doesn't exist before.
const WIN11_MIN_BUILD: u32 = 22000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    // Windows 10 or older: Win+W opens something else entirely.
    Unsupported,
    // Turned off by the user in Taskbar settings.
    HiddenByUser,
    // Disabled by Group Policy / MDM. The user can't re-enable it.
    BlockedByPolicy,
}

// What activate() actually did, so the caller can react.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    // Win+W was sent; Widgets should be toggling.
    Opened,
    // Widgets is switched off by the user, so Taskbar settings was opened.
    SentToSettings,
    // Nothing the user can do (Windows 10, blocked by policy, or Settings
    // failed to launch).
    Unavailable(Availability),
    // Windows rejected the synthetic input (e.g. an elevated window has focus).
    InputBlocked,
}

// ---------------------------------------------------------------- registry --

fn read_dword(hive: HKEY, subkey: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            hive,
            subkey,
            name,
            // 64-bit view so a 32-bit build isn't silently WOW64-redirected.
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

fn read_string(hive: HKEY, subkey: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * size_of::<u16>()) as u32; // bytes
    let status = unsafe {
        RegGetValueW(
            hive,
            subkey,
            name,
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    // size counts bytes including the terminating NUL.
    let chars = (size as usize / size_of::<u16>()).saturating_sub(1);
    Some(String::from_utf16_lossy(buf.get(..chars)?))
}

fn windows_build() -> Option<u32> {
    read_string(
        HKEY_LOCAL_MACHINE,
        w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
        w!("CurrentBuildNumber"),
    )?
    .trim()
    .parse()
    .ok()
}

// ---------------------------------------------------------------- decision --

// Pure decision logic, split out so it can be unit-tested.
// Unreadable values fail open: if a key is missing, assume the default
// (Widgets on), since builds without these keys still have Win+W.
fn classify(build: Option<u32>, policy: Option<u32>, taskbar_da: Option<u32>) -> Availability {
    if matches!(build, Some(b) if b < WIN11_MIN_BUILD) {
        Availability::Unsupported
    } else if policy == Some(0) {
        Availability::BlockedByPolicy
    } else if taskbar_da == Some(0) {
        Availability::HiddenByUser
    } else {
        Availability::Available
    }
}

pub fn availability() -> Availability {
    classify(
        windows_build(),
        read_dword(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Policies\\Microsoft\\Dsh"),
            w!("AllowNewsAndInterests"),
        ),
        read_dword(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            w!("TaskbarDa"),
        ),
    )
}

pub fn enabled() -> bool {
    availability() == Availability::Available
}

// ----------------------------------------------------------------- actions --

// Sends Win+W. Returns true only if every key event was accepted.
fn send_win_w() -> bool {
    let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let seq = [
        key(VK_LWIN, KEYBD_EVENT_FLAGS(0)),
        key(VK_W, KEYBD_EVENT_FLAGS(0)),
        key(VK_W, KEYEVENTF_KEYUP),
        key(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(&seq, size_of::<INPUT>() as i32) };
    sent as usize == seq.len()
}

// Opens Settings > Personalization > Taskbar, where the Widgets toggle lives.
fn open_taskbar_settings() -> bool {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Command::new(std::path::PathBuf::from(root).join("explorer.exe"))
        .arg("ms-settings:taskbar")
        .spawn()
        .is_ok()
}

// One call for "the user clicked Widgets".
pub fn activate() -> Outcome {
    match availability() {
        Availability::Available => {
            if send_win_w() {
                Outcome::Opened
            } else {
                Outcome::InputBlocked
            }
        }
        Availability::HiddenByUser => {
            if open_taskbar_settings() {
                Outcome::SentToSettings
            } else {
                Outcome::Unavailable(Availability::HiddenByUser)
            }
        }
        other => Outcome::Unavailable(other),
    }
}

// ------------------------------------------------------------------- tests --

#[cfg(test)]
mod tests {
    use super::{classify, Availability as A};

    #[test]
    fn defaults_fail_open() {
        assert_eq!(classify(None, None, None), A::Available);
        assert_eq!(classify(Some(22631), None, Some(1)), A::Available);
    }

    #[test]
    fn user_toggle() {
        assert_eq!(classify(Some(22631), None, Some(0)), A::HiddenByUser);
    }

    #[test]
    fn policy_beats_user_toggle() {
        assert_eq!(classify(Some(26100), Some(0), Some(1)), A::BlockedByPolicy);
        assert_eq!(classify(Some(26100), Some(0), Some(0)), A::BlockedByPolicy);
    }

    #[test]
    fn windows_10_is_unsupported() {
        assert_eq!(classify(Some(19045), None, None), A::Unsupported);
        assert_eq!(classify(Some(21999), Some(1), Some(1)), A::Unsupported);
        assert_eq!(classify(Some(22000), None, None), A::Available);
    }
}
