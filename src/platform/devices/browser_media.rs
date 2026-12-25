//! Reads the title of the browser tab that is playing, and presses the browser's
//! own picture-in-picture button, both through Windows UI Automation.
//!
//! Only the browser's window frame is read. Page contents are never entered, and
//! nothing read here is logged, stored or sent anywhere.
use anyhow::{bail, ensure, Context, Result};
use std::{
    mem::size_of,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, BSTR, VARIANT},
    Win32::{
        Foundation::{BOOL, HWND, LPARAM},
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
};

const FRAME_CLASS: &str = "Chrome_WidgetWin_1";
const MEDIA_BUTTON: &str = "MediaToolbarButtonView";
/// Ids Chromium gives its enter and exit picture-in-picture buttons. They do not
/// change with the display language, unlike the labels.
const PIP_BUTTONS: [&str; 2] = ["view_10", "view_11"];
const POPUP_WAIT: Duration = Duration::from_millis(2500);
const MAX_NODES: usize = 1500;

struct ComGuard;
impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: only created after CoInitializeEx succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

fn automation() -> Result<IUIAutomation> {
    // SAFETY: COM is initialised on every thread that calls this.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }?;
    // A frozen browser must not hold up the caller.
    if let Ok(bounded) = automation.cast::<IUIAutomation2>() {
        unsafe {
            let _ = bounded.SetConnectionTimeout(600);
            let _ = bounded.SetTransactionTimeout(600);
        }
    }
    Ok(automation)
}

/// Visible browser frames of `exe`, front to back.
fn frames(exe: &str) -> Vec<(HWND, u32)> {
    unsafe extern "system" fn collect(h: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, alive for the whole enumeration.
        let list = &mut *(list.0 as *mut Vec<(HWND, u32)>);
        let mut class = [0u16; 64];
        let n = GetClassNameW(h, &mut class).max(0) as usize;
        if IsWindowVisible(h).as_bool() && String::from_utf16_lossy(&class[..n]) == FRAME_CLASS {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            list.push((h, pid));
        }
        true.into()
    }
    let mut list: Vec<(HWND, u32)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    list.retain(|(_, pid)| {
        // SAFETY: only queries the path of a running process.
        unsafe { super::winwatch::executable_path(*pid) }.is_some_and(|path| {
            path.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(exe))
        })
    });
    list
}

/// Visit the browser's own controls until `visit` returns a value. Web pages and
/// the insides of tabs and buttons are skipped.
fn search<T>(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    visit: &mut dyn FnMut(&IUIAutomationElement, UIA_CONTROLTYPE_ID) -> Option<T>,
) -> Option<T> {
    // SAFETY: plain calls on live COM objects; every failure ends that branch.
    unsafe {
        let walker = automation.ControlViewWalker().ok()?;
        let mut pending = vec![root.clone()];
        let mut seen = 0;
        while let Some(element) = pending.pop() {
            seen += 1;
            if seen > MAX_NODES {
                return None;
            }
            let Ok(kind) = element.CurrentControlType() else {
                continue;
            };
            if let Some(found) = visit(&element, kind) {
                return Some(found);
            }
            if [
                UIA_DocumentControlTypeId,
                UIA_TabItemControlTypeId,
                UIA_ButtonControlTypeId,
            ]
            .contains(&kind)
            {
                continue;
            }
            let mut child = walker.GetFirstChildElement(&element).ok();
            while let Some(c) = child {
                child = walker.GetNextSiblingElement(&c).ok();
                pending.push(c);
            }
        }
        None
    }
}

fn name(element: &IUIAutomationElement) -> String {
    unsafe { element.CurrentName() }
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Title of the tab playing `title`. The caller's thread must have COM ready.
pub fn tab_title(exe: &str, title: &str) -> Option<String> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let automation = automation().ok()?;
    frames(exe).into_iter().find_map(|(h, _)| {
        let root = unsafe { automation.ElementFromHandle(h) }.ok()?;
        search(&automation, &root, &mut |element, kind| {
            (kind == UIA_TabItemControlTypeId)
                .then(|| name(element))
                .filter(|tab| tab.contains(title))
        })
    })
}

/// Press a button in the browser's toolbar. The older accessibility interface is
/// used because browsers accept the newer one's request without acting on it.
fn press_toolbar(frame: HWND, label: &str) -> Result<()> {
    const ROLE_DOCUMENT: i32 = 15;
    const ROLE_BUTTON: i32 = 43;
    const ITSELF: i32 = 0;
    // SAFETY: the interface pointer is owned by the wrapper, and all other calls
    // only pass plain values to live COM objects.
    unsafe {
        let mut raw = std::ptr::null_mut();
        AccessibleObjectFromWindow(frame, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut raw)?;
        ensure!(!raw.is_null(), "the browser window has no controls");
        let mut pending = vec![IAccessible::from_raw(raw)];
        let mut seen = 0;
        while let Some(item) = pending.pop() {
            seen += 1;
            if seen > MAX_NODES {
                break;
            }
            let role = item
                .get_accRole(&VARIANT::from(ITSELF))
                .ok()
                .and_then(|role| i32::try_from(&role).ok());
            if role == Some(ROLE_DOCUMENT) {
                continue;
            }
            if role == Some(ROLE_BUTTON)
                && item
                    .get_accName(&VARIANT::from(ITSELF))
                    .is_ok_and(|name| name.to_string() == label)
            {
                item.accDoDefaultAction(&VARIANT::from(ITSELF))?;
                return Ok(());
            }
            for index in 1..=item.accChildCount().unwrap_or(0) {
                if let Ok(child) = item
                    .get_accChild(&VARIANT::from(index))
                    .and_then(|child| child.cast::<IAccessible>())
                {
                    pending.push(child);
                }
            }
        }
    }
    bail!("the browser's media button could not be pressed")
}

