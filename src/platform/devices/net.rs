//! Current connection via WLAN and Network List Manager. No Wi-Fi scans or
//! location permission requests. If Windows blocks SSID access, show connectivity only.
//!
//! * **Event-driven**: wakes on IP-interface changes, connectivity-hint changes
//!   (Win10 2004+) and WLAN ACM/MSM notifications (connect, disconnect, signal
//!   quality), then coalesces bursts. A slow safety poll remains as a backstop,
//!   and drops back to the old 4s cadence if any event source is unavailable.
//! * **Resources are held, not rebuilt**: the Network List Manager object and the
//!   WLAN client handle live for the thread's lifetime (re-created on failure),
//!   instead of being opened and torn down every few seconds.
//! * **Self-healing**: if the WLAN service restarts or a Wi-Fi adapter appears
//!   later (USB dongle), the handle is re-opened (retried every 30s).
//! * **Quiet bus**: only meaningful changes are sent; signal wobble under
//!   5 points is suppressed, and Wi-Fi scan chatter caused by other apps is
//!   ignored.
//! * **Multi-adapter**: with several connected Wi-Fi adapters, the strongest wins.
//! * **No leaks**: WLAN buffers, handles, and notification registrations are all
//!   owned by RAII guards.
//! * The thread now stays alive if the bus has no receivers *yet* (the old code
//!   exited on the first failed send, which could kill it at startup); it stops
//!   after the bus has had no receivers for 30s.
//!
//! `windows` features: `Win32_Foundation`, `Win32_NetworkManagement_IpHelper`,
//! `Win32_NetworkManagement_WiFi`, `Win32_Networking_NetworkListManager`,
//! `Win32_Networking_WinSock`, `Win32_System_Com`.
use crate::{bus::Event, types::NetState};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::GUID,
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::{
            IpHelper::{
                CancelMibChangeNotify2, NotifyIpInterfaceChange,
                NotifyNetworkConnectivityHintChange, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
            },
            WiFi::*,
        },
        Networking::{
            NetworkListManager::*,
            WinSock::{ADDRESS_FAMILY, NL_NETWORK_CONNECTIVITY_HINT},
        },
        System::Com::*,
    },
};

/// Backstop poll when every event source registered successfully.
const EVENT_POLL: Duration = Duration::from_secs(15);
/// Poll cadence when some event source is missing (the original behavior).
const FALLBACK_POLL: Duration = Duration::from_secs(4);
/// Quiet period used to merge bursts of events into one query.
const DEBOUNCE: Duration = Duration::from_millis(250);
const MAX_DEBOUNCE_ROUNDS: usize = 8;
/// How long to wait before trying to (re)open the WLAN client.
const WLAN_RETRY: Duration = Duration::from_secs(30);
/// Signal-only changes smaller than this are not worth a bus event.
const SIGNAL_HYSTERESIS: u32 = 5;
/// Stop once nobody has been listening on the bus for this long.
const ORPHAN_GRACE: Duration = Duration::from_secs(30);
const WLAN_CLIENT_VERSION: u32 = 2;

pub fn spawn(bus: Sender<Event>) {
    let _ = std::thread::Builder::new()
        .name("net-watch".into())
        .spawn(move || run(bus));
}

// ───────────────────────────── change detection ─────────────────────────────

/// Is `new` different enough from the last *sent* state to publish?
/// Compares the whole `NetState` (so fields added later are covered) but lets
/// small signal drift through unreported.
fn significant(prev: &NetState, new: &NetState) -> bool {
    let mut same_but_signal = prev.clone();
    same_but_signal.signal = new.signal;
    same_but_signal != *new
        || (prev.signal == 0) != (new.signal == 0)
        || prev.signal.abs_diff(new.signal) >= SIGNAL_HYSTERESIS
}

fn ssid_string(ssid: &DOT11_SSID) -> String {
    let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    String::from_utf8_lossy(&ssid.ucSSID[..len]).into_owned()
}

// ───────────────────────────── wake plumbing ─────────────────────────────

/// Event callbacks run on OS threads; all they do is nudge the worker.
/// A 1-slot channel with `try_send` coalesces any number of events into one wake-up.
struct Wake(SyncSender<()>);

