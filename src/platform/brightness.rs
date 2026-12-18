//! Brightness for built-in displays exposing Windows' WMI monitor provider.
//! Runs only on demand, on its own worker, without elevation or user-supplied script text.
use crate::bus::Event;
use std::{
    os::windows::process::CommandExt, path::PathBuf, process::Command, sync::mpsc, time::Duration,
};
use tokio::sync::broadcast::Sender;

pub enum BrightnessCmd {
    Refresh,
    Set(u8),
}

fn powershell(script: &str) -> anyhow::Result<String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let result = Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()?;
    anyhow::ensure!(
        result.status.success(),
        "Display brightness provider unavailable"
    );
    Ok(String::from_utf8_lossy(&result.stdout).trim().into())
}

fn read() -> Option<u8> {
    powershell("$ErrorActionPreference='Stop'; Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness | Where-Object Active | Select-Object -First 1 -ExpandProperty CurrentBrightness")
        .ok()?.parse::<u8>().ok().filter(|n| *n <= 100)
}

fn set(n: u8) -> anyhow::Result<()> {
    let n = n.min(100);
    powershell(&format!("$ErrorActionPreference='Stop'; $monitor=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | Where-Object Active | Select-Object -First 1; if (!$monitor) {{ throw 'No supported display' }}; $r=Invoke-CimMethod -InputObject $monitor -MethodName WmiSetBrightness -Arguments @{{Timeout=[uint32]0;Brightness=[byte]{n}}}; if ($r.ReturnValue -ne 0) {{ throw 'Brightness rejected' }}"))?;
    Ok(())
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<BrightnessCmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(mut cmd) = rx.recv() {
            // Coalesce slider updates so dragging does not spawn dozens of processes.
            if matches!(cmd, BrightnessCmd::Set(_)) {
                while let Ok(next) = rx.recv_timeout(Duration::from_millis(160)) {
                    if matches!(next, BrightnessCmd::Set(_)) {
                        cmd = next;
                    }
                }
            }
            if let BrightnessCmd::Set(n) = cmd {
                if let Err(e) = set(n) {
                    let _ = bus.send(Event::Notice(e.to_string()));
                }
            }
            let _ = bus.send(Event::Brightness(read()));
        }
    });
    tx
}
