//! On-demand native WLAN scan and connection management. Passwords are never
//! logged or written to CleanDock settings; Windows owns the saved profile.
use crate::{
    bus::Event,
    platform::wide,
    types::{WifiList, WifiNetwork, WifiPassword, WifiSecurity},
};
use std::{ffi::c_void, sync::mpsc, time::Duration};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{GUID, PCWSTR},
    Win32::{Foundation::HANDLE, NetworkManagement::WiFi::*},
};
use zeroize::Zeroizing;

pub enum Cmd {
    Scan,
    Refresh,
    Connect {
        network: WifiNetwork,
        password: Option<WifiPassword>,
        auto: bool,
    },
    Disconnect(u128),
    Forget {
        interface: u128,
        profile: String,
    },
}

struct Client(HANDLE);
impl Client {
    fn open() -> anyhow::Result<Self> {
        let mut ver = 0;
        let mut h = HANDLE::default();
        let code = unsafe { WlanOpenHandle(2, None, &mut ver, &mut h) };
        check(code, "Wi-Fi service")?;
        Ok(Self(h))
    }
    fn interfaces(&self) -> anyhow::Result<Vec<WLAN_INTERFACE_INFO>> {
        unsafe {
            let mut ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            check(WlanEnumInterfaces(self.0, None, &mut ptr), "Wi-Fi adapters")?;
            anyhow::ensure!(!ptr.is_null(), "No Wi-Fi adapter information.");
            let list = std::slice::from_raw_parts(
                (*ptr).InterfaceInfo.as_ptr(),
                (*ptr).dwNumberOfItems as usize,
            )
            .to_vec();
            WlanFreeMemory(ptr as *const c_void);
            anyhow::ensure!(!list.is_empty(), "No Wi-Fi adapter detected.");
            Ok(list)
        }
    }
    fn networks(&self) -> anyhow::Result<Vec<WifiNetwork>> {
        let mut all = Vec::new();
        let mut failure = None;
        let mut success = false;
        for iface in self.interfaces()? {
            unsafe {
                let mut ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
                let result =
                    WlanGetAvailableNetworkList(self.0, &iface.InterfaceGuid, 0, None, &mut ptr);
                if let Err(e) = check(result, "Available Wi-Fi networks") {
                    failure = Some(e);
                    continue;
                }
                if ptr.is_null() {
                    continue;
                }
                success = true;
                let nets = std::slice::from_raw_parts(
                    (*ptr).Network.as_ptr(),
                    (*ptr).dwNumberOfItems as usize,
                );
                for n in nets {
                    let ssid =
                        n.dot11Ssid.ucSSID[..(n.dot11Ssid.uSSIDLength as usize).min(32)].to_vec();
                    if ssid.is_empty() {
                        continue;
                    }
                    let name = String::from_utf8_lossy(&ssid).into_owned();
                    let end = n
                        .strProfileName
                        .iter()
                        .position(|u| *u == 0)
                        .unwrap_or(n.strProfileName.len());
                    let profile = (n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && end > 0)
                        .then(|| String::from_utf16_lossy(&n.strProfileName[..end]));
                    let security = if !n.bSecurityEnabled.as_bool()
                        && n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_80211_OPEN
                        && n.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_NONE
                    {
                        WifiSecurity::Open
                    } else if n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_RSNA_PSK
                        && n.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_CCMP
                    {
                        WifiSecurity::Wpa2Personal
                    } else if n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_WPA3_SAE
                        && n.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_CCMP
                    {
                        WifiSecurity::Wpa3Personal
                    } else {
                        WifiSecurity::Other
                    };
                    all.push(WifiNetwork {
                        interface: iface.InterfaceGuid.to_u128(),
                        ssid,
                        name,
                        profile,
                        security,
                        signal: n.wlanSignalQuality.min(100),
                        connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                        connectable: n.bNetworkConnectable.as_bool()
                            && n.dot11BssType == dot11_BSS_type_infrastructure,
                    });
                }
                WlanFreeMemory(ptr as *const c_void);
            }
        }
        if !success {
            if let Some(e) = failure {
                return Err(e);
            }
        }
        all.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then(b.signal.cmp(&a.signal))
                .then(a.name.cmp(&b.name))
        });
        all.dedup_by(|a, b| a.same_network(b));
        Ok(all)
    }
    fn scan(&self) -> anyhow::Result<()> {
        let mut ok = false;
        let mut code = 0;
        for i in self.interfaces()? {
            let r = unsafe { WlanScan(self.0, &i.InterfaceGuid, None, None, None) };
            if r == 0 {
                ok = true;
            } else {
                code = r;
            }
        }
        if ok {
            Ok(())
        } else {
            check(code, "Wi-Fi scan")
        }
    }
    fn connect(
        &self,
        n: &WifiNetwork,
        password: Option<&WifiPassword>,
        auto: bool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            n.connectable,
            "Windows says this network cannot be connected."
        );
        let guid = GUID::from_u128(n.interface);
        let profile = if let Some(p) = &n.profile {
            p.clone()
        } else {
            let (profile, xml) = profile_xml(n, password, auto)?;
            let encoded = Zeroizing::new(wide(xml.as_str()));
            let mut reason = 0;
            let code = unsafe {
                WlanSetProfile(
                    self.0,
                    &guid,
                    WLAN_PROFILE_USER,
                    PCWSTR(encoded.as_ptr()),
                    PCWSTR::null(),
                    false,
                    None,
                    &mut reason,
                )
            };
            check(code, "Saving the Wi-Fi profile")?;
            profile
        };
        let name = wide(&profile);
        let p = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        check(
            unsafe { WlanConnect(self.0, &guid, &p, None) },
            "Connecting",
        )
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        unsafe {
            let _ = WlanCloseHandle(self.0, None);
        }
    }
}
fn check(code: u32, operation: &str) -> anyhow::Result<()> {
    if code == 0 {
        return Ok(());
    }
    if code == 5 {
        anyhow::bail!("{operation}: Windows denied access. Wi-Fi details may require Location access in Windows privacy settings.");
    }
    anyhow::bail!("{operation} failed (Windows error {code}).")
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn profile_xml(
    n: &WifiNetwork,
    password: Option<&WifiPassword>,
    auto: bool,
) -> anyhow::Result<(String, Zeroizing<String>)> {
    anyhow::ensure!(
        n.security.can_create_profile(),
        "This security type requires Windows network setup."
    );
    let hex = n
        .ssid
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<String>();
    let name = if n.name.chars().all(|c| !c.is_control()) && !n.name.contains('\u{fffd}') {
        n.name.clone()
    } else {
        format!("WiFi-{hex}")
    };
    let (auth, encryption) = match n.security {
        WifiSecurity::Open => ("open", "none"),
        WifiSecurity::Wpa2Personal => ("WPA2PSK", "AES"),
        WifiSecurity::Wpa3Personal => ("WPA3SAE", "AES"),
        _ => unreachable!(),
    };
    let shared = if n.security == WifiSecurity::Open {
        Zeroizing::new(String::new())
    } else {
        let key = password.map(|p| p.0.as_str()).unwrap_or_default();
        let hexkey = n.security == WifiSecurity::Wpa2Personal
            && key.len() == 64
            && key.bytes().all(|b| b.is_ascii_hexdigit());
        anyhow::ensure!(
            hexkey || (8..=63).contains(&key.len()) && key.bytes().all(|b| (32..=126).contains(&b)),
            "Enter a valid 8–63 character Wi-Fi password."
        );
        let escaped = Zeroizing::new(escape(key));
        Zeroizing::new(format!("<sharedKey><keyType>{}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",if hexkey{"networkKey"}else{"passPhrase"},escaped.as_str()))
    };
    let mode = if auto { "auto" } else { "manual" };
    let xml = Zeroizing::new(format!(
        r#"<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>{}</name><SSIDConfig><SSID><hex>{hex}</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security><authEncryption><authentication>{auth}</authentication><encryption>{encryption}</encryption><useOneX>false</useOneX></authEncryption>{}</security></MSM></WLANProfile>"#,
        escape(&name),
        shared.as_str()
    ));
    Ok((name, xml))
}
fn publish(bus: &Sender<Event>, networks: Vec<WifiNetwork>, busy: bool, message: Option<String>) {
    let _ = bus.send(Event::WifiList(WifiList {
        networks,
        busy,
        message,
    }));
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut networks = vec![];
        while let Ok(cmd) = rx.recv() {
            publish(&bus, networks.clone(), true, None);
            let client = match Client::open() {
                Ok(c) => c,
                Err(e) => {
                    publish(&bus, vec![], false, Some(e.to_string()));
                    continue;
                }
            };
            let mut message = None;
            match cmd {
                Cmd::Scan => {
                    if let Ok(n) = client.networks() {
                        networks = n;
                        publish(&bus, networks.clone(), true, None);
                    }
                    match client.scan() {
                        Ok(()) => std::thread::sleep(Duration::from_secs(3)),
                        Err(e) => message = Some(e.to_string()),
                    }
                }
                Cmd::Refresh => {}
                Cmd::Disconnect(id) => {
                    if let Err(e) = check(
                        unsafe { WlanDisconnect(client.0, &GUID::from_u128(id), None) },
                        "Disconnecting",
                    ) {
                        message = Some(e.to_string());
                    } else {
                        std::thread::sleep(Duration::from_millis(750));
                    }
                }
                Cmd::Forget { interface, profile } => {
                    let name = wide(&profile);
                    if let Err(e) = check(
                        unsafe {
                            WlanDeleteProfile(
                                client.0,
                                &GUID::from_u128(interface),
                                PCWSTR(name.as_ptr()),
                                None,
                            )
                        },
                        "Forgetting the saved network",
                    ) {
                        message = Some(e.to_string());
                    }
                }
                Cmd::Connect {
                    network,
                    password,
                    auto,
                } => match client.connect(&network, password.as_ref(), auto) {
                    Err(e) => message = Some(e.to_string()),
                    Ok(()) => {
                        drop(password);
                        let mut connected = false;
                        for _ in 0..15 {
                            std::thread::sleep(Duration::from_secs(1));
                            if let Ok(n) = client.networks() {
                                connected = n
                                    .iter()
                                    .any(|item| item.same_network(&network) && item.connected);
                                networks = n;
                                publish(
                                    &bus,
                                    networks.clone(),
                                    !connected,
                                    if connected {
                                        None
                                    } else {
                                        Some(format!("Connecting to {}…", network.name))
                                    },
                                );
                                if connected {
                                    break;
                                }
                            }
                        }
                        if !connected {
                            message=Some("Connection was not confirmed. Check the password or network and refresh.".into());
                        }
                    }
                },
            }
            match client.networks() {
                Ok(n) => networks = n,
                Err(e) => {
                    networks.clear();
                    message = Some(e.to_string());
                }
            }
            publish(&bus, networks.clone(), false, message);
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_has_escaped_name_and_password() {
        let n = WifiNetwork {
            interface: 0,
            ssid: b"A&B".to_vec(),
            name: "A&B".into(),
            profile: None,
            security: WifiSecurity::Wpa2Personal,
            signal: 85,
            connected: false,
            connectable: true,
        };
        let p = WifiPassword(Zeroizing::new("abc<&>123".into()));
        let (_, xml) = profile_xml(&n, Some(&p), true).unwrap();
        assert!(xml.contains("A&amp;B"));
        assert!(xml.contains("abc&lt;&amp;&gt;123"));
        assert!(xml.contains("<connectionMode>auto</connectionMode>"));
        assert!(!format!("{p:?}").contains("abc"));
    }
}
