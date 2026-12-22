//! Start immediately at interactive logon, without an elevated service or
//! replacing Explorer.
//!
//! CleanDock registers a per-user Task Scheduler logon/unlock task (least privilege,
//! interactive token). The old per-user `Run` registry entry is migrated once.
//!
//! State model
//! -----------
//! * `startup-task.txt` in the settings directory is the fast, UI-thread-safe
//!   record that startup is enabled. Line 1 is the task name, line 2 is the
//!   executable the task launches. Line 3 identifies the task revision. Older markers remain readable.
//! * [`migrate`] runs off the UI thread at launch and *reconciles* that record
//!   with reality: it upgrades legacy `Run` entries, and repairs the task if it
//!   was deleted behind our back or points at a moved/removed executable.
//!
//! Nothing here parses localized `schtasks` text; only exit codes are trusted.
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant, SystemTime},
};
use windows::{
    core::w,
    Win32::{Foundation::*, System::Registry::*},
};

/// Argument the scheduled task passes so the app knows it was auto-started.
pub const STARTUP_ARG: &str = "--startup";

const KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: windows::core::PCWSTR = w!("CleanDock");

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Task Scheduler normally answers in well under a second; never hang a
/// settings toggle or the launch path on a wedged service.
const TOOL_TIMEOUT: Duration = Duration::from_secs(20);
const TASK_REVISION: &str = "2";
/// Temp XML files older than this are leftovers from a crashed registration.
const STALE_XML_AGE: Duration = Duration::from_secs(600);

static CHANGE: Mutex<()> = Mutex::new(());
static SID: OnceLock<String> = OnceLock::new();

fn lock() -> MutexGuard<'static, ()> {
    CHANGE.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// Marker file
// ---------------------------------------------------------------------------

fn marker() -> PathBuf {
    crate::settings::dir().join("startup-task.txt")
}

#[derive(Debug, PartialEq, Eq)]
struct Marker {
    task: String,
    /// `None` for markers written by older builds.
    exe: Option<PathBuf>,
    current_revision: bool,
}

fn format_marker(task: &str, exe: &Path) -> String {
    format!("{task}\n{}\n{TASK_REVISION}\n", exe.display())
}

fn parse_marker(text: &str) -> Option<Marker> {
    let mut lines = text.lines().map(str::trim);
    let task = lines
        .next()
        .filter(|s| s.strip_prefix("CleanDock-Logon-").is_some_and(is_valid_sid))?
        .to_owned();
    let exe = lines.next().filter(|s| !s.is_empty()).map(PathBuf::from);
    let current_revision = lines.next() == Some(TASK_REVISION);
    Some(Marker {
        task,
        exe,
        current_revision,
    })
}

fn read_marker() -> Option<Marker> {
    parse_marker(&crate::protected_storage::read_text(&marker(), 64 * 1024).ok()?)
}

/// Write via a sibling temp file and rename so a crash or power loss can never
/// leave a truncated marker that reads as "enabled, task unknown".
fn write_marker(task: &str, exe: &Path) -> io::Result<()> {
    crate::protected_storage::write_atomic(&marker(), format_marker(task, exe).as_bytes())
}

