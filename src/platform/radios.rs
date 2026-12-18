//! Bluetooth on/off through the supported WinRT Radios API.
use crate::bus::Event;
use std::sync::mpsc;
use tokio::sync::broadcast::Sender;
use windows::{
    core::Result,
    Devices::Radios::*,
    Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
};

pub enum RadioCmd { SetBluetooth(bool) }

fn bt_radios() -> Result<Vec<Radio>> {
    let _ = Radio::RequestAccessAsync()?.get()?;
    Ok(Radio::GetRadiosAsync()?.get()?.into_iter().filter(|r| r.Kind().map_or(false, |k| k == RadioKind::Bluetooth)).collect())
}

fn state() -> Option<bool> {
    let r = bt_radios().ok()?;
    r.first().and_then(|r| r.State().ok()).map(|s| s == RadioState::On)
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<RadioCmd> {
    let (tx, rx) = mpsc::channel::<RadioCmd>();
    std::thread::spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let _ = bus.send(Event::Bluetooth(state()));
        while let Ok(RadioCmd::SetBluetooth(on)) = rx.recv() {
            if let Ok(rs) = bt_radios() {
                for r in rs {
                    if let Ok(op) = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }) { let _ = op.get(); }
                }
            }
            let _ = bus.send(Event::Bluetooth(state()));
        }
    });
    tx
}
