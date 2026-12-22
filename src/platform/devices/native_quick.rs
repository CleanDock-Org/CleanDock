//! Out-of-process UI Automation bridge to the two actual Windows Quick Settings
//! switches. Never open the flyout automatically for Airplane mode. Strict
//! shell identity + exact automation ID + TogglePattern are required. Never
//! inject into Explorer, click coordinates, edit CloudStore or change policies.
use anyhow::{ensure, Context as _, Result};
use eframe::egui::Context;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, BSTR, PWSTR, VARIANT},
    Win32::{
        Foundation::{CloseHandle, HWND},
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            SystemInformation::GetWindowsDirectoryW,
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::{
            Accessibility::*,
            Input::KeyboardAndMouse::GetAsyncKeyState,
            WindowsAndMessaging::{
                GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
                IsWindowVisible, GA_ROOT,
            },
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Airplane,
    NightLight,
}

impl Switch {
    fn id(self) -> &'static str {
        match self {
            Self::Airplane => "Microsoft.QuickAction.AirplaneMode",
            Self::NightLight => "Microsoft.QuickAction.BlueLightReduction",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Airplane => "Airplane mode",
            Self::NightLight => "Night light",
        }
    }
    fn other(self) -> Self {
        match self {
            Self::Airplane => Self::NightLight,
            Self::NightLight => Self::Airplane,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Switches {
    // Last confirmed states, not inferred from Wi-Fi/Bluetooth or warmth.
    pub airplane: Option<bool>,
    pub night_light: Option<bool>,
    pub pending: Option<Switch>,
}
impl Switches {
    pub fn set(&mut self, which: Switch, value: Option<bool>) {
        match which {
            Switch::Airplane => self.airplane = value,
            Switch::NightLight => self.night_light = value,
        }
    }
}
pub struct Reply {
    pub which: Switch,
    pub result: std::result::Result<bool, String>,
    pub other: Option<(Switch, bool)>,
}

fn foreground() -> HWND {
    unsafe {
        let h = GetForegroundWindow();
        let root = GetAncestor(h, GA_ROOT);
        if root.0.is_null() {
            h
        } else {
            root
        }
    }
}

fn allowed_host(class: &str, image: &str, windows: &str) -> bool {
    let directory = windows.trim_end_matches('\\').to_ascii_lowercase();
    let image = image.to_ascii_lowercase();
    match class {
        "ControlCenterWindow" => image == format!(r"{directory}\system32\shellhost.exe"),
        "Windows.UI.Core.CoreWindow" => [
            format!(r"{directory}\systemapps\shellexperiencehost_cw5n1h2txyewy\shellexperiencehost.exe"),
            format!(r"{directory}\systemapps\microsoft.windows.shellexperiencehost_cw5n1h2txyewy\shellexperiencehost.exe"),
            format!(r"{directory}\system32\shellhost.exe"),
        ].contains(&image),
        _ => false,
    }
}

/// The HWND must be a visible, actual Windows shell host, not an arbitrary
/// window with a matching title (or an executable of the same basename).
fn shell_pid(h: HWND) -> Option<u32> {
    unsafe {
        if h.0.is_null() || !IsWindowVisible(h).as_bool() {
            return None;
        }
        let mut cls = [0u16; 128];
        let len = GetClassNameW(h, &mut cls);
        if len <= 0 {
            return None;
        }
        let class = String::from_utf16_lossy(&cls[..len as usize]);
        if !matches!(
            class.as_str(),
            "ControlCenterWindow" | "Windows.UI.Core.CoreWindow"
        ) {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(h, Some(&mut pid)) == 0 || pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut image = vec![0u16; 32768];
        let mut n = image.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut n,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        let mut dir = [0u16; 32768];
        let d = GetWindowsDirectoryW(Some(&mut dir)) as usize;
        if d == 0 || d >= dir.len() || n as usize >= image.len() {
            return None;
        }
        let mut now = 0;
        GetWindowThreadProcessId(h, Some(&mut now));
        (now == pid
            && allowed_host(
                &class,
                &String::from_utf16_lossy(&image[..n as usize]),
                &String::from_utf16_lossy(&dir[..d]),
            ))
        .then_some(pid)
    }
}

fn still_foreground(h: HWND, pid: u32) -> bool {
    foreground() == h && shell_pid(h) == Some(pid)
}

fn modifiers_released() -> bool {
    // Avoid changing a held physical key or synthesizing a different chord.
    [0x10, 0x11, 0x12, 0x5b, 0x5c, 0x41, 0x1b]
        .iter()
        .all(|&key| unsafe { GetAsyncKeyState(key) >= 0 })
}

fn exact_element(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    id: &str,
    pid: u32,
) -> Result<Option<IUIAutomationElement>> {
    unsafe {
        let value = VARIANT::from(BSTR::from(id));
        let condition = automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &value)?;
        let found = root.FindAll(TreeScope_Descendants, &condition)?;
        let count = found.Length()?;
        // Ambiguous providers are not safe targets; never select by ordinal.
        ensure!(count <= 1, "Windows exposed duplicate switch IDs");
        if count == 0 {
            return Ok(None);
        }
        let item = found.GetElement(0)?;
        ensure!(
            item.CurrentAutomationId()?.to_string() == id && item.CurrentProcessId()? as u32 == pid,
            "Windows switch identity changed"
        );
        Ok(Some(item))
    }
}

fn read_state(item: &IUIAutomationElement) -> Result<bool> {
    unsafe {
        let pattern: IUIAutomationTogglePattern = item.GetCurrentPatternAs(UIA_TogglePatternId)?;
        match pattern.CurrentToggleState()? {
            state if state == ToggleState_On => Ok(true),
            state if state == ToggleState_Off => Ok(false),
            _ => anyhow::bail!("Windows did not expose a definite On/Off state"),
        }
    }
}

// Airplane mode powers radios up or down, so its tile reacts more slowly than
// an ordinary switch and can be briefly disabled, rebuilt or reverted.

/// Longest wait for a busy tile to accept input, within the overall deadline.
const AIRPLANE_READY: Duration = Duration::from_secs(2);
/// Longest wait for Windows to finish switching the radios.
const AIRPLANE_CONFIRM: Duration = Duration::from_secs(6);
/// The new state must stay this long, so a change that bounces back is caught.
const AIRPLANE_HOLD: Duration = Duration::from_millis(600);

/// Tracks whether the requested state has been reached and has stayed.
struct Settle {
    want: bool,
    since: Option<Instant>,
    last: Option<bool>,
}

impl Settle {
    fn new(want: bool) -> Self {
        Self {
            want,
            since: None,
            last: None,
        }
    }

    /// `state` is `None` while the tile cannot be read.
    fn observe(&mut self, now: Instant, state: Option<bool>) -> bool {
        if state.is_some() {
            self.last = state;
        }
        if state != Some(self.want) {
            self.since = None;
            return false;
        }
        now.duration_since(*self.since.get_or_insert(now)) >= AIRPLANE_HOLD
    }
}

fn airplane_failure(want: bool, last: Option<bool>, rejected: Option<&str>) -> String {
    let name = |on: bool| if on { "On" } else { "Off" };
    match (last, rejected) {
        (Some(on), Some(error)) if on != want => {
            format!(
                "Windows rejected the change; it is still {} ({error})",
                name(on)
            )
        }
        (Some(on), None) if on != want => format!(
            "Windows kept it {}. Check for a physical wireless switch",
            name(on)
        ),
        _ => "The change could not be confirmed. Check Quick Settings".into(),
    }
}

/// Waits, without acting, until the airplane tile is enabled with a definite
/// state. Returns the freshest element.
fn airplane_ready(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    h: HWND,
    pid: u32,
    deadline: Instant,
) -> Result<IUIAutomationElement> {
    let until = deadline.min(Instant::now() + AIRPLANE_READY);
    loop {
        ensure!(still_foreground(h, pid), "Quick Settings changed");
        if let Ok(Some(item)) = exact_element(automation, root, Switch::Airplane.id(), pid) {
            let enabled = unsafe { item.CurrentIsEnabled() }.is_ok_and(|b| b.as_bool());
            if enabled && read_state(&item).is_ok() {
                return Ok(item);
            }
        }
        ensure!(
            Instant::now() < until,
            "Windows has disabled this switch or is still changing it"
        );
        thread::sleep(Duration::from_millis(80));
    }
}

/// Watches the tile after the single toggle request. Reading is harmless, so
/// losing focus is tolerated as long as the same verified flyout is visible.
/// `rejected` is the toggle call's error: a slow radio change can outlast the
/// call's timeout and still succeed, so the tile has the final say.
fn confirm_airplane(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    h: HWND,
    pid: u32,
    want: bool,
    rejected: Option<String>,
) -> Result<()> {
    let mut settle = Settle::new(want);
    let until = Instant::now() + AIRPLANE_CONFIRM;
    while Instant::now() < until {
        thread::sleep(Duration::from_millis(80));
        // Once the flyout is gone, an old reading says nothing about the result.
        if shell_pid(h) != Some(pid) {
            settle.last = None;
            break;
        }
        let state = exact_element(automation, root, Switch::Airplane.id(), pid)
            .ok()
            .flatten()
            .and_then(|item| read_state(&item).ok());
        if settle.observe(Instant::now(), state) {
            return Ok(());
        }
    }
    // A matching state that has not held long enough is not a confirmation.
    let last = settle.last.filter(|on| *on != want);
    anyhow::bail!(airplane_failure(want, last, rejected.as_deref()))
}

/// No actions on a generic shell window. At least one invariant Quick Settings
/// ID is required, and the target must have its own unique exact ID.
fn find_flyout(
    automation: &IUIAutomation,
    h: HWND,
    pid: u32,
    which: Switch,
) -> Result<(IUIAutomationElement, Option<IUIAutomationElement>)> {
    unsafe {
        let root = automation.ElementFromHandle(h)?;
        let target = exact_element(automation, &root, which.id(), pid)?;
        if target.is_some() {
            return Ok((root, target));
        }
        for marker in [
            "Microsoft.QuickAction.WiFi",
            "Microsoft.QuickAction.Bluetooth",
            "Microsoft.QuickAction.AirplaneMode",
            "Microsoft.QuickAction.BlueLightReduction",
        ] {
            if marker == which.id() {
                continue;
            }
            if exact_element(automation, &root, marker, pid)?.is_some() {
                return Ok((root, None));
            }
        }
        anyhow::bail!("The verified shell window is not an identifiable Quick Settings surface")
    }
}

fn toggle(automation: &IUIAutomation, which: Switch) -> (Result<bool>, Option<(Switch, bool)>) {
    let mut opened: Option<(HWND, u32)> = None;
    let mut other = None;
    let result = (|| -> Result<bool> {
        // Bound discovery, act once, and never retry an ambiguous Toggle call.
        let deadline = Instant::now() + Duration::from_secs(4);
        ensure!(
            modifiers_released(),
            "Release held keyboard modifiers and try again"
        );
        let prior = foreground();
        let already = shell_pid(prior).and_then(|pid| {
            find_flyout(automation, prior, pid, which)
                .ok()
                .map(|(root, target)| (prior, pid, root, target))
        });
        let (h, pid, root, target) = if let Some(existing) = already {
            existing
        } else {
            // There is no supported public system-wide Airplane mode setter
            // for this desktop app. Never synthesize Win+A for this action.
            ensure!(
                which != Switch::Airplane,
                "Airplane mode is unavailable without Windows Quick Settings. Use the settings arrow to change it manually."
            );
            ensure!(
                shell_pid(prior).is_none(),
                "Close the other Windows shell flyout first"
            );
            ensure!(
                foreground() == prior && modifiers_released(),
                "Focus changed before opening Quick Settings"
            );
            ensure!(
                super::shell::shortcut(&[0x5b, 0x41]),
                "Windows rejected Win+A"
            );
            let transition_grace = Instant::now() + Duration::from_millis(400);
            loop {
                ensure!(
                    Instant::now() < deadline,
                    "Windows did not expose this tile in Quick Settings"
                );
                thread::sleep(Duration::from_millis(80));
                let h = foreground();
                if h == prior {
                    if opened.is_some() {
                        anyhow::bail!("Quick Settings closed before the toggle");
                    }
                    continue;
                }
                let Some(pid) = shell_pid(h) else {
                    // Tolerate a momentary desktop/taskbar transition. Never
                    // invoke anything in a different foreground application.
                    if !h.0.is_null() && Instant::now() >= transition_grace {
                        anyhow::bail!("Focus changed before Quick Settings opened");
                    }
                    continue;
                };
                if let Ok((root, target)) = find_flyout(automation, h, pid, which) {
                    opened = Some((h, pid));
                    // Native tiles can populate asynchronously. Keep waiting
                    // only within the already-verified native Quick Settings.
                    if target.is_some() {
                        break (h, pid, root, target);
                    }
                }
            }
        };
        let mut target =
            target.context("The requested tile is missing from Windows Quick Settings")?;
        if which == Switch::Airplane {
            target = airplane_ready(automation, &root, h, pid, deadline)?;
        }
        unsafe {
            if target.CurrentIsOffscreen()?.as_bool() {
                // Scroll only this already-identified element into view, if its
                // standard accessibility provider supports it.
                ensure!(
                    still_foreground(h, pid) && Instant::now() < deadline,
                    "Quick Settings changed"
                );
                let scroll: IUIAutomationScrollItemPattern = target
                    .GetCurrentPatternAs(UIA_ScrollItemPatternId)
                    .context("The requested tile is outside the visible Quick Settings page")?;
                scroll.ScrollIntoView()?;
                target = exact_element(automation, &root, which.id(), pid)?
                    .context("The tile changed while scrolling")?;
            }
            ensure!(
                target.CurrentIsEnabled()?.as_bool() && !target.CurrentIsOffscreen()?.as_bool(),
                "Windows has disabled or hidden this switch"
            );
            let pattern: IUIAutomationTogglePattern = target
                .GetCurrentPatternAs(UIA_TogglePatternId)
                .context("Windows does not expose a supported toggle pattern for this tile")?;
            let before = match pattern.CurrentToggleState()? {
                state if state == ToggleState_On => true,
                state if state == ToggleState_Off => false,
                _ => anyhow::bail!("Current state of the Windows switch is unknown"),
            };
            ensure!(
                target.CurrentAutomationId()?.to_string() == which.id()
                    && target.CurrentProcessId()? as u32 == pid
                    && still_foreground(h, pid)
                    && modifiers_released()
                    && Instant::now() < deadline,
                "Quick Settings changed before the toggle"
            );
            // Exactly one request. No guessed states, fallback Invoke or blind click.
            let toggled = pattern.Toggle();
            if which == Switch::Airplane {
                let rejected = toggled.err().map(|e| e.to_string());
                confirm_airplane(automation, &root, h, pid, !before, rejected)?;
                // The other tile is optional. Do not change it.
                if still_foreground(h, pid) {
                    if let Ok(Some(item)) =
                        exact_element(automation, &root, which.other().id(), pid)
                    {
                        if let Ok(on) = read_state(&item) {
                            other = Some((which.other(), on));
                        }
                    }
                }
                return Ok(!before);
            }
            toggled.context("Windows rejected the toggle; state not confirmed")?;
            let confirmation = Instant::now() + Duration::from_millis(1300);
            loop {
                thread::sleep(Duration::from_millis(80));
                ensure!(
                    still_foreground(h, pid),
                    "Quick Settings closed before the state could be confirmed"
                );
                if let Ok(Some(new_item)) = exact_element(automation, &root, which.id(), pid) {
                    if read_state(&new_item).ok() == Some(!before) {
                        // The other tile is optional. Do not change it.
                        if Instant::now() + Duration::from_millis(500) < confirmation
                            && still_foreground(h, pid)
                        {
                            if let Ok(Some(item)) =
                                exact_element(automation, &root, which.other().id(), pid)
                            {
                                if let Ok(on) = read_state(&item) {
                                    other = Some((which.other(), on));
                                }
                            }
                        }
                        return Ok(!before);
                    }
                }
                ensure!(
                    Instant::now() < confirmation,
                    "Windows did not confirm the requested change"
                );
            }
        }
    })();

    // Dismiss only the flyout we opened, still verified and foreground. Do
    // not send Escape to another app or toggle Win+A a second time blindly.
    if let Some((h, pid)) = opened {
        if still_foreground(h, pid) && modifiers_released() {
            let _ = super::shell::shortcut(&[0x1b]);
        }
    }
    super::taskbar_visibility::nudge();
    (result, other)
}

pub fn spawn(ctx: Context) -> (mpsc::SyncSender<Switch>, mpsc::Receiver<Reply>) {
    let (tx, rx) = mpsc::sync_channel(2);
    let (reply, result) = mpsc::channel();
    thread::spawn(move || {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let mut automation: Option<IUIAutomation> = None;
        while let Ok(which) = rx.recv() {
            if automation.is_none() && initialized {
                let create = |class| unsafe {
                    CoCreateInstance::<_, IUIAutomation>(class, None, CLSCTX_INPROC_SERVER)
                        .and_then(|a| {
                            let a2: IUIAutomation2 = a.cast()?;
                            a2.SetConnectionTimeout(1000)?;
                            a2.SetTransactionTimeout(1500)?;
                            a2.SetAutoSetFocus(false)?;
                            Ok(a)
                        })
                };
                automation = create(&CUIAutomation8)
                    .or_else(|_| create(&CUIAutomation))
                    .map_err(|error| tracing::warn!(%error, "Windows UI Automation initialization failed"))
                    .ok();
            }
            let (outcome, other) = automation.as_ref().map_or_else(
                || {
                    (
                        Err(anyhow::anyhow!("Windows UI Automation is unavailable")),
                        None,
                    )
                },
                |a| toggle(a, which),
            );
            if outcome.is_err() {
                automation = None;
            }
            let state = outcome.map_err(|e| format!("Failed · {}: {e}", which.label()));
            if reply
                .send(Reply {
                    which,
                    result: state,
                    other,
                })
                .is_err()
            {
                break;
            }
            ctx.request_repaint();
        }
        drop(automation);
        if initialized {
            unsafe {
                CoUninitialize();
            }
        }
    });
    (tx, result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_system_hosts_are_allowed() {
        let win = r"C:\Windows";
        assert!(allowed_host(
            "ControlCenterWindow",
            r"C:\Windows\System32\ShellHost.exe",
            win
        ));
        assert!(allowed_host(
            "Windows.UI.Core.CoreWindow",
            r"C:\Windows\SystemApps\ShellExperienceHost_cw5n1h2txyewy\ShellExperienceHost.exe",
            win
        ));
        assert!(!allowed_host(
            "ControlCenterWindow",
            r"C:\Users\User\ShellHost.exe",
            win
        ));
        assert!(!allowed_host(
            "Notepad",
            r"C:\Windows\System32\ShellHost.exe",
            win
        ));
        assert_ne!(Switch::Airplane.id(), Switch::NightLight.id());
    }

    #[test]
    fn airplane_state_must_hold_before_it_counts() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut settle = Settle::new(true);
        assert!(!settle.observe(at(0), Some(true)));
        // Bouncing back, or becoming unreadable, restarts the hold.
        assert!(!settle.observe(at(300), Some(false)));
        assert!(!settle.observe(at(400), Some(true)));
        assert!(!settle.observe(at(900), None));
        assert!(!settle.observe(at(1000), Some(true)));
        assert!(!settle.observe(at(1500), Some(true)));
        assert!(settle.observe(at(1600), Some(true)));
    }

    #[test]
    fn airplane_failures_say_what_happened() {
        assert!(airplane_failure(true, Some(false), None).contains("kept it Off"));
        assert!(airplane_failure(false, Some(true), Some("timeout")).contains("still On"));
        assert!(airplane_failure(true, None, None).contains("could not be confirmed"));
    }
}
