//! Current connection via WLAN and Network List Manager. No Wi-Fi scans or
//! location permission requests. If Windows blocks SSID access, show connectivity only.
use crate::{bus::Event, types::NetState};
use std::{ffi::c_void, time::Duration};
use tokio::sync::broadcast::Sender;
use windows::Win32::{
    Foundation::HANDLE, NetworkManagement::WiFi::*, Networking::NetworkListManager::*,
    System::Com::*,
};

pub fn spawn(bus: Sender<Event>) {
    std::thread::spawn(move || unsafe {
        let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut previous = None;
        loop {
            let st = query();
            if previous.as_ref() != Some(&st) {
                if bus.send(Event::Net(st.clone())).is_err() {
                    break;
                }
                previous = Some(st);
            }
            std::thread::sleep(Duration::from_secs(4));
        }
        if initialized {
            CoUninitialize();
        }
    });
}

unsafe fn query() -> NetState {
    let mut st = NetState::default();
    if let Ok(nlm) =
        CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
    {
        if let Ok(c) = nlm.GetConnectivity() {
            st.internet =
                c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0;
        }
    }
    let mut ver = 0u32;
    let mut h = HANDLE::default();
    if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
        return st;
    }
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
        let ifs = std::slice::from_raw_parts(
            (*list).InterfaceInfo.as_ptr(),
            (*list).dwNumberOfItems as usize,
        );
        for i in ifs {
            if i.isState != wlan_interface_state_connected {
                continue;
            }
            let mut size = 0u32;
            let mut data: *mut c_void = std::ptr::null_mut();
            if WlanQueryInterface(
                h,
                &i.InterfaceGuid,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            ) == 0
                && !data.is_null()
            {
                if size as usize >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
                    let a = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                    let ssid = &a.wlanAssociationAttributes.dot11Ssid;
                    st.ssid = Some(
                        String::from_utf8_lossy(
                            &ssid.ucSSID[..(ssid.uSSIDLength as usize).min(ssid.ucSSID.len())],
                        )
                        .into_owned(),
                    );
                    st.signal = a.wlanAssociationAttributes.wlanSignalQuality.min(100);
                }
                WlanFreeMemory(data);
            }
            if st.ssid.is_some() {
                break;
            }
        }
        WlanFreeMemory(list as *const c_void);
    }
    let _ = WlanCloseHandle(h, None);
    st
}
