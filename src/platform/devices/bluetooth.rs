//! On-demand paired and nearby classic/LE devices. Pairing handles
//! confirm-only devices; anything needing a PIN goes through Windows settings.
//! There is no generic Win32 connect/disconnect API.
use crate::{
    bus::Event,
    types::{BluetoothEntry, BluetoothList},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::mpsc,
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::HSTRING,
    Devices::{
        Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice},
        Enumeration::*,
    },
    Foundation::TypedEventHandler,
    Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    Scan,
    Refresh,
    Pair(String),
    Unpair(String),
}

type Devices = HashMap<String, BluetoothEntry>;

fn find(selector: &HSTRING) -> windows::core::Result<Vec<DeviceInformation>> {
    Ok(DeviceInformation::FindAllAsyncAqsFilter(selector)?
        .get()?
        .into_iter()
        .collect())
}

/// Classic and LE results together. Fails only if both queries fail, so a
/// radio without one of them still lists the other.
fn find_both(
    selectors: [windows::core::Result<HSTRING>; 2],
) -> windows::core::Result<Vec<DeviceInformation>> {
    let [classic, le] = selectors.map(|s| s.and_then(|s| find(&s)));
    match (classic, le) {
        (Ok(mut a), Ok(b)) => {
            a.extend(b);
            Ok(a)
        }
        (Ok(found), Err(_)) | (Err(_), Ok(found)) => Ok(found),
        (Err(e), Err(_)) => Err(e),
    }
}

/// `None` means the status is unknown, not that nothing is connected.
fn connected_ids() -> Option<HashSet<String>> {
    let status = BluetoothConnectionStatus::Connected;
    let found = find_both([
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(status),
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(status),
    ])
    .ok()?;
    Some(
        found
            .iter()
            .filter_map(|d| d.Id().ok())
            .map(|id| id.to_string())
            .collect(),
    )
}

fn entry(d: &DeviceInformation, paired: bool) -> Option<BluetoothEntry> {
    let name = d.Name().ok()?.to_string();
    if name.trim().is_empty() {
        return None;
    }
    let pairing = d.Pairing().ok()?;
    Some(BluetoothEntry {
        id: d.Id().ok()?.to_string(),
        name,
        paired: pairing.IsPaired().unwrap_or(paired),
        connected: false,
        can_pair: pairing.CanPair().unwrap_or(false),
    })
}

fn enumerate(paired: bool) -> windows::core::Result<Devices> {
    let found = find_both([
        BluetoothDevice::GetDeviceSelectorFromPairingState(paired),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired),
    ])?;
    Ok(found
        .iter()
        .filter_map(|d| entry(d, paired))
        .map(|e| (e.id.clone(), e))
        .collect())
}

/// Replaces the paired entries, keeping nearby (unpaired) results. A failed
/// query passes `None`, which leaves the last known devices on screen.
fn merge_paired(items: &mut Devices, fresh: Option<Devices>) {
    let Some(mut fresh) = fresh else { return };
    for (id, new) in &mut fresh {
        if let Some(old) = items.get(id) {
            new.connected = old.connected;
        }
    }
    items.retain(|_, e| !e.paired);
    items.extend(fresh);
}

fn apply_connected(items: &mut Devices, connected: Option<&HashSet<String>>) {
    if let Some(ids) = connected {
        for e in items.values_mut() {
            e.connected = ids.contains(&e.id);
        }
    }
}

fn sorted(items: &Devices) -> Vec<BluetoothEntry> {
    let mut result: Vec<_> = items.values().cloned().collect();
    // Connected, then paired, then by name; the ID keeps equal names stable.
    result.sort_by_cached_key(|e| (!e.connected, !e.paired, e.name.to_lowercase(), e.id.clone()));
    result
}

fn publish(bus: &Sender<Event>, items: &Devices, busy: bool, message: Option<String>) {
    let _ = bus.send(Event::BluetoothList(BluetoothList {
        devices: sorted(items),
        busy,
        message,
    }));
}

fn open(id: &str) -> windows::core::Result<DeviceInformation> {
    DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.get()
}

fn pairing_failure(status: DevicePairingResultStatus) -> &'static str {
    use DevicePairingResultStatus as S;
    match status {
        S::NotReadyToPair => "The device is not in pairing mode.",
        S::ConnectionRejected | S::RejectedByHandler => "The device rejected the connection.",
        S::AuthenticationTimeout => "The device took too long to respond.",
        S::OperationAlreadyInProgress => "Pairing is already in progress.",
        S::AccessDenied => "Windows denied access to the device.",
        S::RequiredHandlerNotRegistered => "This device needs a PIN.",
        _ => "Windows could not pair this device.",
    }
}

