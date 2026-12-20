//! On-demand paired and nearby classic/LE devices; normal Windows pairing
//! ceremony when supported. There is no generic Win32 connect/disconnect API.
use crate::{
    bus::Event,
    types::{BluetoothEntry, BluetoothList},
};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{Result, HSTRING},
    Devices::{
        Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice},
        Enumeration::*,
    },
    Win32::System::Com::*,
};

pub enum Cmd {
    Scan,
    Refresh,
    Pair(String),
    Unpair(String),
}

fn selectors(paired: bool) -> [Result<HSTRING>; 2] {
    [
        BluetoothDevice::GetDeviceSelectorFromPairingState(paired),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired),
    ]
}
fn connected_ids() -> HashSet<String> {
    let mut result = HashSet::new();
    for selector in [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
            BluetoothConnectionStatus::Connected,
        ),
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
            BluetoothConnectionStatus::Connected,
        ),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(list) =
            DeviceInformation::FindAllAsyncAqsFilter(&selector).and_then(|op| op.get())
        {
            for item in list {
                if let Ok(id) = item.Id() {
                    result.insert(id.to_string());
                }
            }
        }
    }
    result
}
fn enumerate(
    paired: bool,
    items: &mut HashMap<String, BluetoothEntry>,
    connected: &HashSet<String>,
) -> anyhow::Result<()> {
    let mut success = false;
    let mut last_error = None;
    for s in selectors(paired) {
        match s
            .and_then(|s| DeviceInformation::FindAllAsyncAqsFilter(&s))
            .and_then(|op| op.get())
        {
            Ok(list) => {
                success = true;
                for d in list {
                    let (Ok(id), Ok(name), Ok(pairing)) = (d.Id(), d.Name(), d.Pairing()) else {
                        continue;
                    };
                    let id = id.to_string();
                    let name = name.to_string();
                    if name.trim().is_empty() {
                        continue;
                    }
                    let is_paired = pairing.IsPaired().unwrap_or(paired);
                    let entry = BluetoothEntry {
                        id: id.clone(),
                        name,
                        paired: is_paired,
                        connected: connected.contains(&id),
                        can_pair: pairing.CanPair().unwrap_or(false),
                    };
                    items.insert(id, entry);
                }
            }
            Err(e) => last_error = Some(e),
        }
    }
    if !success {
        if let Some(e) = last_error {
            return Err(e.into());
        }
    }
    Ok(())
}
fn list(map: &HashMap<String, BluetoothEntry>) -> Vec<BluetoothEntry> {
    let mut result: Vec<_> = map.values().cloned().collect();
    result.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(b.paired.cmp(&a.paired))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    result
}
fn publish(
    bus: &Sender<Event>,
    map: &HashMap<String, BluetoothEntry>,
    busy: bool,
    message: Option<String>,
) {
    let _ = bus.send(Event::BluetoothList(BluetoothList {
        devices: list(map),
        busy,
        message,
    }));
}

fn pair(id: &str, remove: bool) -> anyhow::Result<()> {
    let d = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.get()?;
    let pairing = d.Pairing()?;
    if remove {
        let status = pairing.UnpairAsync()?.get()?.Status()?;
        anyhow::ensure!(
            status == DeviceUnpairingResultStatus::Unpaired
                || status == DeviceUnpairingResultStatus::AlreadyUnpaired,
            "Windows did not confirm removal: {status:?}"
        );
    } else {
        let status = pairing.PairAsync()?.get()?.Status()?;
        anyhow::ensure!(status==DevicePairingResultStatus::Paired||status==DevicePairingResultStatus::AlreadyPaired,"Windows did not confirm pairing: {status:?}. Some devices require Windows pairing settings.");
    }
    Ok(())
}
pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            let _ = bus.send(Event::BluetoothList(BluetoothList {
                message: Some("Windows Bluetooth initialization failed.".into()),
                ..Default::default()
            }));
            return;
        }
        let mut items = HashMap::new();
        while let Ok(cmd) = rx.recv() {
            publish(&bus, &items, true, None);
            let mut message = None;
            let scan = matches!(&cmd, Cmd::Scan);
            match cmd {
                Cmd::Pair(id) => {
                    if let Err(e) = pair(&id, false) {
                        message = Some(e.to_string());
                    }
                }
                Cmd::Unpair(id) => {
                    if let Err(e) = pair(&id, true) {
                        message = Some(e.to_string());
                    }
                }
                _ => {}
            }
            let connected = connected_ids();
            // Keep discovery results on an ordinary refresh but update paired/connected status.
            if scan {
                items.clear();
            } else {
                items.retain(|_, e| !e.paired);
                for e in items.values_mut() {
                    e.connected = connected.contains(&e.id);
                }
            }
            if let Err(e) = enumerate(true, &mut items, &connected) {
                message = Some(format!("Bluetooth devices unavailable: {e}"));
            }
            if scan {
                publish(
                    &bus,
                    &items,
                    true,
                    Some("Looking for nearby Bluetooth devices…".into()),
                );
                if let Err(e) = enumerate(false, &mut items, &connected) {
                    message = Some(format!("Discovery unavailable: {e}"));
                }
            }
            publish(&bus, &items, false, message);
        }
        unsafe {
            CoUninitialize();
        }
    });
    tx
}
