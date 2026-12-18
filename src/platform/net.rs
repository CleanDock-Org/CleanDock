//! Wi-Fi SSID/signal via WLAN API notifications; internet reachability via Network List Manager.
use crate::{bus::Event, types::NetState};
use std::{ffi::c_void, sync::{atomic::{AtomicIsize, Ordering}, mpsc, OnceLock}, time::Duration};
use tokio::sync::broadcast::Sender;
use windows::Win32::{
    Foundation::{BOOL, HANDLE},
    NetworkManagement::WiFi::*,
    Networking::NetworkListManager::*,
    System::Com::*,
};

static WAKE: OnceLock<mpsc::Sender<()>> = OnceLock::new();
static WLAN: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn on_wlan(_d: *mut L2_NOTIFICATION_DATA, _c: *mut c_void) {
    if let Some(w) = WAKE.get() { let _ = w.send(()); }
}

pub fn spawn(bus: Sender<Event>) {
    let (tx, rx) = mpsc::channel::<()>();
    let _ = WAKE.set(tx.clone());
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut ver = 0u32;
        let mut h = HANDLE::default();
        if WlanOpenHandle(2, None, &mut ver, &mut h) == 0 {
            WLAN.store(h.0 as isize, Ordering::SeqCst);
            WlanRegisterNotification(h, WLAN_NOTIFICATION_SOURCE_ACM, BOOL(1), Some(on_wlan), None, None, None);
        }
        loop {
            let _ = bus.send(Event::Net(query()));
            // Woken by WLAN notifications; the 60s timeout only catches wired/VPN changes WLAN can't see.
            match rx.recv_timeout(Duration::from_secs(60)) { Ok(_) => { while rx.recv_timeout(Duration::from_millis(150)).is_ok() {} } Err(mpsc::RecvTimeoutError::Timeout) => {} Err(_) => break }
        }
    });
    let _ = tx.send(());
}

unsafe fn query() -> NetState {
    let mut st = NetState::default();
    if let Ok(nlm) = CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) {
        if let Ok(c) = nlm.GetConnectivity() {
            st.internet = c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0;
        }
    }
    let h = HANDLE(WLAN.load(Ordering::SeqCst) as *mut c_void);
    if h.0.is_null() { return st; }
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    if WlanEnumInterfaces(h, None, &mut list) != 0 || list.is_null() { return st; }
    let ifs = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
    for i in ifs {
        let mut size = 0u32;
        let mut data: *mut c_void = std::ptr::null_mut();
        if WlanQueryInterface(h, &i.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) == 0 && !data.is_null() {
            let a = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            if a.isState == wlan_interface_state_connected {
                let ssid = &a.wlanAssociationAttributes.dot11Ssid;
                st.ssid = Some(String::from_utf8_lossy(&ssid.ucSSID[..ssid.uSSIDLength as usize]).into_owned());
                st.signal = a.wlanAssociationAttributes.wlanSignalQuality;
            }
            WlanFreeMemory(data);
        }
        if st.ssid.is_some() { break; }
    }
    WlanFreeMemory(list as *const c_void);
    st
}