fn pair(id: &str) -> anyhow::Result<()> {
    // Desktop apps have no system pairing prompt, so answer the request here.
    // Only confirm-only is accepted: the user already chose this device, and
    // PIN ceremonies must not be approved without showing the PIN.
    let custom = open(id)?.Pairing()?.Custom()?;
    let token = custom.PairingRequested(&TypedEventHandler::new(|_, args| {
        // `&args` should also coerce on newer crates that pass `Ref<T>`.
        #[allow(clippy::needless_borrow)]
        let args: &Option<DevicePairingRequestedEventArgs> = &args;
        if let Some(args) = args {
            if args.PairingKind()? == DevicePairingKinds::ConfirmOnly {
                args.Accept()?;
            }
        }
        Ok(())
    }))?;
    let result = custom
        .PairAsync(DevicePairingKinds::ConfirmOnly)
        .and_then(|op| op.get());
    let _ = custom.RemovePairingRequested(token);
    let status = result?.Status()?;
    anyhow::ensure!(
        status == DevicePairingResultStatus::Paired
            || status == DevicePairingResultStatus::AlreadyPaired,
        "{} Try pairing it in Windows Bluetooth settings.",
        pairing_failure(status)
    );
    Ok(())
}

fn unpair(id: &str) -> anyhow::Result<()> {
    let status = open(id)?.Pairing()?.UnpairAsync()?.get()?.Status()?;
    anyhow::ensure!(
        status == DeviceUnpairingResultStatus::Unpaired
            || status == DeviceUnpairingResultStatus::AlreadyUnpaired,
        "Windows could not remove this device. Try Windows Bluetooth settings."
    );
    Ok(())
}

/// Every command ends by refreshing, so queued refreshes are redundant, as is
/// a second scan. Pair and unpair requests are always kept, in order.
fn enqueue(queue: &mut VecDeque<Cmd>, cmd: Cmd) {
    match cmd {
        Cmd::Refresh if !queue.is_empty() => {}
        Cmd::Scan if queue.contains(&Cmd::Scan) => {}
        cmd => {
            queue.retain(|queued| *queued != Cmd::Refresh);
            queue.push_back(cmd);
        }
    }
}

fn handle(bus: &Sender<Event>, items: &mut Devices, cmd: Cmd) {
    publish(bus, items, true, None);
    let scan = cmd == Cmd::Scan;
    let mut message = match &cmd {
        Cmd::Pair(id) => pair(id).err(),
        Cmd::Unpair(id) => unpair(id).err(),
        Cmd::Scan | Cmd::Refresh => None,
    }
    .map(|e| e.to_string());

    if scan {
        items.retain(|_, e| e.paired);
    }
    let connected = connected_ids();
    let paired = enumerate(true)
        .map_err(|e| {
            message.get_or_insert_with(|| format!("Bluetooth devices unavailable: {e}"));
        })
        .ok();
    merge_paired(items, paired);
    apply_connected(items, connected.as_ref());

    if scan {
        publish(
            bus,
            items,
            true,
            Some("Looking for nearby Bluetooth devices…".into()),
        );
        match enumerate(false) {
            Ok(nearby) => {
                items.extend(nearby);
                apply_connected(items, connected.as_ref());
            }
            Err(e) => {
                message.get_or_insert_with(|| format!("Discovery unavailable: {e}"));
            }
        }
    }
    publish(bus, items, false, message);
}

pub fn spawn(bus: Sender<Event>) -> mpsc::SyncSender<Cmd> {
    let (tx, rx) = mpsc::sync_channel(16);
    std::thread::spawn(move || {
        let Ok(first) = rx.recv() else { return };
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            publish(
                &bus,
                &Devices::new(),
                false,
                Some("Windows Bluetooth initialization failed.".into()),
            );
            return;
        }
        let mut items = Devices::new();
        let mut queue = VecDeque::new();
        enqueue(&mut queue, first);
        loop {
            if queue.is_empty() {
                let Ok(cmd) = rx.recv() else { break };
                enqueue(&mut queue, cmd);
            }
            while queue.len() < 16 {
                let Ok(cmd) = rx.try_recv() else { break };
                enqueue(&mut queue, cmd);
            }
            if let Some(cmd) = queue.pop_front() {
                handle(&bus, &mut items, cmd);
            }
        }
        unsafe {
            CoUninitialize();
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, paired: bool, connected: bool) -> (String, BluetoothEntry) {
        let entry = BluetoothEntry {
            id: id.into(),
            name: id.into(),
            paired,
            connected,
            can_pair: !paired,
        };
        (id.into(), entry)
    }

    #[test]
    fn redundant_commands_are_merged() {
        let mut queue = VecDeque::new();
        let pair = Cmd::Pair("a".into());
        for cmd in [
            Cmd::Refresh,
            Cmd::Scan,
            Cmd::Refresh,
            pair.clone(),
            Cmd::Scan,
        ] {
            enqueue(&mut queue, cmd);
        }
        assert_eq!(queue, [Cmd::Scan, pair]);
    }

    #[test]
    fn failed_query_keeps_known_devices() {
        let mut items = Devices::from([device("a", true, true)]);
        merge_paired(&mut items, None);
        apply_connected(&mut items, None);
        assert!(items["a"].paired && items["a"].connected);
    }

    #[test]
    fn refresh_drops_removed_devices_and_keeps_nearby_ones() {
        let mut items = Devices::from([device("gone", true, false), device("near", false, false)]);
        merge_paired(
            &mut items,
            Some(Devices::from([device("new", true, false)])),
        );
        let ids: Vec<_> = sorted(&items).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["new", "near"]);
    }
}
