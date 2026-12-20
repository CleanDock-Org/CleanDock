//! On-demand native WLAN scan and connection management.
//!
//! Passwords are never logged or written to CleanDock settings; Windows owns
//! the saved profile. Secrets are held in `Zeroizing` buffers for as short a
//! time as possible and the profile XML is built in a single pre-sized buffer so
//! no un-zeroized intermediate copies of the key are left on the heap.
use crate::{
    bus::Event,
    platform::wide,
    types::{WifiList, WifiNetwork, WifiPassword, WifiSecurity},
};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::mpsc,
    time::Duration,
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{GUID, PCWSTR},
    Win32::{Foundation::HANDLE, NetworkManagement::WiFi::*},
};
use zeroize::Zeroizing;

/// How long a scan keeps the list "busy" while results trickle in.
const SCAN_POLLS: u32 = 3;
/// How many one-second polls to wait for a connection to be confirmed.
const CONNECT_POLLS: u32 = 15;
/// WLAN profile names are limited to 255 characters.
const MAX_PROFILE_NAME: usize = 255;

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

// ---------------------------------------------------------------------------
// Memory + error helpers
// ---------------------------------------------------------------------------

/// Owns a block allocated by the WLAN API and frees it on drop, so early
/// returns and `?` can never leak.
struct WlanMem<T>(*mut T);
impl<T> WlanMem<T> {
    fn null() -> Self {
        Self(std::ptr::null_mut())
    }
    fn out(&mut self) -> *mut *mut T {
        &mut self.0
    }
    fn get(&self) -> Option<&T> {
        // SAFETY: pointer is either null or a live block owned by `self`.
        unsafe { self.0.as_ref() }
    }
}
impl<T> Drop for WlanMem<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WlanFreeMemory(self.0 as *const c_void) };
        }
    }
}

fn describe(code: u32) -> Option<&'static str> {
    Some(match code {
        5 => "Windows denied access. Wi-Fi details may require Location access in Windows privacy settings.",
        50 => "This action is not supported by the Wi-Fi adapter.",
        87 => "Windows rejected the request as invalid.",
        170 => "The Wi-Fi adapter is busy. Try again in a moment.",
        183 => "A saved network with this name already exists.",
        1062 => "The Windows WLAN AutoConfig service is not running.",
        1168 => "Windows could not find that network or adapter.",
        1206 => "The saved network profile is invalid.",
        _ => return None,
    })
}

fn check(code: u32, operation: &str) -> anyhow::Result<()> {
    if code == 0 {
        return Ok(());
    }
    match describe(code) {
        Some(text) => anyhow::bail!("{operation}: {text}"),
        None => anyhow::bail!("{operation} failed (Windows error {code})."),
    }
}