fn invoke(button: &IUIAutomationElement) -> Result<()> {
    // SAFETY: plain calls on a live automation element.
    unsafe {
        let pattern: IUIAutomationInvokePattern =
            button.GetCurrentPatternAs(UIA_InvokePatternId)?;
        pattern.Invoke()?;
    }
    Ok(())
}

/// The picture-in-picture button belonging to the item called `title`.
fn pip_button(
    automation: &IUIAutomation,
    popup: HWND,
    title: &str,
) -> Result<Option<IUIAutomationElement>> {
    unsafe {
        let root = automation.ElementFromHandle(popup)?;
        let walker = automation.ControlViewWalker()?;
        let named = automation
            .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(BSTR::from(title)))?;
        for id in PIP_BUTTONS {
            let condition = automation.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from(BSTR::from(id)),
            )?;
            let found = root.FindAll(TreeScope_Descendants, &condition)?;
            for i in 0..found.Length()? {
                let button = found.GetElement(i)?;
                // Several tabs can be listed; only accept the one shown in the dock.
                let mut item = walker.GetParentElement(&button).ok();
                while let Some(element) = item {
                    if element.CurrentControlType()? == UIA_ListItemControlTypeId {
                        if element.FindFirst(TreeScope_Descendants, &named).is_ok() {
                            return Ok(Some(button));
                        }
                        break;
                    }
                    item = walker.GetParentElement(&element).ok();
                }
            }
        }
        Ok(None)
    }
}

fn toggle_in(
    automation: &IUIAutomation,
    exe: &str,
    (frame, pid): (HWND, u32),
    title: &str,
) -> Result<bool> {
    let root = unsafe { automation.ElementFromHandle(frame) }?;
    let Some(label) = search(automation, &root, &mut |element, kind| {
        (kind == UIA_ButtonControlTypeId
            && unsafe { element.CurrentClassName() }.is_ok_and(|c| c.to_string() == MEDIA_BUTTON))
        .then(|| name(element))
    }) else {
        return Ok(false);
    };
    let before = frames(exe);
    // The popup may already be open, and pressing the toolbar would close it.
    let mut popup = None;
    let mut button = None;
    for &window in before.iter().filter(|w| w.1 == pid && w.0 != frame) {
        button = pip_button(automation, window.0, title).ok().flatten();
        if button.is_some() {
            popup = Some(window);
            break;
        }
    }
    if button.is_none() {
        press_toolbar(frame, &label)?;
    }
    let deadline = Instant::now() + POPUP_WAIT;
    while Instant::now() < deadline && button.is_none() {
        thread::sleep(Duration::from_millis(40));
        popup = frames(exe)
            .into_iter()
            .find(|w| w.1 == pid && !before.contains(w));
        if let Some((h, _)) = popup {
            // The list fills in shortly after the popup appears.
            button = pip_button(automation, h, title).ok().flatten();
        }
    }
    let result = match &button {
        Some(button) => invoke(button).map(|()| true),
        None => Ok(false),
    };
    if let Some(window) = popup {
        thread::sleep(Duration::from_millis(150));
        if frames(exe).contains(&window) {
            let _ = press_toolbar(frame, &label);
        }
    }
    result
}

/// The app being used. Clicking the dock can put the dock itself in front, and
/// then this is the app window directly beneath it.
fn window_in_use() -> Option<HWND> {
    // SAFETY: read-only queries; a window that closes meanwhile just fails them.
    unsafe {
        let ours = |h: HWND| {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            pid == std::process::id()
        };
        let front = GetForegroundWindow();
        if !front.0.is_null() && !ours(front) {
            return Some(front);
        }
        let overlay = (WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0;
        let mut next = GetTopWindow(None).ok();
        while let Some(h) = next {
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut _,
                size_of::<u32>() as u32,
            );
            if IsWindowVisible(h).as_bool()
                && !IsIconic(h).as_bool()
                && cloaked == 0
                && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & overlay == 0
                && GetWindowTextLengthW(h) > 0
                && !ours(h)
            {
                return Some(h);
            }
            next = GetWindow(h, GW_HWNDNEXT).ok();
        }
        None
    }
}

/// Move the video called `title` into the browser's floating picture-in-picture
/// window, or back into its tab. Blocks, so call it on its own thread.
pub fn toggle_picture_in_picture(exe: &str, title: &str) -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .context("COM is unavailable")?;
    let _com = ComGuard;
    let automation = automation()?;
    let previous = window_in_use();
    let mut result = Ok(false);
    for frame in frames(exe) {
        result = toggle_in(&automation, exe, frame, title);
        if matches!(result, Ok(true)) {
            break;
        }
    }
    // The browser's popup takes the focus; give it back to what was in use.
    if let Some(previous) = previous {
        // SAFETY: a stale handle only makes these calls fail.
        unsafe {
            if GetForegroundWindow() != previous && !SetForegroundWindow(previous).as_bool() {
                tracing::debug!("Windows kept the focus where it was after picture-in-picture");
            }
        }
    }
    if !result? {
        bail!("the browser offers no picture-in-picture for this");
    }
    Ok(())
}
