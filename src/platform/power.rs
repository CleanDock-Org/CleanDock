//! Read-only power status. Initial and periodic snapshots survive missed notifications,
//! Explorer restarts, resume, and subscription timing.
use crate::{bus::Event, types::PowerState};
use std::time::Duration;
use tokio::sync::broadcast::Sender;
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
    std::thread::spawn(move || {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let mut tick = 0u32;
        let mut previous = None;
        loop {
            let mut power = read().unwrap_or_default();
            if initialized {
                power = fallback(power);
            }
            if previous.as_ref() != Some(&power) {
                if tx.send(Event::Power(power.clone())).is_err() {
                    break;
                }
                previous = Some(power);
            }
            if tick % 20 == 0 {
                let health = if initialized {
                    crate::platform::battery::health_percent()
                } else {
                    None
                };
                let _ = tx.send(Event::BatteryHealth(health));
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(Duration::from_secs(3));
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