unsafe fn poke(ctx: *const c_void) {
    if let Some(wake) = (ctx as *const Wake).as_ref() {
        let _ = wake.0.try_send(());
    }
}

unsafe extern "system" fn on_interface_change(
    ctx: *const c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    poke(ctx);
}

unsafe extern "system" fn on_hint_change(ctx: *const c_void, _hint: NL_NETWORK_CONNECTIVITY_HINT) {
    poke(ctx);
}

unsafe extern "system" fn on_wlan(data: *mut L2_NOTIFICATION_DATA, ctx: *mut c_void) {
    // Other apps (and Windows itself) scan constantly; those results never
    // change our state, so don't wake for them.
    if let Some(d) = data.as_ref() {
        if d.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM {
            let noise = [
                wlan_notification_acm_scan_complete.0,
                wlan_notification_acm_scan_fail.0,
                wlan_notification_acm_scan_list_refresh.0,
            ];
            if noise.iter().any(|&code| code as u32 == d.NotificationCode) {
                return;
            }
        }
    }
    poke(ctx as *const c_void);
}

/// IP Helper change registrations, cancelled on drop (which also waits for
/// in-flight callbacks, so the `Wake` they point at can't dangle).
struct IpSubscriptions(Vec<HANDLE>);

impl IpSubscriptions {
    unsafe fn new(wake: &Arc<Wake>) -> Self {
        let ctx = Arc::as_ptr(wake) as *const c_void;
        let mut handles = Vec::new();

        let mut h = HANDLE::default();
        if NotifyIpInterfaceChange(
            ADDRESS_FAMILY(0),
            Some(on_interface_change),
            Some(ctx),
            false,
            &mut h,
        )
        .0 == 0
        {
            handles.push(h);
        }
        // Fires when internet reachability changes (e.g. captive portal, cable
        // pulled upstream). Not available before Windows 10 2004; that's fine.
        let mut h = HANDLE::default();
        if NotifyNetworkConnectivityHintChange(Some(on_hint_change), Some(ctx), false, &mut h).0
            == 0
        {
            handles.push(h);
        }
        Self(handles)
    }

    /// Both sources registered.
    fn complete(&self) -> bool {
        self.0.len() == 2
    }
}

impl Drop for IpSubscriptions {
    fn drop(&mut self) {
        for &h in &self.0 {
            unsafe {
                let _ = CancelMibChangeNotify2(h);
            }
        }
    }
}

// ───────────────────────────── WLAN ─────────────────────────────

/// Owns memory returned by the WLAN API and frees it on drop.
struct WlanBuf<T>(*mut T);
impl<T> Drop for WlanBuf<T> {
    fn drop(&mut self) {
        unsafe { WlanFreeMemory(self.0 as *const c_void) };
    }
}

struct WifiInfo {
    ssid: String,
    signal: u32,
}

enum WlanError {
    /// The handle is dead (service restarted, adapter removed): reopen it.
    Stale,
    Other,
}

struct WlanClient {
    handle: HANDLE,
    /// Whether change notifications registered (otherwise signal needs polling).
    notifying: bool,
    _wake: Arc<Wake>, // keeps the callback context alive for our lifetime
}

impl WlanClient {
    unsafe fn open(wake: &Arc<Wake>) -> Option<Self> {
        let mut version = 0u32;
        let mut handle = HANDLE::default();
        if WlanOpenHandle(WLAN_CLIENT_VERSION, None, &mut version, &mut handle) != 0 {
            return None; // no WLAN service/adapter (e.g. a desktop on Ethernet)
        }
        let notifying = WlanRegisterNotification(
            handle,
            WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM,
            true, // ignore duplicates
            Some(on_wlan),
            Some(Arc::as_ptr(wake) as *const c_void),
            None,
            None,
        ) == 0;
        Some(Self {
            handle,
            notifying,
            _wake: wake.clone(),
        })
    }