/// Human readable text for a WLAN reason code (e.g. why a profile was rejected).
fn reason_text(reason: u32) -> Option<String> {
    if reason == 0 {
        return None;
    }
    let mut buf = [0u16; 256];
    let r = unsafe { WlanReasonCodeToString(reason, &mut buf, None) };
    if r != 0 {
        return None;
    }
    let end = buf.iter().position(|u| *u == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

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
        let mut mem = WlanMem::<WLAN_INTERFACE_INFO_LIST>::null();
        check(
            unsafe { WlanEnumInterfaces(self.0, None, mem.out()) },
            "Wi-Fi adapters",
        )?;
        let list = mem
            .get()
            .ok_or_else(|| anyhow::anyhow!("No Wi-Fi adapter information."))?;
        let items = unsafe {
            std::slice::from_raw_parts(list.InterfaceInfo.as_ptr(), list.dwNumberOfItems as usize)
        }
        .to_vec();
        anyhow::ensure!(!items.is_empty(), "No Wi-Fi adapter detected.");
        Ok(items)
    }

    fn networks(&self) -> anyhow::Result<Vec<WifiNetwork>> {
        let mut all = Vec::new();
        let mut failure = None;
        let mut success = false;
        for iface in self.interfaces()? {
            let mut mem = WlanMem::<WLAN_AVAILABLE_NETWORK_LIST>::null();
            let result = unsafe {
                WlanGetAvailableNetworkList(self.0, &iface.InterfaceGuid, 0, None, mem.out())
            };
            if let Err(e) = check(result, "Available Wi-Fi networks") {
                failure = Some(e);
                continue;
            }
            let Some(list) = mem.get() else { continue };
            success = true;
            let nets = unsafe {
                std::slice::from_raw_parts(list.Network.as_ptr(), list.dwNumberOfItems as usize)
            };
            all.extend(
                nets.iter()
                    .filter_map(|n| to_network(iface.InterfaceGuid.to_u128(), n)),
            );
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
        Ok(dedup_networks(all))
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

    /// Saves (or overwrites) a profile and returns its name.
    fn save_profile(
        &self,
        guid: &GUID,
        n: &WifiNetwork,
        name: &str,
        password: Option<&WifiPassword>,
        auto: bool,
    ) -> anyhow::Result<()> {
        let xml = profile_xml(n, name, password, auto)?;
        let encoded = Zeroizing::new(wide(xml.as_str()));
        let mut reason = 0;
        let code = unsafe {
            WlanSetProfile(
                self.0,
                guid,
                WLAN_PROFILE_USER,
                PCWSTR(encoded.as_ptr()),
                PCWSTR::null(),
                true,
                None,
                &mut reason,
            )
        };
        if code != 0 {
            if let Some(text) = reason_text(reason) {
                anyhow::bail!("Saving the Wi-Fi profile: {text}");
            }
        }
        check(code, "Saving the Wi-Fi profile")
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
        let profile = match (&n.profile, password) {
            // Saved network, nothing new supplied: reuse Windows' profile as-is.
            (Some(p), None) => p.clone(),
            // New network, or a saved one whose password the user just re-entered
            // (e.g. the old one was wrong): write the profile, overwriting any
            // stale copy.
            (existing, _) => {
                let name = existing.clone().unwrap_or_else(|| profile_name(n));
                self.save_profile(&guid, n, &name, password, auto)?;
                name
            }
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

// ---------------------------------------------------------------------------
// Network list conversion
// ---------------------------------------------------------------------------

fn classify(n: &WLAN_AVAILABLE_NETWORK) -> WifiSecurity {
    let auth = n.dot11DefaultAuthAlgorithm;
    let cipher = n.dot11DefaultCipherAlgorithm;
    if !n.bSecurityEnabled.as_bool()
        && auth == DOT11_AUTH_ALGO_80211_OPEN
        && cipher == DOT11_CIPHER_ALGO_NONE
    {
        WifiSecurity::Open
    } else if auth == DOT11_AUTH_ALGO_RSNA_PSK && cipher == DOT11_CIPHER_ALGO_CCMP {
        WifiSecurity::Wpa2Personal
    } else if auth == DOT11_AUTH_ALGO_WPA3_SAE && cipher == DOT11_CIPHER_ALGO_CCMP {
        WifiSecurity::Wpa3Personal
    } else {
        WifiSecurity::Other
    }
}

fn to_network(interface: u128, n: &WLAN_AVAILABLE_NETWORK) -> Option<WifiNetwork> {
    let len = (n.dot11Ssid.uSSIDLength as usize).min(32);
    let ssid = n.dot11Ssid.ucSSID[..len].to_vec();
    if ssid.is_empty() {
        return None; // hidden network
    }
    let name = String::from_utf8_lossy(&ssid).into_owned();
    let end = n
        .strProfileName
        .iter()
        .position(|u| *u == 0)
        .unwrap_or(n.strProfileName.len());
    let profile = (n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && end > 0)
        .then(|| String::from_utf16_lossy(&n.strProfileName[..end]));
    Some(WifiNetwork {
        interface,
        ssid,
        name,
        profile,
        security: classify(n),
        signal: n.wlanSignalQuality.min(100),
        connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        connectable: n.bNetworkConnectable.as_bool()
            && n.dot11BssType == dot11_BSS_type_infrastructure,
    })
}

/// Keeps the first (best, because the input is pre-sorted) entry of each
/// network. `Vec::dedup_by` only removes *adjacent* duplicates, which misses
/// the same network reported with different signal strengths by two adapters.
fn dedup_networks(all: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::with_capacity(all.len());
    for n in all {
        if !out.iter().any(|kept| kept.same_network(&n)) {
            out.push(n);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Profile XML
// ---------------------------------------------------------------------------

fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

fn hex_ssid(n: &WifiNetwork) -> String {
    n.ssid.iter().map(|b| format!("{b:02X}")).collect()
}

/// A printable profile name for the network, falling back to the hex SSID.
fn profile_name(n: &WifiNetwork) -> String {
    let printable = !n.name.is_empty()
        && !n.name.contains('\u{fffd}')
        && n.name.chars().all(|c| !c.is_control());
    let name = if printable {
        n.name.clone()
    } else {
        format!("WiFi-{}", hex_ssid(n))
    };
    name.chars().take(MAX_PROFILE_NAME).collect()
}

/// Validates a password for the given security type. Returns `(key, is_hex_key)`.
fn validate_key<'a>(security: &WifiSecurity, key: &'a str) -> anyhow::Result<(&'a str, bool)> {
    let hex = *security == WifiSecurity::Wpa2Personal
        && key.len() == 64
        && key.bytes().all(|b| b.is_ascii_hexdigit());
    let passphrase = (8..=63).contains(&key.len()) && key.bytes().all(|b| (32..=126).contains(&b));
    anyhow::ensure!(
        hex || passphrase,
        "Enter a valid 8–63 character Wi-Fi password."
    );
    Ok((key, hex))
}

fn profile_xml(
    n: &WifiNetwork,
    name: &str,
    password: Option<&WifiPassword>,
    auto: bool,
) -> anyhow::Result<Zeroizing<String>> {
    anyhow::ensure!(
        n.security.can_create_profile(),
        "This security type requires Windows network setup."
    );
    let (auth, encryption) = match n.security {
        WifiSecurity::Open => ("open", "none"),
        WifiSecurity::Wpa2Personal => ("WPA2PSK", "AES"),
        WifiSecurity::Wpa3Personal => ("WPA3SAE", "AES"),
        _ => anyhow::bail!("This security type requires Windows network setup."),
    };
    let key = if n.security == WifiSecurity::Open {
        None
    } else {
        let raw = password.map(|p| p.0.as_str()).unwrap_or_default();
        Some(validate_key(&n.security, raw)?)
    };
    let mode = if auto { "auto" } else { "manual" };

    // One pre-sized buffer: escaping can grow text up to 6x, so reserve for
    // that up front and the key is never copied by a reallocation.
    let cap = 1024 + name.len() * 6 + key.map_or(0, |(k, _)| k.len() * 6);
    let mut xml = Zeroizing::new(String::with_capacity(cap));
    xml.push_str(
        r#"<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>"#,
    );
    escape_into(&mut xml, name);
    xml.push_str("</name><SSIDConfig><SSID><hex>");
    xml.push_str(&hex_ssid(n));
    xml.push_str("</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>");
    xml.push_str(mode);
    xml.push_str("</connectionMode><MSM><security><authEncryption><authentication>");
    xml.push_str(auth);
    xml.push_str("</authentication><encryption>");
    xml.push_str(encryption);
    xml.push_str("</encryption><useOneX>false</useOneX></authEncryption>");
    if let Some((k, hex)) = key {
        xml.push_str("<sharedKey><keyType>");
        xml.push_str(if hex { "networkKey" } else { "passPhrase" });
        xml.push_str("</keyType><protected>false</protected><keyMaterial>");
        escape_into(&mut xml, k);
        xml.push_str("</keyMaterial></sharedKey>");
    }
    xml.push_str("</security></MSM></WLANProfile>");
    Ok(xml)
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

fn publish(bus: &Sender<Event>, networks: Vec<WifiNetwork>, busy: bool, message: Option<String>) {
    let _ = bus.send(Event::WifiList(WifiList {
        networks,
        busy,
        message,
    }));
}

/// Polls until `network` reports as connected (or the wait runs out),
/// publishing progress so the UI stays live.
fn wait_connected(
    client: &Client,
    bus: &Sender<Event>,
    networks: &mut Vec<WifiNetwork>,
    network: &WifiNetwork,
) -> bool {
    for _ in 0..CONNECT_POLLS {
        std::thread::sleep(Duration::from_secs(1));
        let Ok(list) = client.networks() else {
            continue;
        };
        let connected = list
            .iter()
            .any(|item| item.same_network(network) && item.connected);
        *networks = list;
        publish(
            bus,
            networks.clone(),
            !connected,
            (!connected).then(|| format!("Connecting to {}…", network.name)),
        );
        if connected {
            return true;
        }
    }
    false
}

fn handle(bus: &Sender<Event>, networks: &mut Vec<WifiNetwork>, cmd: Cmd) {
    publish(bus, networks.clone(), true, None);
    let client = match Client::open() {
        Ok(c) => c,
        Err(e) => {
            publish(bus, vec![], false, Some(e.to_string()));
            return;
        }
    };
    let mut message: Option<String> = None;
    match cmd {
        Cmd::Scan => {
            if let Ok(n) = client.networks() {
                *networks = n;
                publish(bus, networks.clone(), true, None);
            }
            match client.scan() {
                Ok(()) => {
                    for _ in 0..SCAN_POLLS {
                        std::thread::sleep(Duration::from_secs(1));
                        if let Ok(n) = client.networks() {
                            *networks = n;
                            publish(bus, networks.clone(), true, None);
                        }
                    }
                }
                Err(e) => message = Some(e.to_string()),
            }
        }
        Cmd::Refresh => {}
        Cmd::Disconnect(id) => {
            let r = unsafe { WlanDisconnect(client.0, &GUID::from_u128(id), None) };
            match check(r, "Disconnecting") {
                Ok(()) => std::thread::sleep(Duration::from_millis(750)),
                Err(e) => message = Some(e.to_string()),
            }
        }
        Cmd::Forget { interface, profile } => {
            let name = wide(&profile);
            let r = unsafe {
                WlanDeleteProfile(
                    client.0,
                    &GUID::from_u128(interface),
                    PCWSTR(name.as_ptr()),
                    None,
                )
            };
            if let Err(e) = check(r, "Forgetting the saved network") {
                message = Some(e.to_string());
            }
        }
        Cmd::Connect {
            network,
            password,
            auto,
        } => {
            let result = client.connect(&network, password.as_ref(), auto);
            drop(password); // wipe the secret as soon as Windows has it
            match result {
                Err(e) => message = Some(e.to_string()),
                Ok(()) => {
                    if !wait_connected(&client, bus, networks, &network) {
                        message = Some(
                            "Connection was not confirmed. Check the password or network and refresh."
                                .into(),
                        );
                    }
                }
            }
        }
    }
    match client.networks() {
        Ok(n) => *networks = n,
        Err(e) => {
            networks.clear();
            message.get_or_insert_with(|| e.to_string());
        }
    }
    publish(bus, networks.clone(), false, message);
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut networks = vec![];
        while let Ok(cmd) = rx.recv() {
            // A panic inside one command must not kill the worker, otherwise
            // every later request would be silently dropped.
            let outcome = catch_unwind(AssertUnwindSafe(|| handle(&bus, &mut networks, cmd)));
            if outcome.is_err() {
                publish(
                    &bus,
                    networks.clone(),
                    false,
                    Some("Wi-Fi hit an unexpected error. Try again.".into()),
                );
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(name: &str, security: WifiSecurity) -> WifiNetwork {
        WifiNetwork {
            interface: 0,
            ssid: name.as_bytes().to_vec(),
            name: name.into(),
            profile: None,
            security,
            signal: 85,
            connected: false,
            connectable: true,
        }
    }
    fn pw(s: &str) -> WifiPassword {
        WifiPassword(Zeroizing::new(s.into()))
    }

    #[test]
    fn profile_has_escaped_name_and_password() {
        let n = net("A&B", WifiSecurity::Wpa2Personal);
        let p = pw("abc<&>123");
        let xml = profile_xml(&n, &profile_name(&n), Some(&p), true).unwrap();
        assert!(xml.contains("A&amp;B"));
        assert!(xml.contains("abc&lt;&amp;&gt;123"));
        assert!(xml.contains("<connectionMode>auto</connectionMode>"));
        assert!(!format!("{p:?}").contains("abc"));
    }

    #[test]
    fn open_network_has_no_shared_key() {
        let n = net("Cafe", WifiSecurity::Open);
        let xml = profile_xml(&n, "Cafe", None, false).unwrap();
        assert!(!xml.contains("sharedKey"));
        assert!(xml.contains("<authentication>open</authentication>"));
        assert!(xml.contains("<connectionMode>manual</connectionMode>"));
    }

    #[test]
    fn wpa3_uses_sae() {
        let n = net("Home", WifiSecurity::Wpa3Personal);
        let xml = profile_xml(&n, "Home", Some(&pw("correct horse")), true).unwrap();
        assert!(xml.contains("<authentication>WPA3SAE</authentication>"));
        assert!(xml.contains("passPhrase"));
    }

    #[test]
    fn rejects_bad_passwords() {
        let n = net("Home", WifiSecurity::Wpa2Personal);
        for bad in ["", "short", &"x".repeat(64), "pässword123"] {
            assert!(
                profile_xml(&n, "Home", Some(&pw(bad)), true).is_err(),
                "{bad}"
            );
        }
        assert!(profile_xml(&n, "Home", None, true).is_err());
    }

    #[test]
    fn wpa2_accepts_raw_hex_key_but_wpa3_does_not() {
        let hex = "ab".repeat(32);
        let n2 = net("Home", WifiSecurity::Wpa2Personal);
        let xml = profile_xml(&n2, "Home", Some(&pw(&hex)), true).unwrap();
        assert!(xml.contains("networkKey"));
        let n3 = net("Home", WifiSecurity::Wpa3Personal);
        assert!(profile_xml(&n3, "Home", Some(&pw(&hex)), true).is_err());
    }

    #[test]
    fn unsupported_security_is_refused() {
        let n = net("Corp", WifiSecurity::Other);
        assert!(profile_xml(&n, "Corp", None, true).is_err());
    }

    #[test]
    fn unprintable_names_fall_back_to_hex_and_are_capped() {
        let mut n = net("x", WifiSecurity::Open);
        n.name = "bad\nname".into();
        n.ssid = vec![0xAB, 0x01];
        assert_eq!(profile_name(&n), "WiFi-AB01");
        n.name = "n".repeat(400);
        assert_eq!(profile_name(&n).chars().count(), MAX_PROFILE_NAME);
    }

    #[test]
    fn escape_covers_all_xml_specials() {
        let mut s = String::new();
        escape_into(&mut s, r#"<a href="x">&'</a>"#);
        assert_eq!(s, "&lt;a href=&quot;x&quot;&gt;&amp;&apos;&lt;/a&gt;");
    }

    #[test]
    fn dedup_removes_non_adjacent_duplicates() {
        let mut strong = net("Home", WifiSecurity::Wpa2Personal);
        strong.signal = 90;
        let mut other = net("Other", WifiSecurity::Open);
        other.signal = 60;
        let mut weak = net("Home", WifiSecurity::Wpa2Personal);
        weak.signal = 30;
        let out = dedup_networks(vec![strong, other, weak]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].signal, 90);
    }
}
