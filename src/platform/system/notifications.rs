//! Out-of-process attention signals + opt-in Windows toast metadata.
//! No process injection, notification contents, audio monitoring, or private databases.
//! Shell attention signals are NOT notification counts; show an exclamation mark
//! when Windows only tells us that an application wants attention.
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    time::{Duration, Instant},
};
use windows::{
    core::{w, Interface},
    ApplicationModel::AppInfo,
    Foundation::{AsyncStatus, IAsyncInfo, IAsyncOperation},
    Win32::{
        Foundation::*,
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
        },
        UI::WindowsAndMessaging::*,
    },
    UI::Notifications::{
        Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
        NotificationKinds,
    },
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToastId {
    app: String,
    id: u32,
    created: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub id: ToastId,
    pub name: String,
}

pub struct AppIdentity<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub app_ids: Vec<&'a str>,
    pub running: bool,
}

impl Toast {
    // Windows provides an AppUserModelId, not necessarily an executable path.
    // Prefer exact AppsFolder identity. For classic Win32 apps only match an
    // unambiguous exact display name; never substring-match unrelated apps.
    fn exact(&self, key: &str) -> bool {
        self.id.app == key || key.strip_prefix("shell:appsfolder\\") == Some(self.id.app.as_str())
    }
}

#[derive(Clone, Debug)]
pub enum Update {
    Flash { key: String, at: Instant },
    Toasts(Vec<Toast>),
    Access(String),
    EmergencyRestore,
    RecoverySettings,
    TogglePause,
    TrayQuit,
}

pub enum Command {
    Enable(IAsyncOperation<UserNotificationListenerAccessStatus>),
    SetEnabled(bool),
}