fn remove_marker() -> io::Result<()> {
    match crate::protected_storage::remove_file(&marker()) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Legacy HKCU\...\Run entry
// ---------------------------------------------------------------------------

/// Registry handle that always closes, including on early returns.
struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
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
        let key = RegKey(k);
        let deleted = RegDeleteValueW(key.0, NAME);
        ensure!(
            deleted == ERROR_SUCCESS || deleted == ERROR_FILE_NOT_FOUND,
            "Could not remove the old startup entry"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Running system tools
// ---------------------------------------------------------------------------

fn system_command(name: &str) -> Result<Command> {
    let root = std::env::var_os("SystemRoot").context("Windows system directory unavailable")?;
    let mut cmd = Command::new(PathBuf::from(root).join("System32").join(name));
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(cmd)
}

/// Run to completion, killing the process if it exceeds [`TOOL_TIMEOUT`].
/// Output of these tools is tiny, so polling `try_wait` cannot deadlock on a
/// full pipe.
fn run(cmd: &mut Command) -> Result<Output> {
    let mut child = cmd.spawn().context("Could not start a Windows tool")?;
    let deadline = Instant::now() + TOOL_TIMEOUT;
    loop {
        if child.try_wait()?.is_some() {
            return Ok(child.wait_with_output()?);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("A Windows tool did not respond in time");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn scheduler(args: &[&str]) -> Result<Output> {
    let mut cmd = system_command("schtasks.exe")?;
    cmd.args(args);
    run(&mut cmd)
}

/// Short, non-localized-dependent description of a failed tool run.
fn describe(out: &Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    if !err.is_empty() {
        return err.to_owned();
    }
    match out.status.code() {
        Some(code) => format!("exit code {code}"),
        None => "terminated".to_owned(),
    }
}

fn scheduler_ok(args: &[&str], what: &str) -> Result<()> {
    let out = scheduler(args)?;
    ensure!(out.status.success(), "{what}: {}", describe(&out));
    Ok(())
}

fn task_exists(task: &str) -> Result<bool> {
    Ok(scheduler(&["/Query", "/TN", task])?.status.success())
}

// ---------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------

fn is_valid_sid(s: &str) -> bool {
    s.starts_with("S-1-")
        && s[4..]
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Pull the SID out of `whoami /user /fo csv /nh` output.
fn parse_sid(stdout: &str) -> Option<String> {
    stdout
        .split('"')
        .find(|s| is_valid_sid(s))
        .map(str::to_owned)
}

/// The current user's SID, resolved once per process.
fn sid() -> Result<String> {
    if let Some(sid) = SID.get() {
        return Ok(sid.clone());
    }
    let mut cmd = system_command("whoami.exe")?;
    cmd.args(["/user", "/fo", "csv", "/nh"]);
    let out = run(&mut cmd)?;
    ensure!(
        out.status.success(),
        "Could not identify the current Windows user"
    );
    let found = parse_sid(&String::from_utf8_lossy(&out.stdout))
        .context("Windows did not report a user SID")?;
    Ok(SID.get_or_init(|| found).clone())
}

fn task_name(sid: &str) -> String {
    format!("CleanDock-Logon-{sid}")
}

// ---------------------------------------------------------------------------
// Launch target
// ---------------------------------------------------------------------------

/// `target\debug\x.exe`, `target\x86_64-pc-windows-msvc\release\x.exe`, ...
fn is_cargo_output(exe: &Path) -> bool {
    let in_profile_dir = exe
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n.eq_ignore_ascii_case("debug") || n.eq_ignore_ascii_case("release"));
    in_profile_dir
        && exe
            .ancestors()
            .skip(2)
            .filter_map(Path::file_name)
            .any(|n| n.eq_ignore_ascii_case("target"))
}

/// Drop the `\\?\` prefix some APIs add; Task Scheduler and humans prefer the
/// plain form. UNC verbatim paths are left alone.
fn plain_path(path: PathBuf) -> PathBuf {
    let stripped = path
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .filter(|rest| !rest.starts_with(r"UNC\"))
        .map(PathBuf::from);
    stripped.unwrap_or(path)
}

#[cfg(test)]
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// The executable the task should launch. Running `cargo run` must not
/// replace an installed launch target with a disposable build output.
fn launch_target() -> Result<PathBuf> {
    let exe = plain_path(std::env::current_exe()?);
    if is_cargo_output(&exe) {
        if let Some(local) = dirs::data_local_dir() {
            let installed = local
                .join("Programs")
                .join("CleanDock")
                .join("cleandock.exe");
            if installed.is_file() {
                return Ok(installed);
            }
        }
    }
    Ok(exe)
}

// ---------------------------------------------------------------------------
// Task definition
// ---------------------------------------------------------------------------

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn task_xml(sid: &str, exe: &Path) -> String {
    let sid = xml_escape(sid);
    let command = xml_escape(&exe.to_string_lossy());
    let directory = xml_escape(&exe.parent().unwrap_or(exe).to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Start CleanDock at sign-in and recover on session unlock.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger>
    <SessionStateChangeTrigger><Enabled>true</Enabled><UserId>{sid}</UserId><StateChange>SessionUnlock</StateChange></SessionStateChangeTrigger></Triggers>
  <Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <AllowHardTerminate>true</AllowHardTerminate>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <StartWhenAvailable>true</StartWhenAvailable>
    <Enabled>true</Enabled>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="User"><Exec><Command>{command}</Command><Arguments>{STARTUP_ARG}</Arguments><WorkingDirectory>{directory}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

/// UTF-16LE with BOM, which schtasks accepts for non-ASCII Windows paths.
fn encode_utf16_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

/// Deletes its file when dropped, on every exit path.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = crate::protected_storage::remove_file(&self.0);
    }
}

fn is_startup_xml(name: &str) -> bool {
    name.strip_prefix("startup-")
        .and_then(|s| s.strip_suffix(".xml"))
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(pid, nonce)| {
            !pid.is_empty()
                && pid.parse::<u32>().is_ok()
                && !nonce.is_empty()
                && nonce.parse::<u128>().is_ok()
        })
}

/// Remove XML left behind by a registration that crashed mid-way. Recent
/// files are kept: another instance may be registering right now.
fn sweep_stale_xml(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        if !file_name.to_str().is_some_and(is_startup_xml) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > STALE_XML_AGE);
        if stale {
            let _ = crate::protected_storage::remove_file(&entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// Register / unregister
// ---------------------------------------------------------------------------

fn register() -> Result<()> {
    let sid = sid()?;
    let task = task_name(&sid);
    let exe = launch_target()?;

    let dir = crate::settings::dir();
    let _dir_guard = crate::protected_storage::directory(&dir, true)?;
    sweep_stale_xml(&dir);

    // The guard exists before the write so a partial file is still cleaned up.
    let path = dir.join(format!(
        "startup-{}-{}.xml",
        std::process::id(),
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    crate::protected_storage::write_new(&path, &encode_utf16_bom(&task_xml(&sid, &exe)))
        .context("Could not write the protected startup task definition")?;
    let xml = TempFile(path);
    let (_xml_guard, held_definition) = crate::protected_storage::open_read(&xml.0)?;
    let xml_path = xml.0.to_str().context("Invalid startup XML path")?;

    let existed = task_exists(&task)?;
    scheduler_ok(
        &["/Create", "/TN", &task, "/XML", xml_path, "/F"],
        "Task Scheduler rejected registration",
    )?;

    drop(held_definition);
    // Record the task only after Windows accepted it. Remove the old Run
    // entry last; a failed migration must not silently disable startup, and a
    // failed removal is retried by the next `migrate`.
    if let Err(e) = write_marker(&task, &exe) {
        if !existed {
            let _ = scheduler(&["/Delete", "/TN", &task, "/F"]);
        }
        return Err(anyhow::Error::new(e).context("Could not record the startup task"));
    }
    remove_legacy()
}

fn unregister() -> Result<()> {
    // Never allow an editable marker to nominate another user's task.
    let task = task_name(&sid()?);
    let out = scheduler(&["/Delete", "/TN", &task, "/F"])?;
    if !out.status.success() {
        // A task that is already absent is success. Never clear the
        // marker while a task we could not delete still exists.
        ensure!(
            !task_exists(&task)?,
            "Windows could not remove the logon task: {}",
            describe(&out)
        );
    }
    remove_marker()?;
    remove_legacy()
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Cheap enough for the UI thread: no process is spawned.
pub fn is_enabled() -> bool {
    marker().is_file() || legacy_enabled()
}

pub fn set(on: bool) -> Result<()> {
    let _guard = lock();
    if on {
        register()
    } else {
        unregister()
    }
}

/// Reconcile recorded startup state with Windows. Run off the UI thread.
///
/// * A legacy `Run` entry is converted to a logon task (kept until the task
///   exists, so an upgrade can never lose startup).
/// * If startup is enabled but the task was deleted externally, or targets an
///   executable that no longer exists, it is re-registered.
///
/// Fresh installations are registered by setup.
pub fn migrate() -> Result<()> {
    let _guard = lock();
    if legacy_enabled() {
        return register();
    }
    if let Some(recorded) = read_marker() {
        let own_task = task_name(&sid()?);
        let target_exists = recorded.exe.as_deref().is_some_and(Path::is_file);
        let target = launch_target()?;
        let same_target = recorded.exe.as_deref().is_some_and(|old| {
            old.to_string_lossy()
                .eq_ignore_ascii_case(&target.to_string_lossy())
        });
        if recorded.task != own_task
            || !target_exists
            || !task_exists(&own_task)?
            || (!recorded.current_revision && same_target)
        {
            register()?;
        }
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
        assert!(xml.contains("<StateChange>SessionUnlock</StateChange>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("Apps &amp; Tools"));
        assert!(xml.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
    }

    #[test]
    fn task_passes_startup_argument_and_working_directory() {
        let xml = task_xml("S-1-5-21-42", Path::new(r"C:\Apps\cleandock.exe"));
        assert!(xml.contains(&format!("<Arguments>{STARTUP_ARG}</Arguments>")));
        assert!(xml.contains(r"<WorkingDirectory>C:\Apps</WorkingDirectory>"));
    }

    #[test]
    fn xml_escape_covers_all_special_characters() {
        assert_eq!(
            xml_escape(r#"<a & "b" 'c'>"#),
            "&lt;a &amp; &quot;b&quot; &apos;c&apos;&gt;"
        );
    }

    #[test]
    fn utf16_encoding_has_bom_and_handles_non_ascii() {
        let bytes = encode_utf16_bom("aé");
        assert_eq!(bytes, [0xff, 0xfe, b'a', 0x00, 0xe9, 0x00]);
    }

    #[test]
    fn sid_is_extracted_from_whoami_csv() {
        let out = "\"DESKTOP\\user\",\"S-1-5-21-111-222-333-1001\"\r\n";
        assert_eq!(parse_sid(out).as_deref(), Some("S-1-5-21-111-222-333-1001"));
    }

    #[test]
    fn malformed_sids_are_rejected() {
        assert!(!is_valid_sid("S-1-"));
        assert!(!is_valid_sid("S-1-5--1"));
        assert!(!is_valid_sid("S-1-5-21-x"));
        assert!(!is_valid_sid("X-1-5-21"));
        assert!(parse_sid("\"a\",\"b\"").is_none());
    }

    #[test]
    fn marker_round_trips_and_accepts_the_old_format() {
        let text = format_marker(
            "CleanDock-Logon-S-1-5-21-42",
            Path::new(r"C:\Apps\cleandock.exe"),
        );
        assert_eq!(
            parse_marker(&text),
            Some(Marker {
                task: "CleanDock-Logon-S-1-5-21-42".into(),
                exe: Some(PathBuf::from(r"C:\Apps\cleandock.exe")),
                current_revision: true,
            })
        );
        assert_eq!(
            parse_marker("CleanDock-Logon-S-1-5-21-42"),
            Some(Marker {
                task: "CleanDock-Logon-S-1-5-21-42".into(),
                exe: None,
                current_revision: false,
            })
        );
        assert_eq!(parse_marker("  \n"), None);
        assert_eq!(parse_marker("OtherTask"), None);
    }

    #[test]
    fn only_real_cargo_output_counts_as_a_build_folder() {
        assert!(is_cargo_output(Path::new(
            r"C:\src\cleandock\target\debug\cleandock.exe"
        )));
        assert!(is_cargo_output(Path::new(
            r"C:\src\cleandock\target\x86_64-pc-windows-msvc\release\cleandock.exe"
        )));
        assert!(!is_cargo_output(Path::new(
            r"C:\Program Files\CleanDock\cleandock.exe"
        )));
        // A folder merely named "release" outside a cargo target dir is an install.
        assert!(!is_cargo_output(Path::new(r"D:\release\cleandock.exe")));
    }

    #[test]
    fn verbatim_prefix_is_stripped_except_for_unc() {
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\C:\Apps\cleandock.exe")),
            PathBuf::from(r"C:\Apps\cleandock.exe")
        );
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\UNC\server\share\a.exe")),
            PathBuf::from(r"\\?\UNC\server\share\a.exe")
        );
    }

    #[test]
    fn path_comparison_ignores_case() {
        assert!(same_path(
            Path::new(r"C:\Apps\CleanDock.exe"),
            Path::new(r"c:\apps\cleandock.exe")
        ));
        assert!(!same_path(
            Path::new(r"C:\A\x.exe"),
            Path::new(r"C:\B\x.exe")
        ));
    }

    #[test]
    fn only_our_temp_xml_files_are_swept() {
        assert!(is_startup_xml("startup-1234-5678.xml"));
        assert!(!is_startup_xml("startup-1234.xml"));
        assert!(!is_startup_xml("startup-task.txt"));
        assert!(!is_startup_xml("settings.xml"));
    }
}
