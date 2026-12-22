//! WinRT radio controls. Access is requested only on explicit toggle, never on startup.
use crate::bus::Event;
use std::sync::mpsc;
use tokio::sync::broadcast::Sender;
use windows::{
    core::Result,
    Devices::Radios::*,
    Foundation::IAsyncOperation,
    Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};

pub enum RadioCmd {
    Set {
        kind: RadioKind,
        on: bool,
        access: IAsyncOperation<RadioAccessStatus>,
    },
    Refresh,
}
pub use crate::types::RadioSnapshot;

fn radios() -> Result<Vec<Radio>> {
    Ok(Radio::GetRadiosAsync()?.get()?.into_iter().collect())
}

fn state() -> RadioSnapshot {
    let mut s = RadioSnapshot::default();
    if let Ok(rs) = radios() {
        for r in rs {
            let (Ok(kind), Ok(value)) = (r.Kind(), r.State()) else {
                continue;
            };
            let on = match value {
                RadioState::On => true,
                RadioState::Off => false,
                _ => continue,
            };
            let slot = if kind == RadioKind::Bluetooth {
                &mut s.bluetooth
            } else if kind == RadioKind::WiFi {
                &mut s.wifi
            } else {
                continue;
            };
            *slot = Some(slot.unwrap_or(false) || on);
        }
    }
    if s.bluetooth == Some(true) {
        use windows::Devices::{
            Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice},
            Enumeration::DeviceInformation,
        };
        let selectors = [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
                BluetoothConnectionStatus::Connected,
            ),
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
                BluetoothConnectionStatus::Connected,
            ),
        ];
        for selector in selectors.into_iter().flatten() {
            if let Ok(list) =
                DeviceInformation::FindAllAsyncAqsFilter(&selector).and_then(|op| op.get())
            {
                for d in list {
                    if let Ok(name) = d.Name() {
                        let name = name.to_string();
                        if !name.is_empty() && !s.connected.contains(&name) {
                            s.connected.push(name);
                        }
                    }
                }
            }
        }
        s.connected.sort();
    }
    s
}

/// Called in the foreground UI event handler so Windows can show consent if needed.
pub fn request(bluetooth: bool, on: bool) -> Result<RadioCmd> {
    let kind = if bluetooth {
        RadioKind::Bluetooth
    } else {
        RadioKind::WiFi
    };
    Ok(RadioCmd::Set {
        kind,
        on,
        access: Radio::RequestAccessAsync()?,
    })
}

fn set(
    kind: RadioKind,
    on: bool,
    access: IAsyncOperation<RadioAccessStatus>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        access.get()? == RadioAccessStatus::Allowed,
        "Windows did not grant radio control. Use Windows Settings."
    );
    let mut found = false;
    for r in radios()? {
        if r.Kind()? == kind {
            found = true;
            let result = r
                .SetStateAsync(if on { RadioState::On } else { RadioState::Off })?
                .get()?;
            anyhow::ensure!(
                result == RadioAccessStatus::Allowed,
                "Radio change was denied by Windows."
            );
        }
    }
    anyhow::ensure!(found, "No controllable radio was found.");
    Ok(())
}

pub fn spawn(bus: Sender<Event>) -> mpsc::SyncSender<RadioCmd> {
    let (tx, rx) = mpsc::sync_channel::<RadioCmd>(16);
    std::thread::spawn(move || {
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return;
        }
        let mut prev = None;
        loop {
            let s = state();
            if prev.as_ref() != Some(&s) {
                let _ = bus.send(Event::Radios(s.clone()));
                prev = Some(s);
            }
            match rx.recv_timeout(super::resource_poll(5, 10, 20)) {
                Ok(cmd) => {
                    let result = match cmd {
                        RadioCmd::Set { kind, on, access } => set(kind, on, access),
                        RadioCmd::Refresh => Ok(()),
                    };
                    if let Err(e) = result {
                        let _ = bus.send(Event::Notice(e.to_string()));
                    }
                    prev = None;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        unsafe {
            CoUninitialize();
        }
    });
    tx
}
