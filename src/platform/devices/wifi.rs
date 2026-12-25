//! On-demand native WLAN scan and connection management.
//!
//! Scan and connection results come from WLAN notifications. A failed attempt
//! never leaves a bad profile behind: a new one is deleted and an overwritten
//! one is restored.
//!
//! Passwords are never logged or written to DesktopUI settings; Windows owns
//! the saved profile. Secrets are held in `Zeroizing` buffers for as short a
//! time as possible, and the profile XML and its UTF-16 copy are each built in
//! a single pre-sized buffer so no reallocation leaves the key on the heap.
use crate::{
    bus::Event,
    platform::wide,
    types::{WifiList, WifiNetwork, WifiPassword, WifiSecurity},
};
use std::{
    cmp::Reverse,
    collections::{HashSet, VecDeque},
    ffi::c_void,
    mem::offset_of,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr::addr_of,
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{GUID, PCWSTR, PWSTR},
    Win32::{Foundation::HANDLE, NetworkManagement::WiFi::*},
};
use zeroize::Zeroizing;

/// Windows drivers are expected to finish a scan within four seconds.
const SCAN_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait for Windows to report how a connection attempt ended.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How often state is checked directly, in case a notification is missed.
const POLL: Duration = Duration::from_secs(1);
/// WLAN profile names are limited to 255 characters.
const MAX_PROFILE_NAME: usize = 255;
const ERROR_NOT_FOUND: u32 = 1168;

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
    // Windows writes into `buf`, although the binding takes a shared slice.
    #[allow(clippy::unnecessary_mut_passed)]
    let r = unsafe { WlanReasonCodeToString(reason, &mut buf, None) };
    if r != 0 {
        return None;
    }
    let end = buf.iter().position(|u| *u == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum Notice {
    /// A scan finished, successfully or not.
    ScanDone(u128),
    /// A connection attempt ended. `reason` is zero on success.
    Connection {
        interface: u128,
        profile: String,
        reason: u32,
    },
    Disconnected(u128),
}

fn from_wide(units: &[u16]) -> String {
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Runs on a WLAN service thread. It must not block or panic.
unsafe extern "system" fn on_notification(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    // SAFETY: Windows passes a valid block for the duration of the call, and
    // `context` is the sender that `Client` keeps alive until it unregisters.
    let (Some(data), Some(sender)) = (unsafe { data.as_ref() }, unsafe {
        context.cast::<mpsc::Sender<Notice>>().as_ref()
    }) else {
        return;
    };
    if data.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM {
        return;
    }
    let interface = data.InterfaceGuid.to_u128();
    let code = WLAN_NOTIFICATION_ACM(data.NotificationCode as i32);
    let notice =
        if code == wlan_notification_acm_scan_complete || code == wlan_notification_acm_scan_fail {
            Notice::ScanDone(interface)
        } else if code == wlan_notification_acm_disconnected {
            Notice::Disconnected(interface)
        } else if code == wlan_notification_acm_connection_complete
            && !data.pData.is_null()
            && data.dwDataSize as usize >= offset_of!(WLAN_CONNECTION_NOTIFICATION_DATA, dwFlags)
        {
            let info = data.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>();
            // SAFETY: the size check above covers both fields.
            let (name, reason) = unsafe {
                (
                    addr_of!((*info).strProfileName).read(),
                    addr_of!((*info).wlanReasonCode).read(),
                )
            };
            Notice::Connection {
                interface,
                profile: from_wide(&name),
                reason,
            }
        } else {
            return;
        };
    let _ = sender.send(notice);
}

/// Feeds notifications to `check` until it returns a value or time runs out.
/// `check(None)` is called about once a second when nothing arrives.
fn wait_for<T>(
    events: &mpsc::Receiver<Notice>,
    timeout: Duration,
    mut check: impl FnMut(Option<Notice>) -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let notice = match events.recv_timeout(left.min(POLL)) {
            Ok(notice) => Some(notice),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            // Registration failed, so only direct checks are available.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(left.min(POLL));
                None
            }
        };
        if let Some(value) = check(notice) {
            return Some(value);
        }
    }
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

struct Client {
    handle: HANDLE,
    events: mpsc::Receiver<Notice>,
    /// Callback context. `None` if registration failed.
    sender: Option<Box<mpsc::Sender<Notice>>>,
}

/// A saved profile as it was before we overwrote it.
enum Previous {
    Missing,
    Saved { xml: Vec<u16>, flags: u32 },
    Unknown,
}

enum Outcome {
    Connected,
    Failed(u32),
    Unconfirmed,
}

impl Client {
    fn open() -> anyhow::Result<Self> {
        let mut ver = 0;
        let mut handle = HANDLE::default();
        let code = unsafe { WlanOpenHandle(2, None, &mut ver, &mut handle) };
        check(code, "Wi-Fi service")?;
        let (tx, events) = mpsc::channel();
        let sender = Box::new(tx);
        let code = unsafe {
            WlanRegisterNotification(
                handle,
                WLAN_NOTIFICATION_SOURCE_ACM,
                false,
                Some(on_notification),
                Some((&*sender as *const mpsc::Sender<Notice>).cast()),
                None,
                None,
            )
        };
        Ok(Self {
            handle,
            events,
            sender: (code == 0).then_some(sender),
        })
    }

    fn interfaces(&self) -> anyhow::Result<Vec<WLAN_INTERFACE_INFO>> {
        let mut mem = WlanMem::<WLAN_INTERFACE_INFO_LIST>::null();
        check(
            unsafe { WlanEnumInterfaces(self.handle, None, mem.out()) },
            "Wi-Fi adapters",
        )?;
        anyhow::ensure!(!mem.0.is_null(), "No Wi-Fi adapter information.");
        // SAFETY: the block holds `dwNumberOfItems` entries. The pointer comes
        // from the allocation itself, not from a reference to the 1-item array.
        let items = unsafe {
            std::slice::from_raw_parts(
                addr_of!((*mem.0).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>(),
                (*mem.0).dwNumberOfItems as usize,
            )
        }
        .to_vec();
        anyhow::ensure!(!items.is_empty(), "No Wi-Fi adapter detected.");
        Ok(items)
    }

    /// Every network one adapter reports, before merging.
    fn networks_on(&self, guid: &GUID) -> anyhow::Result<Vec<WifiNetwork>> {
        let mut mem = WlanMem::<WLAN_AVAILABLE_NETWORK_LIST>::null();
        check(
            unsafe { WlanGetAvailableNetworkList(self.handle, guid, 0, None, mem.out()) },
            "Available Wi-Fi networks",
        )?;
        anyhow::ensure!(!mem.0.is_null(), "No Wi-Fi network information.");
        // SAFETY: as in `interfaces`.
        let nets = unsafe {
            std::slice::from_raw_parts(
                addr_of!((*mem.0).Network).cast::<WLAN_AVAILABLE_NETWORK>(),
                (*mem.0).dwNumberOfItems as usize,
            )
        };
        let interface = guid.to_u128();
        Ok(nets
            .iter()
            .filter_map(|n| to_network(interface, n))
            .collect())
    }

    fn networks(&self) -> anyhow::Result<Vec<WifiNetwork>> {
        let mut all = Vec::new();
        let mut failure = None;
        let mut success = false;
        for iface in self.interfaces()? {
            match self.networks_on(&iface.InterfaceGuid) {
                Ok(found) => {
                    success = true;
                    all.extend(found);
                }
                Err(e) => failure = Some(e),
            }
        }
        match failure {
            Some(e) if !success => Err(e),
            _ => Ok(arrange(all)),
        }
    }

    fn is_connected(&self, guid: &GUID, network: &WifiNetwork) -> bool {
        self.networks_on(guid).is_ok_and(|list| {
            list.iter()
                .any(|item| item.connected && item.same_network(network))
        })
    }

    /// Returns the adapters that accepted the scan request.
    fn scan(&self) -> anyhow::Result<HashSet<u128>> {
        let mut scanning = HashSet::new();
        let mut code = 0;
        for i in self.interfaces()? {
            let r = unsafe { WlanScan(self.handle, &i.InterfaceGuid, None, None, None) };
            if r == 0 {
                scanning.insert(i.InterfaceGuid.to_u128());
            } else {
                code = r;
            }
        }
        if scanning.is_empty() {
            check(code, "Wi-Fi scan")?;
        }
        Ok(scanning)
    }

    fn profile(&self, guid: &GUID, name: &str) -> Previous {
        let name = wide(name);
        let mut xml = PWSTR::null();
        // Zero requests the key encrypted; it can be saved back unchanged.
        let mut flags = 0;
        let code = unsafe {
            WlanGetProfile(
                self.handle,
                guid,
                PCWSTR(name.as_ptr()),
                None,
                &mut xml,
                Some(&mut flags),
                None,
            )
        };
        if code == ERROR_NOT_FOUND {
            return Previous::Missing;
        }
        if code != 0 || xml.is_null() {
            return Previous::Unknown;
        }
        // SAFETY: on success `xml` is a terminated string we must free.
        let copy = unsafe {
            let mut units = xml.as_wide().to_vec();
            units.push(0);
            WlanFreeMemory(xml.0 as *const c_void);
            units
        };
        Previous::Saved {
            xml: copy,
            flags: flags & (WLAN_PROFILE_GROUP_POLICY | WLAN_PROFILE_USER),
        }
    }

    /// `xml` must be nul-terminated.
    fn set_profile(&self, guid: &GUID, xml: &[u16], flags: u32) -> anyhow::Result<()> {
        let mut reason = 0;
        let code = unsafe {
            WlanSetProfile(
                self.handle,
                guid,
                flags,
                PCWSTR(xml.as_ptr()),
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

    fn delete_profile(&self, guid: &GUID, name: &str) -> anyhow::Result<()> {
        let name = wide(name);
        let code = unsafe { WlanDeleteProfile(self.handle, guid, PCWSTR(name.as_ptr()), None) };
        check(code, "Forgetting the saved network")
    }

    fn restore(&self, guid: &GUID, name: &str, previous: Previous) -> anyhow::Result<()> {
        match previous {
            Previous::Missing => self.delete_profile(guid, name),
            Previous::Saved { xml, flags } => self.set_profile(guid, &xml, flags),
            // We could not tell what was there, so leave the new profile.
            Previous::Unknown => Ok(()),
        }
    }

    fn start_connection(&self, guid: &GUID, profile: &str) -> anyhow::Result<()> {
        let name = wide(profile);
        let p = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        check(
            unsafe { WlanConnect(self.handle, guid, &p, None) },
            "Connecting",
        )
    }

    fn connect(
        &self,
        n: &WifiNetwork,
        password: Option<WifiPassword>,
        auto: bool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            n.connectable,
            "Windows says this network cannot be connected."
        );
        let guid = GUID::from_u128(n.interface);
        // A list check cannot confirm a re-connection to the current network.
        let was_connected = self.is_connected(&guid, n);
        let (profile, previous) = match (&n.profile, &password) {
            // Saved network, nothing new supplied: reuse Windows' profile as-is.
            (Some(p), None) => (p.clone(), None),
            // New network, or a saved one whose password the user re-entered.
            (existing, _) => {
                let name = existing.clone().unwrap_or_else(|| profile_name(n));
                let previous = self.profile(&guid, &name);
                let flags = match &previous {
                    Previous::Saved { flags, .. } => flags & WLAN_PROFILE_USER,
                    _ => WLAN_PROFILE_USER,
                };
                let xml = profile_xml(n, &name, password.as_ref(), auto)?;
                self.set_profile(&guid, &secret_wide(&xml), flags)?;
                (name, Some(previous))
            }
        };
        drop(password); // wipe the secret as soon as Windows has it

        let outcome = self.start_connection(&guid, &profile).map(|()| {
            wait_for(&self.events, CONNECT_TIMEOUT, |notice| match notice {
                Some(Notice::Connection {
                    interface,
                    profile: ended,
                    reason,
                }) if interface == n.interface && ended == profile => Some(if reason == 0 {
                    Outcome::Connected
                } else {
                    Outcome::Failed(reason)
                }),
                None if !was_connected && self.is_connected(&guid, n) => Some(Outcome::Connected),
                _ => None,
            })
            .unwrap_or(Outcome::Unconfirmed)
        });

        let failure = match outcome {
            Ok(Outcome::Connected) => return Ok(()),
            // Windows may still be trying, so the profile stays.
            Ok(Outcome::Unconfirmed) => anyhow::bail!(
                "Connection was not confirmed. Check the password or network and refresh."
            ),
            Ok(Outcome::Failed(reason)) => anyhow::anyhow!(
                "Could not connect to {}: {}",
                n.name,
                reason_text(reason).unwrap_or_else(|| format!("Windows reason {reason}."))
            ),
            Err(e) => e,
        };
        if let Some(previous) = previous {
            if let Err(e) = self.restore(&guid, &profile, previous) {
                anyhow::bail!("{failure} The saved profile could not be restored: {e}");
            }
        }
        Err(failure)
    }

    fn disconnect(&self, interface: u128) -> anyhow::Result<()> {
        let guid = GUID::from_u128(interface);
        let r = unsafe { WlanDisconnect(self.handle, &guid, None) };
        check(r, "Disconnecting")?;
        wait_for(&self.events, DISCONNECT_TIMEOUT, |notice| {
            let done = match notice {
                Some(notice) => notice == Notice::Disconnected(interface),
                None => self
                    .networks_on(&guid)
                    .is_ok_and(|list| list.iter().all(|n| !n.connected)),
            };
            done.then_some(())
        });
        Ok(())
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        unsafe {
            if self.sender.is_some() {
                // Unregistering waits for a running callback, so the sender
                // it uses can be freed afterwards.
                let _ = WlanRegisterNotification(
                    self.handle,
                    WLAN_NOTIFICATION_SOURCE_NONE,
                    false,
                    None,
                    None,
                    None,
                    None,
                );
            }
            let _ = WlanCloseHandle(self.handle, None);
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
    let saved = from_wide(&n.strProfileName);
    let profile =
        (n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && !saved.is_empty()).then_some(saved);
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

/// Merges duplicate entries and orders the list for display. Windows can list
/// one network both with and without its profile, so the saved entry has to
/// win the merge even if the other sorts first on signal or order.
fn arrange(mut all: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    all.sort_by_key(|n| (!n.connected, n.profile.is_none(), Reverse(n.signal)));
    let mut merged = dedup_networks(all);
    merged.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(b.signal.cmp(&a.signal))
            .then_with(|| a.name.cmp(&b.name))
    });
    merged
}

/// Keeps the first entry of each network. `Vec::dedup_by` only removes
/// *adjacent* duplicates, which misses the same network reported with
/// different signal strengths by two adapters.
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

/// Validates a password. Returns `true` if it is a raw 64-digit hex key.
fn is_hex_key(security: &WifiSecurity, key: &str) -> anyhow::Result<bool> {
    let hex = *security == WifiSecurity::Wpa2Personal
        && key.len() == 64
        && key.bytes().all(|b| b.is_ascii_hexdigit());
    let passphrase = (8..=63).contains(&key.len()) && key.bytes().all(|b| (32..=126).contains(&b));
    anyhow::ensure!(
        hex || passphrase,
        "Enter a valid 8–63 character Wi-Fi password."
    );
    Ok(hex)
}

/// Nul-terminated UTF-16 copy that never reallocates. UTF-16 never needs more
/// units than UTF-8 needs bytes.
fn secret_wide(s: &str) -> Zeroizing<Vec<u16>> {
    let mut out = Zeroizing::new(Vec::with_capacity(s.len() + 1));
    out.extend(s.encode_utf16());
    out.push(0);
    out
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
        Some((raw, is_hex_key(&n.security, raw)?))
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

/// Reloads the list and publishes it. Keeps the old list if the query fails.
fn update(client: &Client, bus: &Sender<Event>, networks: &mut Vec<WifiNetwork>) {
    if let Ok(list) = client.networks() {
        *networks = list;
    }
    publish(bus, networks.clone(), true, None);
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
    let result = match cmd {
        Cmd::Scan => {
            update(&client, bus, networks);
            client.scan().map(|mut scanning| {
                wait_for(&client.events, SCAN_TIMEOUT, |notice| {
                    if let Some(Notice::ScanDone(interface)) = notice {
                        if scanning.remove(&interface) {
                            update(&client, bus, networks);
                        }
                    }
                    scanning.is_empty().then_some(())
                });
            })
        }
        Cmd::Refresh => Ok(()),
        Cmd::Disconnect(id) => client.disconnect(id),
        Cmd::Forget { interface, profile } => {
            client.delete_profile(&GUID::from_u128(interface), &profile)
        }
        Cmd::Connect {
            network,
            password,
            auto,
        } => {
            let status = format!("Connecting to {}…", network.name);
            publish(bus, networks.clone(), true, Some(status));
            client.connect(&network, password, auto)
        }
    };
    let mut message = result.err().map(|e| e.to_string());
    match client.networks() {
        Ok(n) => *networks = n,
        Err(e) => {
            networks.clear();
            message.get_or_insert_with(|| e.to_string());
        }
    }
    publish(bus, networks.clone(), false, message);
}

/// Every command ends by refreshing, so queued refreshes are redundant, as is
/// a second scan. Other requests are always kept, in order.
fn enqueue(queue: &mut VecDeque<Cmd>, cmd: Cmd) {
    match cmd {
        Cmd::Refresh if !queue.is_empty() => {}
        Cmd::Scan if queue.iter().any(|c| matches!(c, Cmd::Scan)) => {}
        cmd => {
            queue.retain(|c| !matches!(c, Cmd::Refresh));
            queue.push_back(cmd);
        }
    }
}

pub fn spawn(bus: Sender<Event>) -> mpsc::SyncSender<Cmd> {
    let (tx, rx) = mpsc::sync_channel(16);
    std::thread::spawn(move || {
        let mut networks = vec![];
        let mut queue = VecDeque::new();
        loop {
            if queue.is_empty() {
                let Ok(cmd) = rx.recv() else { break };
                enqueue(&mut queue, cmd);
            }
            while queue.len() < 16 {
                let Ok(cmd) = rx.try_recv() else { break };
                enqueue(&mut queue, cmd);
            }
            let Some(cmd) = queue.pop_front() else {
                continue;
            };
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

    #[test]
    fn saved_entry_wins_over_its_unsaved_twin() {
        let mut unsaved = net("Home", WifiSecurity::Wpa2Personal);
        unsaved.signal = 90;
        let mut saved = net("Home", WifiSecurity::Wpa2Personal);
        saved.profile = Some("Home".into());
        let out = arrange(vec![unsaved, saved]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].profile.as_deref(), Some("Home"));
    }

    #[test]
    fn secret_buffer_is_terminated_and_never_grows() {
        let text = "a€😀";
        let out = secret_wide(text);
        assert_eq!(out.last(), Some(&0));
        assert_eq!(from_wide(&out), text);
        assert_eq!(out.capacity(), text.len() + 1);
    }

    #[test]
    fn waiting_skips_other_notices_and_times_out() {
        let (tx, rx) = mpsc::channel();
        tx.send(Notice::ScanDone(2)).unwrap();
        tx.send(Notice::Disconnected(1)).unwrap();
        let wanted = |n: Option<Notice>| (n == Some(Notice::Disconnected(1))).then_some(());
        assert_eq!(wait_for(&rx, POLL, wanted), Some(()));
        assert_eq!(wait_for(&rx, Duration::from_millis(20), wanted), None);
    }

    #[test]
    fn redundant_commands_are_merged() {
        let mut queue = VecDeque::new();
        for cmd in [
            Cmd::Refresh,
            Cmd::Scan,
            Cmd::Refresh,
            Cmd::Disconnect(1),
            Cmd::Scan,
        ] {
            enqueue(&mut queue, cmd);
        }
        assert!(matches!(
            Vec::from(queue).as_slice(),
            [Cmd::Scan, Cmd::Disconnect(1)]
        ));
    }
}
