//! Explicit opt-in Windows Quick Settings toggles. Use the accessibility
//! provider rather than writing private CloudStore/RadioManagement values.
//! The native flyout may briefly appear; no automatic keystrokes beyond
//! opening it, and no elevation. Unsupported/localized controls fail closed.
use eframe::egui::Context;
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Airplane,
    NightLight,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Switches {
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
pub type Reply = (Switch, Result<bool, String>);

// UIA's .NET Framework binding ships with Windows PowerShell. The script
// only searches the actual foreground Windows shell window, and only acts
// on one exact, enabled TogglePattern. Never blindly click screen positions.
const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CDWindow {
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@
$name = 'CD_CONTROL_NAME'
$expected = @('ShellExperienceHost','ShellHost','explorer')
for ($i = 0; $i -lt 12; $i++) {
    Start-Sleep -Milliseconds 150
    $hwnd = [CDWindow]::GetForegroundWindow()
    if ($hwnd -eq [IntPtr]::Zero) { continue }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    if (!$root) { continue }
    $process = Get-Process -Id $root.Current.ProcessId -ErrorAction SilentlyContinue
    if (!$process -or $expected -notcontains $process.ProcessName) { continue }
    # Menu hosts change with Windows builds. Match only the actual foreground
    # shell host and the exact accessible name, not arbitrary desktop windows.
    if ($root.Current.ClassName -eq 'CabinetWClass' -or $root.Current.ClassName -eq 'Progman') { continue }
    if (!$process.Path -or !$process.Path.StartsWith($env:SystemRoot + "\", [StringComparison]::OrdinalIgnoreCase)) { continue }
    $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $name, [System.Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    $controls = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
    foreach ($element in $controls) {
        if (!$element.Current.IsEnabled -or $element.Current.IsOffscreen) { continue }
        $pattern = $null
        if (!$element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) { continue }
        if ([CDWindow]::GetForegroundWindow() -ne $hwnd) { throw 'Quick Settings lost focus' }
        $before = $pattern.Current.ToggleState
        if ($before -eq [System.Windows.Automation.ToggleState]::Indeterminate) { continue }
        $pattern.Toggle()
        for ($j = 0; $j -lt 12; $j++) {
            Start-Sleep -Milliseconds 150
            $after = $pattern.Current.ToggleState
            if ($after -ne $before -and $after -ne [System.Windows.Automation.ToggleState]::Indeterminate) {
                if ($after -eq [System.Windows.Automation.ToggleState]::On) { 'On' } else { 'Off' }
                exit 0
            }
        }
        throw 'Windows did not confirm the changed state'
    }
}
throw 'The Windows Quick Settings toggle was not exposed'
"#;

fn toggle(which: Switch) -> Result<bool, String> {
    let title = match which {
        Switch::Airplane => "Airplane mode",
        Switch::NightLight => "Night light",
    };
    if !super::shell::shortcut(&[0x5b, 0x41]) {
        return Err(format!(
            "Could not open Windows Quick Settings for {title}."
        ));
    }
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = Command::new(exe)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &SCRIPT.replace("CD_CONTROL_NAME", title),
        ])
        .creation_flags(0x08000000)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not access {title}: {e}"))?;
    let start = Instant::now();
    // Some accessibility providers can hang. Never lock the dock controls
    // indefinitely or start another native toggle while this is in flight.
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(12) => {
                std::thread::sleep(Duration::from_millis(80));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{title} timed out. Use Windows Quick Settings."));
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Could not confirm {title}: {e}"))?;
    if output.status.success() {
        match String::from_utf8_lossy(&output.stdout).trim() {
            "On" => return Ok(true),
            "Off" => return Ok(false),
            _ => {}
        }
    }
    Err(format!("{title} could not be toggled automatically. Use the native Quick Settings tile or right-click the CleanDock tile for Windows settings."))
}

pub fn spawn(ctx: Context) -> (mpsc::Sender<Switch>, mpsc::Receiver<Reply>) {
    let (tx, rx) = mpsc::channel();
    let (reply, result) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(which) = rx.recv() {
            let state = toggle(which);
            if reply.send((which, state)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, result)
}
