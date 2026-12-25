//! Brightness worker. Prefer hardware DDC/CI on the selected physical
//! display, then the Windows WMI provider on a single-display system.
//! All slow work (I2C, PowerShell) runs on one dedicated thread.
//! Never simulate brightness with an overlay or touch the wrong monitor.
use crate::bus::Event;
use std::{
    ffi::c_void,
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::Win32::Graphics::Gdi::HMONITOR;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrightnessCmd {
    Refresh(usize),
    Set(usize, u8),
}

// Documented Monitor Configuration API. Use the system import library
// directly so there is no extra Cargo dependency or lockfile change.
#[repr(C)]
struct PhysicalMonitor {
    handle: *mut c_void,
    description: [u16; 128],
}

#[link(name = "Dxva2")]
extern "system" {
    fn GetNumberOfPhysicalMonitorsFromHMONITOR(monitor: *mut c_void, count: *mut u32) -> i32;
    fn GetPhysicalMonitorsFromHMONITOR(
        monitor: *mut c_void,
        count: u32,
        monitors: *mut PhysicalMonitor,
    ) -> i32;
    fn DestroyPhysicalMonitors(count: u32, monitors: *mut PhysicalMonitor) -> i32;
    fn GetMonitorCapabilities(
        monitor: *mut c_void,
        capabilities: *mut u32,
        color_temperatures: *mut u32,
    ) -> i32;
    fn GetMonitorBrightness(
        monitor: *mut c_void,
        minimum: *mut u32,
        current: *mut u32,
        maximum: *mut u32,
    ) -> i32;
    fn SetMonitorBrightness(monitor: *mut c_void, brightness: u32) -> i32;
}
const MC_CAPS_BRIGHTNESS: u32 = 0x2;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// DDC/CI runs over I2C and many monitors drop the occasional request.
const DDC_ATTEMPTS: u32 = 3;
const DDC_PAUSE: Duration = Duration::from_millis(50);
/// A wedged WMI service must not stall the worker forever.
const POWERSHELL_TIMEOUT: Duration = Duration::from_secs(8);
/// Slider coalescing: apply after a quiet gap, but never hold a change longer
/// than the maximum, so the panel keeps following a continuous drag.
const SETTLE: Duration = Duration::from_millis(60);
const MAX_HOLD: Duration = Duration::from_millis(200);

struct Physical(Vec<PhysicalMonitor>);
impl Physical {
    fn open(monitor: HMONITOR) -> Option<Self> {
        let mut count = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor.0, &mut count) } == 0
            || !(1..=32).contains(&count)
        {
            return None;
        }
        let mut handles = (0..count)
            .map(|_| PhysicalMonitor {
                handle: std::ptr::null_mut(),
                description: [0; 128],
            })
            .collect::<Vec<_>>();
        if unsafe { GetPhysicalMonitorsFromHMONITOR(monitor.0, count, handles.as_mut_ptr()) } == 0 {
            return None;
        }
        Some(Self(handles))
    }
}
impl Drop for Physical {
    fn drop(&mut self) {
        unsafe {
            DestroyPhysicalMonitors(self.0.len() as u32, self.0.as_mut_ptr());
        }
    }
}
fn percent(min: u32, current: u32, max: u32) -> Option<u8> {
    if max <= min {
        return None;
    }
    let value = current.clamp(min, max) - min;
    Some(((u64::from(value) * 100 + u64::from(max - min) / 2) / u64::from(max - min)) as u8)
}
fn raw(min: u32, max: u32, value: u8) -> u32 {
    min + ((u64::from(max.saturating_sub(min)) * u64::from(value.min(100)) + 50) / 100) as u32
}
fn retry<T>(attempts: u32, mut op: impl FnMut() -> Option<T>) -> Option<T> {
    for attempt in 0..attempts {
        if attempt > 0 {
            thread::sleep(DDC_PAUSE);
        }
        if let Some(value) = op() {
            return Some(value);
        }
    }
    None
}