    /// The strongest connected Wi-Fi connection, if any.
    unsafe fn current(&self) -> std::result::Result<Option<WifiInfo>, WlanError> {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
        let rc = WlanEnumInterfaces(self.handle, None, &mut list);
        if rc != 0 || list.is_null() {
            // ERROR_INVALID_HANDLE (6) / ERROR_SERVICE_NOT_ACTIVE (1062)
            return Err(if rc == 6 || rc == 1062 {
                WlanError::Stale
            } else {
                WlanError::Other
            });
        }
        let list = WlanBuf(list);
        let interfaces = std::slice::from_raw_parts(
            (*list.0).InterfaceInfo.as_ptr(),
            (*list.0).dwNumberOfItems as usize,
        );
        let mut best: Option<WifiInfo> = None;
        for iface in interfaces {
            if iface.isState != wlan_interface_state_connected {
                continue;
            }
            if let Some(info) = self.connection(&iface.InterfaceGuid) {
                if best.as_ref().map_or(true, |b| info.signal > b.signal) {
                    best = Some(info);
                }
            }
        }
        Ok(best)
    }

    /// Reads the current connection of one interface. Returns `None` if Windows
    /// refuses (SSID access blocked) or reports a malformed structure; the
    /// caller then shows connectivity only.
    unsafe fn connection(&self, guid: &GUID) -> Option<WifiInfo> {
        let mut size = 0u32;
        let mut data: *mut c_void = ptr::null_mut();
        let rc = WlanQueryInterface(
            self.handle,
            guid,
            wlan_intf_opcode_current_connection,
            None,
            &mut size,
            &mut data,
            None,
        );
        if rc != 0 || data.is_null() {
            return None;
        }
        let buf = WlanBuf(data as *mut WLAN_CONNECTION_ATTRIBUTES);
        if (size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
            return None;
        }
        let association = &(*buf.0).wlanAssociationAttributes;
        Some(WifiInfo {
            ssid: ssid_string(&association.dot11Ssid),
            signal: association.wlanSignalQuality.min(100),
        })
    }
}

impl Drop for WlanClient {
    fn drop(&mut self) {
        unsafe {
            // Unregistering waits for running callbacks; never call from one.
            let _ = WlanRegisterNotification(
                self.handle,
                WLAN_NOTIFICATION_SOURCE_NONE,
                true,
                None,
                None,
                None,
                None,
            );
            let _ = WlanCloseHandle(self.handle, None);
        }
    }
}

// ───────────────────────────── probe ─────────────────────────────

/// Long-lived query state: the NLM object and the WLAN client.
struct Probe {
    wake: Arc<Wake>,
    nlm: Option<INetworkListManager>,
    wlan: Option<WlanClient>,
    next_wlan_attempt: Instant,
}

impl Probe {
    fn new(wake: Arc<Wake>) -> Self {
        Self {
            wake,
            nlm: None,
            wlan: None,
            next_wlan_attempt: Instant::now(),
        }
    }

    /// True while some data can only be refreshed by polling.
    fn needs_fast_poll(&self) -> bool {
        self.wlan.as_ref().is_some_and(|w| !w.notifying)
    }

    fn internet(&mut self) -> bool {
        unsafe {
            if self.nlm.is_none() {
                self.nlm = CoCreateInstance::<_, INetworkListManager>(
                    &NetworkListManager,
                    None,
                    CLSCTX_ALL,
                )
                .ok();
            }
            match self.nlm.as_ref().map(|nlm| nlm.GetConnectivity()) {
                Some(Ok(c)) => {
                    c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0
                }
                Some(Err(_)) => {
                    self.nlm = None; // service restarted; recreate next time
                    false
                }
                None => false,
            }
        }
    }

    fn wifi(&mut self) -> Option<WifiInfo> {
        if self.wlan.is_none() && Instant::now() >= self.next_wlan_attempt {
            self.wlan = unsafe { WlanClient::open(&self.wake) };
            if self.wlan.is_none() {
                self.next_wlan_attempt = Instant::now() + WLAN_RETRY;
            }
        }
        match unsafe { self.wlan.as_ref()?.current() } {
            Ok(info) => info,
            Err(WlanError::Stale) => {
                self.wlan = None; // drop now; reopen after the retry delay
                self.next_wlan_attempt = Instant::now() + WLAN_RETRY;
                None
            }
            Err(WlanError::Other) => None,
        }
    }

    fn query(&mut self) -> NetState {
        let mut st = NetState::default();
        st.internet = self.internet();
        if let Some(info) = self.wifi() {
            st.ssid = Some(info.ssid);
            st.signal = info.signal;
        }
        st
    }
}

// ───────────────────────────── worker ─────────────────────────────

