//! Start immediately at interactive logon, without an elevated service or
//! replacing Explorer. Migrate the old per-user Run registration once.
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::Mutex,
};
use windows::{
    core::w,
    Win32::{Foundation::*, System::Registry::*},
};

const KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: windows::core::PCWSTR = w!("CleanDock");
static CHANGE: Mutex<()> = Mutex::new(());

fn marker() -> PathBuf {
    crate::settings::dir().join("startup-task.txt")
}

fn legacy_enabled() -> bool {
    unsafe {
        let mut size = 0u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        ) == ERROR_SUCCESS
            && size > 2
    }
}

pub fn is_enabled() -> bool {
    marker().is_file() || legacy_enabled()
}

fn remove_legacy() -> Result<()> {
    unsafe {
        let mut k = HKEY::default();
        let opened = RegOpenKeyExW(HKEY_CURRENT_USER, KEY, 0, KEY_SET_VALUE, &mut k);
        if opened == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        ensure!(
            opened == ERROR_SUCCESS,
            "Could not open Windows startup registry"
        );
        let deleted = RegDeleteValueW(k, NAME);
        let _ = RegCloseKey(k);
        ensure!(
            deleted == ERROR_SUCCESS || deleted == ERROR_FILE_NOT_FOUND,
            "Could not remove the old startup entry"
        );
    }
    Ok(())
}

fn system_command(name: &str) -> Result<Command> {
    let root = std::env::var_os("SystemRoot").context("Windows system directory unavailable")?;
    let mut cmd = Command::new(PathBuf::from(root).join("System32").join(name));
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    Ok(cmd)
}

fn sid() -> Result<String> {
    let out = system_command("whoami.exe")?
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    ensure!(
        out.status.success(),
        "Could not identify the current Windows user"
    );
    String::from_utf8_lossy(&out.stdout)
        .split('"')
        .find(|s| {
            s.starts_with("S-1-")
                && s[4..]
                    .split('-')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(str::to_owned)
        .context("Windows did not report a user SID")
}

fn task_name(sid: &str) -> String {
    format!("CleanDock-Logon-{sid}")
}

fn scheduler(args: &[&str]) -> Result<Output> {
    Ok(system_command("schtasks.exe")?.args(args).output()?)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn task_xml(sid: &str, exe: &Path) -> String {
    let command = xml_escape(&exe.to_string_lossy());
    let directory = xml_escape(&exe.parent().unwrap_or(exe).to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Start CleanDock when this user signs in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <StartWhenAvailable>true</StartWhenAvailable>
    <Enabled>true</Enabled>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="User"><Exec><Command>{command}</Command><Arguments>--startup</Arguments><WorkingDirectory>{directory}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

fn register() -> Result<()> {
    let sid = sid()?;
    let task = task_name(&sid);
    let mut exe = std::env::current_exe()?;
    // Running cargo run for development must not replace an installed
    // launch target with an executable from a disposable target folder.
    if exe.parent().and_then(Path::file_name).is_some_and(|name| {
        name.eq_ignore_ascii_case("debug") || name.eq_ignore_ascii_case("release")
    }) {
        if let Some(local) = dirs::data_local_dir() {
            let installed = local
                .join("Programs")
                .join("CleanDock")
                .join("cleandock.exe");
            if installed.is_file() {
                exe = installed;
            }
        }
    }
    let dir = crate::settings::dir();
    fs::create_dir_all(&dir)?;
    // UTF-16 with BOM is accepted by schtasks for non-ASCII Windows paths.
    let path = dir.join(format!("startup-{}.xml", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let result = (|| -> Result<()> {
        file.write_all(&[0xff, 0xfe])?;
        let bytes: Vec<u8> = task_xml(&sid, &exe)
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        file.write_all(&bytes)?;
        drop(file);
        let path = path.to_str().context("Invalid startup XML path")?;
        let out = scheduler(&["/Create", "/TN", &task, "/XML", path, "/F"])?;
        ensure!(
            out.status.success(),
            "Task Scheduler rejected registration: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        // Record the task only after Windows accepted it. Remove the old Run
        // entry last; a failed migration must not silently disable startup.
        if let Err(e) = fs::write(marker(), &task) {
            let _ = scheduler(&["/Delete", "/TN", &task, "/F"]);
            return Err(e.into());
        }
        remove_legacy()
    })();
    let _ = fs::remove_file(path);
    result
}

fn unregister() -> Result<()> {
    if marker().exists() {
        let task = task_name(&sid()?);
        let out = scheduler(&["/Delete", "/TN", &task, "/F"])?;
        if !out.status.success() {
            // A task manually removed outside CleanDock is already absent.
            // Do not clear the marker if the existing task cannot be removed.
            let query = scheduler(&["/Query", "/TN", &task])?;
            ensure!(
                !query.status.success(),
                "Windows could not remove the logon task"
            );
        }
        fs::remove_file(marker())?;
    }
    remove_legacy()
}

pub fn set(on: bool) -> Result<()> {
    let _guard = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        register()
    } else {
        unregister()
    }
}

/// Run migration off the UI thread. Fresh installations are registered by
/// setup; users upgrading through an older installer retain their Run entry
/// until the new task has been successfully created.
pub fn migrate() -> Result<()> {
    let _guard = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    if legacy_enabled() {
        register()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logon_task_is_interactive_and_battery_friendly() {
        let xml = task_xml("S-1-5-21-42", Path::new(r"C:\Apps & Tools\cleandock.exe"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<LogonTrigger>"));
        assert!(!xml.contains("<Delay>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("Apps &amp; Tools"));
        assert!(xml.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
    }
}
