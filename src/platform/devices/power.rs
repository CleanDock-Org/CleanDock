//! Power status and explicit Windows power actions. Initial and periodic snapshots survive missed notifications,
//! Explorer restarts, resume, and subscription timing.
use crate::{bus::Event, types::PowerState};
use std::sync::{mpsc, OnceLock};
use tokio::sync::broadcast::Sender;

static WAKE: OnceLock<mpsc::SyncSender<()>> = OnceLock::new();

pub(crate) fn refresh() {
    if let Some(tx) = WAKE.get() {
        let _ = tx.try_send(());
    }
}
use windows::{
    System::Power::{BatteryStatus, PowerManager, PowerSupplyStatus},
    Win32::System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    },
};

fn decode(s: SYSTEM_POWER_STATUS) -> PowerState {
    PowerState::from_win32(
        s.BatteryFlag,
        s.BatteryLifePercent,
        s.ACLineStatus,
        s.SystemStatusFlag,
        s.BatteryLifeTime,
    )
}

pub fn read() -> Option<PowerState> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe {
        GetSystemPowerStatus(&mut s).ok()?;
    }
    Some(decode(s))
}

fn fallback(mut power: PowerState) -> PowerState {
    // Prefer GetSystemPowerStatus, which is available even when WinRT is not.
    // PowerManager is a second documented source only for missing data.
    if power.battery_present.is_none() || !power.charging_known {
        if let Ok(status) = PowerManager::BatteryStatus() {
            power.battery_present = Some(status != BatteryStatus::NotPresent);
            if status == BatteryStatus::NotPresent {
                power.percent = None;
            }
            power.charging = status == BatteryStatus::Charging;
            power.charging_known = true;
        }
    }
    if power.battery_present == Some(true) && power.percent.is_none() {
        power.percent = PowerManager::RemainingChargePercent()
            .ok()
            .filter(|p| (0..=100).contains(p))
            .map(|p| p as u8);
    }
    if !power.ac_known {
        if let Ok(status) = PowerManager::PowerSupplyStatus() {
            power.ac_online = status != PowerSupplyStatus::NotPresent;
            power.ac_known = true;
        }
    }
    power
}

