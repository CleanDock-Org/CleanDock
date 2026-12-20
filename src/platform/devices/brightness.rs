//! Brightness worker. Prefer hardware DDC/CI on the selected physical
//! display, then the Windows WMI provider on a single-display system.
//! Never simulate brightness with an overlay or touch the wrong monitor.
use crate::bus::Event;
use std::{
    ffi::c_void, os::windows::process::CommandExt, path::PathBuf, process::Command, sync::mpsc,
    time::Duration,
};
use tokio::sync::broadcast::Sender;
use windows::Win32::Graphics::Gdi::HMONITOR;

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
fn ddc(monitor: HMONITOR, set: Option<u8>) -> Option<u8> {
    let handles = Physical::open(monitor)?;
    // Mirrored/cloned displays may share a logical monitor. Use the first
    // device that specifically advertises real brightness capability.
    for handle in &handles.0 {
        let mut caps = 0;
        let mut temps = 0;
        if unsafe { GetMonitorCapabilities(handle.handle, &mut caps, &mut temps) } == 0
            || caps & MC_CAPS_BRIGHTNESS == 0
        {
            continue;
        }
        let (mut min, mut current, mut max) = (0, 0, 0);
        if unsafe { GetMonitorBrightness(handle.handle, &mut min, &mut current, &mut max) } == 0
            || max <= min
        {
            continue;
        }
        if let Some(value) = set {
            if unsafe { SetMonitorBrightness(handle.handle, raw(min, max, value)) } == 0 {
                return None;
            }
            if unsafe { GetMonitorBrightness(handle.handle, &mut min, &mut current, &mut max) } == 0
            {
                return None;
            }
        }
        return percent(min, current, max);
    }
    None
}
fn powershell(script: &str) -> anyhow::Result<String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let result = Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x08000000)
        .output()?;
    anyhow::ensure!(
        result.status.success(),
        "Windows WMI brightness unavailable"
    );
    Ok(String::from_utf8_lossy(&result.stdout).trim().into())
}
fn wmi_read() -> Option<u8> {
    powershell("$ErrorActionPreference='Stop'; Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness | Where-Object Active | Select-Object -First 1 -ExpandProperty CurrentBrightness")
        .ok()?.parse::<u8>().ok().filter(|n| *n <= 100)
}
fn wmi_set(n: u8) -> anyhow::Result<()> {
    let n = n.min(100);
    powershell(&format!("$ErrorActionPreference='Stop'; $monitor=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | Where-Object Active | Select-Object -First 1; if (!$monitor) {{ throw 'No supported display' }}; $r=Invoke-CimMethod -InputObject $monitor -MethodName WmiSetBrightness -Arguments @{{Timeout=[uint32]0;Brightness=[byte]{n}}}; if ($r.ReturnValue -ne 0) {{ throw 'Brightness rejected' }}"))?;
    Ok(())
}

fn operate(index: usize, value: Option<u8>) -> Option<u8> {
    let monitors = super::monitors::list();
    let monitor = monitors.get(index)?;
    // WMI typically controls embedded panels, not external displays.
    // On multiple monitors never apply an unqualified WMI change.
    if monitors.len() == 1 {
        if value.is_none() {
            if let Some(n) = wmi_read() {
                return Some(n);
            }
        } else if let Some(n) = value {
            // Verify the provider exists before attempting a WMI write.
            if wmi_read().is_some() && wmi_set(n).is_ok() {
                return wmi_read();
            }
        }
    }
    ddc(monitor.handle, value)
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<BrightnessCmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut deferred = None;
        while let Some(mut cmd) = deferred.take().or_else(|| rx.recv().ok()) {
            // Merge rapid slider changes but don't lose requests for a
            // different monitor or a deliberate refresh.
            if let BrightnessCmd::Set(index, _) = cmd {
                while let Ok(next) = rx.recv_timeout(Duration::from_millis(100)) {
                    match next {
                        BrightnessCmd::Set(other, _) if index == other => cmd = next,
                        other => {
                            deferred = Some(other);
                            break;
                        }
                    }
                }
            }
            let (index, value) = match cmd {
                BrightnessCmd::Refresh(index) => (index, None),
                BrightnessCmd::Set(index, n) => (index, Some(n)),
            };
            let level = operate(index, value);
            if value.is_some() && level.is_none() {
                let _ = bus.send(Event::Notice("This display did not accept brightness control. Enable DDC/CI in its monitor menu if supported.".into()));
            }
            let _ = bus.send(Event::Brightness(index, level));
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
}