struct ComGuard(bool);
impl ComGuard {
    fn init() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Merges a burst of wake-ups into one.
fn debounce(rx: &Receiver<()>) {
    for _ in 0..MAX_DEBOUNCE_ROUNDS {
        if rx.recv_timeout(DEBOUNCE).is_err() {
            break;
        }
    }
}

fn run(bus: Sender<Event>) {
    // Locals drop in reverse order: probe (WLAN) → ip subscriptions → wake → COM.
    let _com = ComGuard::init();
    let (tx, rx) = mpsc::sync_channel(1);
    let wake = Arc::new(Wake(tx));
    let ip = unsafe { IpSubscriptions::new(&wake) };
    let mut probe = Probe::new(wake.clone());

    let mut last_sent: Option<NetState> = None;
    let mut orphaned_since: Option<Instant> = None;

    loop {
        let state = probe.query();
        if last_sent
            .as_ref()
            .map_or(true, |prev| significant(prev, &state))
        {
            // A failed send just means nobody is listening yet; keep the old
            // baseline so the next wake-up retries.
            if bus.send(Event::Net(state.clone())).is_ok() {
                last_sent = Some(state);
            }
        }

        if bus.receiver_count() == 0 {
            let since = *orphaned_since.get_or_insert_with(Instant::now);
            if since.elapsed() > ORPHAN_GRACE {
                break;
            }
        } else {
            orphaned_since = None;
        }

        let poll = if ip.complete() && !probe.needs_fast_poll() {
            super::resource_poll(6, EVENT_POLL.as_secs(), 30)
        } else {
            FALLBACK_POLL
        };
        match rx.recv_timeout(poll) {
            Ok(()) => debounce(&rx),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn state(internet: bool, ssid: Option<&str>, signal: u32) -> NetState {
        let mut s = NetState::default();
        s.internet = internet;
        s.ssid = ssid.map(str::to_owned);
        s.signal = signal;
        s
    }

    #[test]
    fn small_signal_drift_is_not_significant() {
        let base = state(true, Some("Home"), 70);
        assert!(!significant(&base, &state(true, Some("Home"), 72)));
        assert!(!significant(&base, &state(true, Some("Home"), 66)));
        assert!(significant(&base, &state(true, Some("Home"), 75)));
        assert!(significant(&base, &state(true, Some("Home"), 60)));
    }

    #[test]
    fn real_changes_always_get_through() {
        let base = state(true, Some("Home"), 70);
        assert!(significant(&base, &state(false, Some("Home"), 70)));
        assert!(significant(&base, &state(true, Some("Cafe"), 70)));
        assert!(significant(&base, &state(true, None, 0)));
        // Signal appearing/disappearing counts even when tiny.
        assert!(significant(
            &state(true, Some("X"), 0),
            &state(true, Some("X"), 1)
        ));
        assert!(significant(
            &state(true, Some("X"), 2),
            &state(true, Some("X"), 0)
        ));
    }

    #[test]
    fn drift_does_not_accumulate_silently() {
        // Compared against the last *sent* state, so slow drift eventually reports.
        let sent = state(true, Some("Home"), 70);
        assert!(!significant(&sent, &state(true, Some("Home"), 73)));
        assert!(significant(&sent, &state(true, Some("Home"), 76)));
    }

    #[test]
    fn ssid_decoding_is_bounded_and_lossy() {
        let mut ssid = DOT11_SSID::default();
        ssid.ucSSID[..4].copy_from_slice(b"Home");
        ssid.uSSIDLength = 4;
        assert_eq!(ssid_string(&ssid), "Home");

        ssid.uSSIDLength = 200; // corrupt length must not read out of bounds
        assert_eq!(ssid_string(&ssid).trim_end_matches('\0').len(), 4);

        ssid.ucSSID[..2].copy_from_slice(&[0xff, 0xfe]); // not UTF-8
        ssid.uSSIDLength = 2;
        assert_eq!(ssid_string(&ssid), "\u{fffd}\u{fffd}");
    }

    #[test]
    fn wake_pokes_coalesce() {
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = Wake(tx);
        let ctx = &wake as *const Wake as *const c_void;
        unsafe {
            poke(ctx);
            poke(ctx);
            poke(ctx);
            poke(ptr::null()); // null context is ignored
        }
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err()); // three pokes, one wake-up
    }
}
