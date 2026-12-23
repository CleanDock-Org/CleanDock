//! Per-user "start at sign-in" registration through Task Scheduler.
//!
//! The profile marker caches the enabled task for UI refreshes. Previous
//! startup task names are recognized for upgrades without re-enabling a disabled task.
//! Nothing here needs administrator rights.
use anyhow::{Context, Result};
use std::{
    env, fs, io,
    path::PathBuf,
    process::{Command, Output},
    sync::{Mutex, PoisonError},
};

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "DesktopUI";
const OLD_RUN_VALUE: &str = "CleanDock";

/// `is_enabled` is called from UI code, so the registry answer is cached.
static LEGACY: Mutex<Option<bool>> = Mutex::new(None);
/// Keeps migration and a user's change from running over each other.
static CHANGE: Mutex<()> = Mutex::new(());

fn system_tool(name: &str, args: &[&str]) -> Result<Output> {
    let root = env::var_os("SystemRoot").context("SystemRoot is not set")?;
    let mut command = Command::new(PathBuf::from(root).join("System32").join(name));
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
        .output()
        .with_context(|| format!("Could not run {name}"))
}

fn succeed(name: &str, args: &[&str]) -> Result<()> {
    let out = system_tool(name, args)?;
    anyhow::ensure!(
        out.status.success(),
        "{name} failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

fn user() -> Result<(String, String)> {
    let name = env::var("USERNAME").context("USERNAME is not set")?;
    let domain = env::var("USERDOMAIN").context("USERDOMAIN is not set")?;
    Ok((domain, name))
}

fn task_name() -> Result<String> {
    Ok(format!("DesktopUI Startup ({})", user()?.1))
}

fn old_task_name() -> Result<String> {
    Ok(format!("CleanDock Startup ({})", user()?.1))
}

fn marker() -> PathBuf {
    crate::settings::dir().join("startup-task.txt")
}

/// The task's definition, or `None` if it could not be queried.
fn task_xml(name: &str) -> Result<Option<String>> {
    let out = system_tool("schtasks.exe", &["/Query", "/TN", name, "/XML"])?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).replace('\0', "")))
}

fn remove_run_entries() -> Result<()> {
    for value in [RUN_VALUE, OLD_RUN_VALUE] {
        let out = system_tool("reg.exe", &["query", RUN_KEY, "/v", value])?;
        if out.status.success() {
            succeed("reg.exe", &["delete", RUN_KEY, "/v", value, "/f"])?;
        }
    }
    *LEGACY.lock().unwrap_or_else(PoisonError::into_inner) = Some(false);
    Ok(())
}

fn delete_task(name: &str) -> Result<()> {
    if task_xml(name)?.is_some() {
        succeed("schtasks.exe", &["/Delete", "/TN", name, "/F"])?;
    }
    Ok(())
}

fn task_enabled(xml: &str) -> bool {
    !xml.contains("<Enabled>false</Enabled>")
}

/// Query real scheduler state for the installer, not a possibly stale marker.
/// A registry-only entry has no verified enabled state and requires opt-in.
pub fn startup_preference() -> Result<bool> {
    for name in [task_name()?, old_task_name()?] {
        if let Some(xml) = task_xml(&name)? {
            return Ok(task_enabled(&xml));
        }
    }
    Ok(false)
}

fn remove_marker() -> Result<()> {
    match fs::remove_file(marker()) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn register(name: &str) -> Result<()> {
    let (domain, username) = user()?;
    let id = escape(&format!(r"{domain}\{username}"));
    let exe = env::current_exe()?;
    let exe = escape(exe.to_str().context("Program path is not valid Unicode")?);
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{id}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{id}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--startup</Arguments></Exec></Actions>
</Task>
"#
    );
    let bytes: Vec<u8> = std::iter::once(0xFEFF_u16)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::create_dir_all(crate::settings::dir())?;
    let file = crate::settings::dir().join(format!("startup-task-{}.xml", std::process::id()));
    // `create_new` never replaces an existing file.
    let mut handle = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)?;
    let written = io::Write::write_all(&mut handle, &bytes);
    drop(handle);
    let result = written.map_err(anyhow::Error::from).and_then(|()| {
        let path = file
            .to_str()
            .context("Settings path is not valid Unicode")?;
        succeed(
            "schtasks.exe",
            &["/Create", "/TN", name, "/XML", path, "/F"],
        )
    });
    let _ = fs::remove_file(&file);
    result
}

fn apply(enabled: bool) -> Result<()> {
    let name = task_name()?;
    let old = old_task_name()?;
    if enabled {
        let existed = task_xml(&name)?.is_some();
        register(&name)?;
        if let Err(error) = delete_task(&old).and_then(|_| remove_run_entries()) {
            if !existed {
                let _ = delete_task(&name);
            }
            return Err(error);
        }
        crate::settings::write_atomic(&marker(), name.as_bytes())?;
    } else {
        delete_task(&name)?;
        delete_task(&old)?;
        remove_run_entries()?;
        remove_marker()?;
    }
    Ok(())
}

pub fn set(enabled: bool) -> Result<()> {
    let _guard = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    apply(enabled)
}

pub fn is_enabled() -> bool {
    if marker().is_file() {
        return true;
    }
    // Scheduler queries run on the startup/installer worker, not the UI thread.
    (*LEGACY.lock().unwrap_or_else(PoisonError::into_inner)).unwrap_or(false)
}

/// Adopt an existing enabled task. Never re-enable a disabled/deleted task
/// or an old registry-only startup entry whose Windows approval is unknown.
pub fn migrate() -> Result<()> {
    let _guard = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    let name = task_name()?;
    let old = old_task_name()?;
    let current = task_xml(&name)?;
    let previous = task_xml(&old)?;
    if current.is_none() {
        if previous.as_deref().is_some_and(task_enabled) {
            return apply(true);
        }
        // If the scheduler is not answering, leave its registration/marker alone.
        if previous.is_none() && !system_tool("schtasks.exe", &["/Query"])?.status.success() {
            anyhow::bail!("Task Scheduler is unavailable.");
        }
    }
    if previous.is_some() {
        delete_task(&old)?;
    }
    remove_run_entries()?;
    if current.as_deref().is_some_and(task_enabled) {
        if !fs::read_to_string(marker()).is_ok_and(|text| text.trim() == name) {
            crate::settings::write_atomic(&marker(), name.as_bytes())?;
        }
        *LEGACY.lock().unwrap_or_else(PoisonError::into_inner) = Some(true);
    } else {
        remove_marker()?;
    }
    Ok(())
}