/// Returns (minimum, current, maximum) for a usable brightness range.
fn ddc_range(handle: *mut c_void) -> Option<(u32, u32, u32)> {
    retry(DDC_ATTEMPTS, || {
        let (mut min, mut current, mut max) = (0, 0, 0);
        let ok = unsafe { GetMonitorBrightness(handle, &mut min, &mut current, &mut max) };
        (ok != 0 && max > min).then_some((min, current, max))
    })
}

fn supports_brightness(handle: *mut c_void) -> bool {
    retry(2, || {
        let (mut caps, mut temps) = (0, 0);
        let ok = unsafe { GetMonitorCapabilities(handle, &mut caps, &mut temps) };
        (ok != 0).then_some(caps)
    })
    .is_some_and(|caps| caps & MC_CAPS_BRIGHTNESS != 0)
}

fn ddc(monitor: HMONITOR, set: Option<u8>) -> Option<u8> {
    let handles = Physical::open(monitor)?;
    // Mirrored/cloned displays may share a logical monitor. Use the first
    // device that specifically advertises real brightness capability.
    for physical in &handles.0 {
        let handle = physical.handle;
        if !supports_brightness(handle) {
            continue;
        }
        let Some((min, current, max)) = ddc_range(handle) else {
            continue;
        };
        let Some(value) = set else {
            return percent(min, current, max);
        };
        let target = raw(min, max, value);
        retry(DDC_ATTEMPTS, || {
            (unsafe { SetMonitorBrightness(handle, target) } != 0).then_some(())
        })?;
        // Monitors often need a moment before they answer again. If the
        // write was accepted but the read-back fails, report what was
        // written instead of claiming the change was refused.
        thread::sleep(DDC_PAUSE);
        return match ddc_range(handle) {
            Some((min, current, max)) => percent(min, current, max),
            None => percent(min, target, max),
        };
    }
    None
}

fn powershell(script: &str) -> anyhow::Result<String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + POWERSHELL_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Windows WMI brightness timed out");
        }
        thread::sleep(Duration::from_millis(20));
    };
    anyhow::ensure!(status.success(), "Windows WMI brightness unavailable");
    // The scripts print one short number, so the pipe cannot fill while we wait.
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_string(&mut output)?;
    }
    Ok(output.trim().into())
}

/// Selects the one active internal panel. Refuses to guess if there are more.
const WMI_PANEL: &str = "$ErrorActionPreference='Stop'; \
    $p=@(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness | Where-Object Active); \
    if ($p.Count -ne 1) { throw 'No single supported display' }; ";

fn parse_level(output: &str) -> Option<u8> {
    output.trim().parse::<u8>().ok().filter(|n| *n <= 100)
}

fn wmi_read() -> Option<u8> {
    let script = format!("{WMI_PANEL}$p[0].CurrentBrightness");
    parse_level(&powershell(&script).ok()?)
}

/// Writes and reads back in a single PowerShell process.
fn wmi_set(n: u8) -> Option<u8> {
    let n = n.min(100);
    let script = format!(
        "{WMI_PANEL}\
        $m=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | Where-Object InstanceName -eq $p[0].InstanceName; \
        if (!$m) {{ throw 'No supported display' }}; \
        $r=Invoke-CimMethod -InputObject $m -MethodName WmiSetBrightness -Arguments @{{Timeout=[uint32]0;Brightness=[byte]{n}}}; \
        if ($r.ReturnValue) {{ throw 'Brightness rejected' }}; \
        (Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness | Where-Object InstanceName -eq $p[0].InstanceName).CurrentBrightness"
    );
    parse_level(&powershell(&script).ok()?)
}

/// Result of one command: the level to show, and whether a write succeeded.
struct Outcome {
    level: Option<u8>,
    rejected: bool,
}