pub fn spawn(tx: Sender<Event>) {
    let (wake, rx) = mpsc::sync_channel(1);
    if WAKE.set(wake).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let mut health_at: Option<std::time::Instant> = None;
        let mut previous = None;
        let mut previous_health = None;
        loop {
            let mut power = read().unwrap_or_default();
            if initialized {
                power = fallback(power);
            }
            super::set_power_saving(power.battery_saver);
            if previous.as_ref() != Some(&power) {
                if tx.send(Event::Power(power.clone())).is_err() {
                    break;
                }
                previous = Some(power);
            }
            if health_at.is_none_or(|at| at.elapsed() >= super::resource_poll(60, 60, 120)) {
                health_at = Some(std::time::Instant::now());
                let health = if initialized {
                    crate::platform::battery::health_percent()
                } else {
                    None
                };
                if previous_health != Some(health) {
                    let _ = tx.send(Event::BatteryHealth(health));
                    previous_health = Some(health);
                }
            }
            match rx.recv_timeout(super::resource_poll(3, 8, 15)) {
                Ok(()) => {
                    previous = None;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if initialized {
            unsafe {
                CoUninitialize();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_actions_present_each_requested_option() {
        assert_eq!(
            PowerAction::ALL.map(PowerAction::label),
            ["Lock", "Sleep", "Shut down", "Restart", "Sign out"]
        );
    }

    #[test]
    fn unknown_is_not_charging_or_no_battery() {
        let s = decode(SYSTEM_POWER_STATUS {
            BatteryFlag: 255,
            BatteryLifePercent: 255,
            ACLineStatus: 255,
            BatteryLifeTime: u32::MAX,
            ..Default::default()
        });
        assert_eq!(s.battery_present, None);
        assert_eq!(s.percent, None);
        assert!(!s.charging && !s.ac_known);
    }
    #[test]
    fn desktop_has_no_battery() {
        let s = decode(SYSTEM_POWER_STATUS {
            BatteryFlag: 128,
            ACLineStatus: 1,
            BatteryLifePercent: 255,
            ..Default::default()
        });
        assert_eq!(s.battery_present, Some(false));
        assert!(s.ac_online && !s.charging);
    }
    #[test]
    fn laptop_charges_and_reports_percentage() {
        let s = decode(SYSTEM_POWER_STATUS {
            BatteryFlag: 8,
            ACLineStatus: 1,
            BatteryLifePercent: 72,
            ..Default::default()
        });
        assert_eq!(s.percent, Some(72));
        assert!(s.charging);
    }
}

// System actions are separate from status polling. No operation is triggered
// until the user explicitly chooses a power menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    Shutdown,
    Restart,
    SignOut,
}

impl PowerAction {
    pub const ALL: [Self; 5] = [
        Self::Lock,
        Self::Sleep,
        Self::Shutdown,
        Self::Restart,
        Self::SignOut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Sleep => "Sleep",
            Self::Shutdown => "Shut down",
            Self::Restart => "Restart",
            Self::SignOut => "Sign out",
        }
    }

    /// Request a graceful Windows session/power transition. Never use force
    /// flags: Windows and other apps retain their normal save/cancel behavior.
    pub fn execute(self) -> anyhow::Result<()> {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows::Win32::System::Shutdown::{
            ExitWindowsEx, LockWorkStation, EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT,
            SHTDN_REASON_FLAG_PLANNED,
        };

        static BUSY: AtomicBool = AtomicBool::new(false);
        anyhow::ensure!(
            BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "A power action is already in progress."
        );
        struct BusyGuard;
        impl Drop for BusyGuard {
            fn drop(&mut self) {
                BUSY.store(false, Ordering::Release);
            }
        }
        let _busy = BusyGuard;
        unsafe {
            match self {
                Self::Lock => {
                    LockWorkStation()?;
                    Ok(())
                }
                Self::SignOut => {
                    ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED)?;
                    Ok(())
                }
                Self::Sleep => with_shutdown_privilege(|| {
                    if SetSuspendState(0, 0, 0) == 0 {
                        anyhow::bail!(
                            "Windows could not enter sleep: {}",
                            windows::core::Error::from_win32()
                        )
                    } else {
                        Ok(())
                    }
                }),
                Self::Shutdown | Self::Restart => with_shutdown_privilege(|| {
                    let flags = if self == Self::Shutdown {
                        EWX_POWEROFF
                    } else {
                        EWX_REBOOT
                    };
                    ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED)?;
                    Ok(())
                }),
            }
        }
    }
}

// SetSuspendState uses Win32 BOOLEAN (one byte), not BOOL (four bytes).
// Link to the documented Windows power API without relying on a wrapper's
// BOOLEAN conversion; all three false values request ordinary sleep.
#[link(name = "PowrProf")]
extern "system" {
    fn SetSuspendState(hibernate: u8, force_critical: u8, disable_wake_event: u8) -> u8;
}

/// Temporarily enable only the shutdown privilege already assigned to the
/// current user. Restore its original state and close the handle on every path.
fn with_shutdown_privilege(f: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<()> {
    use windows::{
        core::w,
        Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, HANDLE, LUID},
            Security::{
                AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
                SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
            },
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    struct Restore<'a> {
        token: &'a Token,
        previous: TOKEN_PRIVILEGES,
    }
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            unsafe {
                let _ =
                    AdjustTokenPrivileges(self.token.0, false, Some(&self.previous), 0, None, None);
            }
        }
    }

    unsafe {
        let mut handle = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut handle,
        )?;
        let token = Token(handle);
        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, w!("SeShutdownPrivilege"), &mut luid)?;
        let requested = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let mut previous = TOKEN_PRIVILEGES::default();
        let mut returned = 0;
        AdjustTokenPrivileges(
            token.0,
            false,
            Some(&requested),
            std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
            Some(&mut previous),
            Some(&mut returned),
        )?;
        let assigned = GetLastError() != ERROR_NOT_ALL_ASSIGNED;
        let _restore = Restore {
            token: &token,
            previous,
        };
        anyhow::ensure!(
            assigned,
            "Windows has not granted this account the shutdown privilege."
        );
        f()
    }
}