pub fn request_permission() -> windows::core::Result<Command> {
    Ok(Command::Enable(
        UserNotificationListener::Current()?.RequestAccessAsync()?,
    ))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Badge {
    pub count: usize,
    pub attention: bool,
    pub pulse: Option<Instant>,
}

impl Badge {
    pub fn visible(self) -> bool {
        self.count > 0 || self.attention
    }
    pub fn text(self) -> String {
        if self.count == 0 {
            "!".into()
        } else if self.count > 99 {
            "99+".into()
        } else {
            self.count.to_string()
        }
    }
    pub fn blinking(self, duration: Duration) -> bool {
        self.pulse.is_some_and(|at| at.elapsed() < duration)
    }
}

/// Local acknowledgement state. Windows' notification center and apps' own
/// unread messages are not modified when an application receives focus.
#[derive(Default)]
pub struct Tracker {
    toasts: Vec<Toast>,
    acknowledged: HashSet<ToastId>,
    attention: HashMap<String, Instant>,
    toast_arrivals: HashMap<ToastId, Instant>,
}

impl Tracker {
    pub fn flash(&mut self, key: String, at: Instant) {
        // A FlashWindowEx blink cycle can produce several messages. Coalesce
        // these into one attention badge, without inventing a numeric count.
        if self.attention.len() >= 512 && !self.attention.contains_key(&key) {
            return;
        }
        let renew = self
            .attention
            .get(&key)
            .is_none_or(|old| at.saturating_duration_since(*old) >= Duration::from_secs(2));
        if renew {
            self.attention.insert(key, at);
        }
    }

    pub fn update_toasts(&mut self, toasts: Vec<Toast>) {
        let live: HashSet<_> = toasts.iter().map(|t| t.id.clone()).collect();
        self.acknowledged.retain(|id| live.contains(id));
        self.toast_arrivals.retain(|id, _| live.contains(id));
        for t in &toasts {
            self.toast_arrivals
                .entry(t.id.clone())
                .or_insert_with(Instant::now);
        }
        self.toasts = toasts;
    }

    // The input is the actual visible/running dock list. Ambiguous display
    // names are deliberately left unmatched (still included in the total).
    fn matching_key<'a>(toast: &Toast, apps: &[AppIdentity<'a>]) -> Option<&'a str> {
        // Prefer a running application with an exact OS-reported ID, then
        // a pinned AppsFolder identity, then a unique exact display label.
        let choose = |candidates: Vec<&AppIdentity<'a>>| -> Option<&'a str> {
            let running: Vec<_> = candidates.iter().filter(|a| a.running).collect();
            if running.len() == 1 {
                return Some(running[0].key);
            }
            if candidates.len() == 1 {
                Some(candidates[0].key)
            } else {
                None
            }
        };
        let exact: Vec<_> = apps
            .iter()
            .filter(|app| toast.exact(app.key) || app.app_ids.contains(&toast.id.app.as_str()))
            .collect();
        if !exact.is_empty() {
            return choose(exact);
        }
        let named: Vec<_> = apps
            .iter()
            .filter(|a| {
                !toast.name.is_empty() && a.name.trim().eq_ignore_ascii_case(toast.name.trim())
            })
            .collect();
        // If both a launcher pin and the running app exist, use the running
        // one only when it is unique. Two different running apps are ambiguous.
        choose(named)
    }

    pub fn acknowledge(&mut self, key: &str, app_id: Option<&str>, apps: &[AppIdentity<'_>]) {
        self.attention.remove(key);
        let running_name = apps
            .iter()
            .find(|app| app.key == key && app.running)
            .map(|app| app.name);
        for toast in &self.toasts {
            let matched = Self::matching_key(toast, apps);
            let alias = running_name.is_some_and(|name| {
                toast.name.trim().eq_ignore_ascii_case(name.trim())
                    && apps
                        .iter()
                        .filter(|app| {
                            app.running && app.name.trim().eq_ignore_ascii_case(name.trim())
                        })
                        .count()
                        == 1
                    && matched.is_some_and(|k| k.starts_with(r"shell:appsfolder\"))
            });
            if app_id == Some(toast.id.app.as_str()) || matched == Some(key) || alias {
                self.acknowledged.insert(toast.id.clone());
            }
        }
    }

    pub fn badges(&self, apps: &[AppIdentity<'_>]) -> HashMap<String, Badge> {
        let mut badges = HashMap::new();
        for app in apps {
            if let Some(at) = self.attention.get(app.key) {
                badges.insert(
                    app.key.to_owned(),
                    Badge {
                        attention: true,
                        pulse: Some(*at),
                        count: 0,
                    },
                );
            }
        }
        for toast in &self.toasts {
            if self.acknowledged.contains(&toast.id) {
                continue;
            }
            if let Some(key) = Self::matching_key(toast, apps) {
                let badge = badges.entry(key.to_owned()).or_default();
                badge.count += 1;
                if let Some(at) = self.toast_arrivals.get(&toast.id) {
                    badge.pulse = Some(badge.pulse.map_or(*at, |old| old.max(*at)));
                }
            }
        }
        badges
    }

    pub fn clear_all(&mut self) {
        self.acknowledged
            .extend(self.toasts.iter().map(|t| t.id.clone()));
        self.attention.clear();
    }
    pub fn total(&self) -> (usize, bool) {
        (
            self.toasts
                .iter()
                .filter(|t| !self.acknowledged.contains(&t.id))
                .count(),
            !self.attention.is_empty(),
        )
    }

    pub fn retain_apps(&mut self, live: &HashSet<String>) {
        self.attention.retain(|key, _| live.contains(key));
    }
}

fn publish(tx: &SyncSender<Update>, ctx: &eframe::egui::Context, update: Update) -> bool {
    // Shell callbacks must never block. Toasts are periodic snapshots, so a
    // saturated queue is repaired on the next successful refresh.
    if tx.try_send(update).is_ok() {
        ctx.request_repaint();
        true
    } else {
        false
    }
}

// RegisterShellHookWindow is a legacy shell-listener mechanism, not an
// injected WH_SHELL hook. The host is an invisible top-level tool window.
// Unsupported OS builds may decline registration; toast access remains optional.
#[link(name = "user32")]
extern "system" {
    #[link_name = "RegisterShellHookWindow"]
    fn register_shell_listener(window: HWND) -> BOOL;
    #[link_name = "DeregisterShellHookWindow"]
    fn deregister_shell_listener(window: HWND) -> BOOL;
}

static EMERGENCY_ENABLED: AtomicBool = AtomicBool::new(true);
static EMERGENCY_STATUS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub(crate) fn emergency_status() -> u8 {
    EMERGENCY_STATUS.load(Ordering::Acquire)
}
static RESUME_PENDING: AtomicBool = AtomicBool::new(false);
static SHELL_CHANGED: AtomicBool = AtomicBool::new(false);
static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);

pub(crate) fn take_display_changed() -> bool {
    DISPLAY_CHANGED.swap(false, Ordering::AcqRel)
}

pub(crate) fn take_shell_changed() -> bool {
    SHELL_CHANGED.swap(false, Ordering::AcqRel)
}

pub(crate) fn take_resume() -> bool {
    RESUME_PENDING.swap(false, Ordering::AcqRel)
}
pub fn set_emergency_enabled(enabled: bool) {
    EMERGENCY_ENABLED.store(enabled, Ordering::Relaxed);
}
// Application-owned IDs must be below 0xC000 (Winuser.h).
const RESTORE_HOTKEY: i32 = 0x43F0;
#[link(name = "user32")]
extern "system" {
    #[link_name = "RegisterHotKey"]
    fn register_restore_hotkey(hwnd: HWND, id: i32, mods: u32, key: u32) -> BOOL;
    #[link_name = "UnregisterHotKey"]
    fn unregister_restore_hotkey(hwnd: HWND, id: i32) -> BOOL;
}
struct ShellState {
    shell_message: u32,
    taskbar_created: u32,
    shell: Cell<Option<isize>>,
    registered: Cell<bool>,
    emergency_registered: Cell<bool>,
    emergency_attempted: Cell<bool>,
    tray_registered: Cell<bool>,
    tray_attempt: Cell<Instant>,
    tx: SyncSender<Update>,
    ctx: eframe::egui::Context,
}

extern "C" {
    fn cd_tray_add(hwnd: HWND) -> i32;
    fn cd_tray_remove(hwnd: HWND);
}
const RECOVERY_TRAY: u32 = WM_APP + 88;
unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut ShellState;
    if !ptr.is_null() {
        let state = &*ptr;
        if m == RECOVERY_TRAY
            && w.0 == 1
            && (l.0 as u32 == WM_RBUTTONUP || l.0 as u32 == WM_LBUTTONUP)
        {
            let items = [
                ("Privacy && Safety".to_owned(), Update::RecoverySettings),
                (
                    "Pause / resume integrations".to_owned(),
                    Update::TogglePause,
                ),
                (
                    "Restore Windows Desktop".to_owned(),
                    Update::EmergencyRestore,
                ),
                ("Exit DesktopUI".to_owned(), Update::TrayQuit),
            ];
            if let Some(action) = super::menu::popup(h, &items) {
                publish(&state.tx, &state.ctx, action);
            }
            return LRESULT(0);
        }
        if m == WM_DISPLAYCHANGE {
            DISPLAY_CHANGED.store(true, Ordering::Release);
            state.ctx.request_repaint();
        }
        // WM_POWERBROADCAST / PBT_APMRESUMEAUTOMATIC (0x12, WinUser.h).
        // Keep a separate atomic latch so a full notification queue cannot lose resume.
        if m == WM_POWERBROADCAST && w.0 == 0x0A {
            // PBT_APMPOWERSTATUSCHANGE: worker reads state off the UI thread.
            super::power::refresh();
        }
        if m == WM_POWERBROADCAST && w.0 == 0x12 {
            RESUME_PENDING.store(true, Ordering::Release);
            state.ctx.request_repaint();
            return LRESULT(1);
        }
        if state.shell_message != 0 && m == state.shell_message {
            // HSHELL_FLASH (HSHELL_REDRAW | HSHELL_HIGHBIT).
            if w.0 == 0x8006 {
                let app = HWND(l.0 as *mut _);
                if IsWindow(app).as_bool() {
                    if let Some(key) = super::winwatch::attention_key(app) {
                        // Ignore flashes from the actually foreground app.
                        let foreground = super::winwatch::attention_key(GetForegroundWindow());
                        if foreground.as_deref() != Some(key.as_str()) {
                            publish(
                                &state.tx,
                                &state.ctx,
                                Update::Flash {
                                    key,
                                    at: Instant::now(),
                                },
                            );
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        if m == WM_HOTKEY
            && w.0 == RESTORE_HOTKEY as usize
            && EMERGENCY_ENABLED.load(Ordering::Relaxed)
        {
            publish(&state.tx, &state.ctx, Update::EmergencyRestore);
            return LRESULT(0);
        }
        if (state.taskbar_created != 0 && m == state.taskbar_created) || m == WM_TIMER {
            if m == state.taskbar_created
                || (!state.tray_registered.get()
                    && state.tray_attempt.get().elapsed() >= Duration::from_secs(30))
            {
                state.tray_attempt.set(Instant::now());
                state.tray_registered.set(cd_tray_add(h) != 0);
            }
            let enabled = EMERGENCY_ENABLED.load(Ordering::Relaxed);
            if enabled && !state.emergency_attempted.get() {
                state.emergency_attempted.set(true);
                let ok = register_restore_hotkey(
                    h,
                    RESTORE_HOTKEY,
                    0x0001 | 0x0002 | 0x0004 | 0x4000,
                    0x44,
                )
                .as_bool();
                state.emergency_registered.set(ok);
                EMERGENCY_STATUS.store(if ok { 1 } else { 2 }, Ordering::Release);
                if !ok {
                    publish(
                        &state.tx,
                        &state.ctx,
                        Update::Access(
                            "Emergency restore shortcut unavailable (already in use).".into(),
                        ),
                    );
                }
            } else if !enabled {
                if state.emergency_registered.replace(false) {
                    let _ = unregister_restore_hotkey(h, RESTORE_HOTKEY);
                }
                state.emergency_attempted.set(false);
                EMERGENCY_STATUS.store(0, Ordering::Release);
            }
            let shell = super::taskbar::shell_handle();
            let changed = (state.taskbar_created != 0 && m == state.taskbar_created)
                || shell != state.shell.get();
            if changed || !state.registered.get() {
                state.shell.set(shell);
                if state.registered.get() {
                    let _ = deregister_shell_listener(h);
                }
                state.registered.set(register_shell_listener(h).as_bool());
                state.tray_registered.set(cd_tray_add(h) != 0);
                if changed {
                    SHELL_CHANGED.store(true, Ordering::Release);
                    state.ctx.request_repaint();
                }
            }
            return LRESULT(0);
        }
    }
    DefWindowProcW(h, m, w, l)
}

fn shell_thread(tx: SyncSender<Update>, ctx: eframe::egui::Context) {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let instance = HINSTANCE(module.0);
        let class = w!("DesktopUI.NotificationAttention");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let Ok(h) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("DesktopUI notification listener"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            instance,
            None,
        ) else {
            return;
        };
        let mut state = Box::new(ShellState {
            shell_message: RegisterWindowMessageW(w!("SHELLHOOK")),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            shell: Cell::new(super::taskbar::shell_handle()),
            registered: Cell::new(false),
            emergency_registered: Cell::new(false),
            emergency_attempted: Cell::new(false),
            tray_registered: Cell::new(false),
            tray_attempt: Cell::new(Instant::now()),
            tx,
            ctx,
        });
        if state.shell_message == 0 || state.taskbar_created == 0 {
            tracing::warn!(
                "Some shell broadcasts are unavailable; continuing with the recovery timer"
            );
        }
        SetWindowLongPtrW(h, GWLP_USERDATA, (&mut *state as *mut ShellState) as isize);
        state.registered.set(register_shell_listener(h).as_bool());
        // Check Explorer restarts even if its broadcast is missed.
        SetTimer(h, 1, 500, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        cd_tray_remove(h);
        let _ = KillTimer(h, 1);
        if state.emergency_registered.get() {
            let _ = unregister_restore_hotkey(h, RESTORE_HOTKEY);
        }
        let _ = deregister_shell_listener(h);
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        let _ = DestroyWindow(h);
    }
}

fn app_identity(info: AppInfo) -> Option<(String, String)> {
    let app = info.AppUserModelId().ok()?.to_string().to_lowercase();
    if app.is_empty() {
        return None;
    }
    let name = info
        .DisplayInfo()
        .and_then(|d| d.DisplayName())
        .map(|s| s.to_string())
        .unwrap_or_default();
    Some((app, name))
}

/// Only metadata (source ID, timestamp, notification ID and app name) is read.
/// In particular, never access UserNotification.Notification() or its text.
fn read_toasts(listener: &UserNotificationListener) -> windows::core::Result<Vec<Toast>> {
    let op = listener.GetNotificationsAsync(NotificationKinds::Toast)?;
    // Never wait indefinitely on the notification service.
    let info = op.cast::<IAsyncInfo>()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while info.Status()? == AsyncStatus::Started {
        if Instant::now() >= deadline {
            let _ = info.Cancel();
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x800705B4u32 as i32,
            )));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let result = op.GetResults()?;
    let mut out = Vec::new();
    for n in result {
        let (Ok(info), Ok(id), Ok(created)) = (n.AppInfo(), n.Id(), n.CreationTime()) else {
            continue;
        };
        let Some((app, name)) = app_identity(info) else {
            continue;
        };
        out.push(Toast {
            id: ToastId {
                app,
                id,
                created: created.UniversalTime,
            },
            name,
        });
    }
    // Normalize order and deduplicate snapshot entries.
    out.sort_by(|a, b| (&a.id.app, a.id.id, a.id.created).cmp(&(&b.id.app, b.id.id, b.id.created)));
    out.dedup_by(|a, b| a.id == b.id);
    Ok(out)
}

fn toast_thread(
    rx: Receiver<Command>,
    tx: SyncSender<Update>,
    ctx: eframe::egui::Context,
    mut enabled: bool,
) {
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    // No permission request on startup: use only already granted consent.
    let mut listener = UserNotificationListener::Current().ok();
    let mut previous: Option<Vec<Toast>> = None;
    loop {
        if enabled {
            if let Some(current) = listener.as_ref() {
                if current.GetAccessStatus().ok()
                    == Some(UserNotificationListenerAccessStatus::Allowed)
                {
                    match read_toasts(current) {
                        Ok(toasts) => {
                            if previous.as_ref() != Some(&toasts)
                                && publish(&tx, &ctx, Update::Toasts(toasts.clone()))
                            {
                                previous = Some(toasts);
                            }
                        }
                        // Retain the last successful snapshot on a transient
                        // service failure; revocation is handled separately.
                        Err(_) => {}
                    }
                } else if previous.is_some() {
                    if publish(&tx, &ctx, Update::Toasts(vec![])) {
                        previous = None;
                    }
                }
            }
        }
        match rx.recv_timeout(Duration::from_secs(if enabled { 2 } else { 30 })) {
            Ok(Command::Enable(operation)) => {
                let deadline = Instant::now() + Duration::from_secs(120);
                let result = operation.cast::<IAsyncInfo>().ok().and_then(|info| {
                    while info.Status().ok() == Some(AsyncStatus::Started) {
                        if Instant::now() >= deadline {
                            let _ = info.Cancel();
                            return None;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    operation.GetResults().ok()
                });
                listener = UserNotificationListener::Current().ok();
                let message = if result == Some(UserNotificationListenerAccessStatus::Allowed) {
                    "Success · Windows notification access granted"
                } else {
                    "Failed · Windows notification access unavailable or denied. Attention badges still work."
                };
                publish(&tx, &ctx, Update::Access(message.into()));
            }
            Ok(Command::SetEnabled(value)) => {
                enabled = value;
                if !enabled {
                    publish(&tx, &ctx, Update::Toasts(vec![]));
                    previous = None;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(listener);
    unsafe {
        CoUninitialize();
    }
}

pub fn spawn(ctx: eframe::egui::Context, enabled: bool) -> (Sender<Command>, Receiver<Update>) {
    let (tx, rx) = mpsc::sync_channel(256);
    let (commands, cmd_rx) = mpsc::channel();
    let shell_ctx = ctx.clone();
    let shell_tx = tx.clone();
    let _ = std::thread::Builder::new()
        .name("desktopui-shell-attention".into())
        .spawn(move || shell_thread(shell_tx, shell_ctx));
    let _ = std::thread::Builder::new()
        .name("desktopui-toast-counts".into())
        .spawn(move || toast_thread(cmd_rx, tx, ctx, enabled));
    (commands, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(id: u32, name: &str) -> Toast {
        Toast {
            id: ToastId {
                app: "test.app".into(),
                id,
                created: 0,
            },
            name: name.into(),
        }
    }
    fn app<'a>(key: &'a str, name: &'a str) -> AppIdentity<'a> {
        AppIdentity {
            key,
            name,
            app_ids: vec![],
            running: false,
        }
    }
    #[test]
    fn real_counts_clear_on_focus_and_new_toasts_reappear() {
        let mut t = Tracker::default();
        let apps = [app("c:\\discord.exe", "Discord")];
        t.update_toasts(vec![toast(1, "Discord"), toast(2, "Discord")]);
        assert_eq!(t.badges(&apps)[apps[0].key].count, 2);
        t.acknowledge(apps[0].key, None, &apps);
        assert!(t.badges(&apps).is_empty());
        t.update_toasts(vec![
            toast(1, "Discord"),
            toast(2, "Discord"),
            toast(3, "Discord"),
        ]);
        assert_eq!(t.badges(&apps)[apps[0].key].count, 1);
    }
    #[test]
    fn repeated_flash_is_attention_not_a_fake_message_count() {
        let mut t = Tracker::default();
        let apps = [app("app.exe", "App")];
        for _ in 0..10 {
            t.flash("app.exe".into(), Instant::now());
        }
        let badge = t.badges(&apps)["app.exe"];
        assert!(badge.attention);
        assert_eq!(badge.count, 0);
        assert_eq!(badge.text(), "!");
        t.acknowledge("app.exe", None, &apps);
        assert!(t.badges(&apps).is_empty());
    }
    #[test]
    fn ambiguous_names_are_not_assigned_to_wrong_icon() {
        let mut t = Tracker::default();
        t.update_toasts(vec![toast(1, "App")]);
        assert!(t
            .badges(&[app("a.exe", "App"), app("b.exe", "App")])
            .is_empty());
        assert_eq!(t.total().0, 1);
        assert_eq!(
            t.badges(&[
                app("shell:appsfolder\\test.app", "App"),
                app("b.exe", "App")
            ])["shell:appsfolder\\test.app"]
                .count,
            1
        );
    }
}