fn operate(index: usize, value: Option<u8>) -> Outcome {
    let monitors = super::monitors::list();
    let Some(monitor) = monitors.get(index) else {
        return Outcome {
            level: None,
            rejected: value.is_some(),
        };
    };
    // WMI typically controls embedded panels, not external displays.
    // On multiple monitors never apply an unqualified WMI change.
    let single = monitors.len() == 1;
    let apply = |set: Option<u8>| {
        ddc(monitor.handle, set).or_else(|| match set {
            _ if !single => None,
            Some(n) => wmi_set(n),
            None => wmi_read(),
        })
    };
    match value {
        None => Outcome {
            level: apply(None),
            rejected: false,
        },
        Some(n) => match apply(Some(n)) {
            Some(level) => Outcome {
                level: Some(level),
                rejected: false,
            },
            // Report the real level so the slider snaps back to the truth.
            None => Outcome {
                level: apply(None),
                rejected: true,
            },
        },
    }
}

/// Folds queued commands into `cmd`. Returns the command to run now and, if a
/// different one arrived, the command to run next.
fn coalesce(
    mut cmd: BrightnessCmd,
    rx: &mpsc::Receiver<BrightnessCmd>,
) -> (BrightnessCmd, Option<BrightnessCmd>) {
    use BrightnessCmd::{Refresh, Set};
    let deadline = Instant::now() + MAX_HOLD;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        // Refreshes are not delayed; only duplicates already queued are merged.
        let wait = match cmd {
            Set(..) => SETTLE.min(left),
            Refresh(_) => Duration::ZERO,
        };
        let Ok(next) = rx.recv_timeout(wait) else {
            return (cmd, None);
        };
        match (cmd, next) {
            (Set(a, _), Set(b, _)) if a == b => cmd = next,
            (Refresh(a), Refresh(b)) if a == b => {}
            _ => return (cmd, Some(next)),
        }
        if left.is_zero() {
            return (cmd, None);
        }
    }
}

pub fn spawn(bus: Sender<Event>) -> mpsc::SyncSender<BrightnessCmd> {
    let (tx, rx) = mpsc::sync_channel(16);
    thread::spawn(move || {
        let mut deferred = None;
        while let Some(first) = deferred.take().or_else(|| rx.recv().ok()) {
            let (cmd, next) = coalesce(first, &rx);
            deferred = next;
            let (index, value) = match cmd {
                BrightnessCmd::Refresh(index) => (index, None),
                BrightnessCmd::Set(index, n) => (index, Some(n.min(100))),
            };
            let outcome = operate(index, value);
            if outcome.rejected {
                let _ = bus.send(Event::Notice("This display did not accept brightness control. Enable DDC/CI in its monitor menu if supported.".into()));
            }
            let _ = bus.send(Event::Brightness(index, outcome.level));
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_range_converts_without_overflow() {
        assert_eq!(percent(10, 60, 110), Some(50));
        assert_eq!(raw(10, 110, 50), 60);
        assert_eq!(percent(1, 1, 1), None);
        assert_eq!(raw(0, u32::MAX, 100), u32::MAX);
    }
    #[test]
    fn queued_slider_changes_collapse_to_the_latest() {
        use BrightnessCmd::{Refresh, Set};
        let (tx, rx) = mpsc::channel();
        for cmd in [Set(0, 20), Set(0, 30), Set(1, 40)] {
            tx.send(cmd).unwrap();
        }
        assert_eq!(coalesce(Set(0, 10), &rx), (Set(0, 30), Some(Set(1, 40))));
        tx.send(Refresh(0)).unwrap();
        tx.send(Refresh(0)).unwrap();
        assert_eq!(coalesce(Refresh(0), &rx), (Refresh(0), None));
    }
    #[test]
    fn continuous_drag_is_not_starved() {
        let (tx, rx) = mpsc::channel();
        let sender = thread::spawn(move || {
            for n in 0..100 {
                if tx.send(BrightnessCmd::Set(0, n)).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let (cmd, _) = coalesce(BrightnessCmd::Set(0, 0), &rx);
        assert!(matches!(cmd, BrightnessCmd::Set(0, n) if n < 99));
        drop(rx);
        sender.join().unwrap();
    }
    #[test]
    fn only_valid_percentages_parse() {
        assert_eq!(parse_level(" 75\r\n"), Some(75));
        assert_eq!(parse_level("101"), None);
        assert_eq!(parse_level(""), None);
    }
}
