//! A bounded, reusable child process for read-only Shell queries.
//! A stuck COM extension is isolated from the main process. Only our own child
//! is stopped on timeout; no user applications or Explorer are terminated.
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::CloseHandle,
    System::{Com::*, Threading::*},
};
const MAX_REQUEST: usize = 64 * 1024;
const MAX_REPLY: usize = 12 * 1024 * 1024;
const COOLDOWN: Duration = Duration::from_secs(30);
use std::sync::atomic::{AtomicU8, Ordering};
static ICON_STATUS: AtomicU8 = AtomicU8::new(0);
static CATALOGUE_STATUS: AtomicU8 = AtomicU8::new(0);
pub(crate) fn status(icon: bool) -> &'static str {
    match (if icon {
        &ICON_STATUS
    } else {
        &CATALOGUE_STATUS
    })
    .load(Ordering::Relaxed)
    {
        1 => "Working",
        2 => "Ready",
        3 => "Recovery cooldown / retry on demand",
        _ => "Idle",
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Request {
    Icon(PathBuf),
    Catalogue,
}
#[derive(Serialize, Deserialize)]
pub(crate) enum Reply {
    Icon(Option<(usize, usize, Vec<u8>)>),
    Catalogue(Vec<crate::types::LauncherEntry>, bool),
}

fn read_frame(reader: &mut impl Read, max: usize) -> std::io::Result<Vec<u8>> {
    let mut length = [0u8; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > max {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Shell worker frame length invalid",
        ));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(body)
}
fn write_frame(writer: &mut impl Write, body: &[u8], max: usize) -> std::io::Result<()> {
    if body.is_empty() || body.len() > max {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Shell worker frame too large",
        ));
    }
    writer.write_all(&(body.len() as u32).to_le_bytes())?;
    writer.write_all(body)?;
    writer.flush()
}

struct ChildWorker {
    child: Child,
    input: ChildStdin,
    replies: mpsc::Receiver<Vec<u8>>,
}
impl ChildWorker {
    fn start() -> std::io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--read-only-shell-worker")
            .arg(std::process::id().to_string())
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("Missing shell worker input"))?;
        let mut output = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("Missing shell worker output"))?;
        let (tx, replies) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            while let Ok(frame) = read_frame(&mut output, MAX_REPLY) {
                if tx.send(frame).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            replies,
        })
    }
}
impl Drop for ChildWorker {
    fn drop(&mut self) {
        // This is the process we launched, not an arbitrary PID.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(crate) struct Worker {
    child: Option<ChildWorker>,
    retry_at: Option<Instant>,
    icon: Option<bool>,
}
impl Worker {
    pub(crate) fn request(&mut self, request: Request, timeout: Duration) -> Option<Reply> {
        let icon = matches!(&request, Request::Icon(_));
        self.icon = Some(icon);
        let status = if icon {
            &ICON_STATUS
        } else {
            &CATALOGUE_STATUS
        };
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        let body = serde_json::to_vec(&request).ok()?;
        if body.len() > MAX_REQUEST {
            return None;
        }
        status.store(1, Ordering::Relaxed);
        if self.child.is_none() {
            self.child = ChildWorker::start().ok();
        }
        let reply = self.child.as_mut().and_then(|worker| {
            write_frame(&mut worker.input, &body, MAX_REQUEST).ok()?;
            let body = worker.replies.recv_timeout(timeout).ok()?;
            serde_json::from_slice(&body).ok()
        });
        if reply.is_none() {
            self.child = None;
            self.retry_at = Some(Instant::now() + COOLDOWN);
            status.store(3, Ordering::Relaxed);
        } else {
            status.store(2, Ordering::Relaxed);
        }
        reply
    }
    pub(crate) fn release(&mut self) {
        self.child = None;
        if let Some(icon) = self.icon {
            (if icon {
                &ICON_STATUS
            } else {
                &CATALOGUE_STATUS
            })
            .store(0, Ordering::Relaxed);
        }
    }
}

/// Executed before normal startup, mutex acquisition, logging, or any desktop
/// integration. The child only reads shell metadata and icons through COM.
pub(crate) fn serve(pid: u32) -> anyhow::Result<()> {
    // SAFETY: wait on the original parent handle; close it after termination.
    // If the parent cannot be opened, refuse to enter the worker protocol.
    let parent = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid)? };
    // HANDLE isn't Send, pass its integer value to the sole owning wait thread.
    let parent_value = parent.0 as isize;
    std::thread::spawn(move || unsafe {
        let handle = windows::Win32::Foundation::HANDLE(parent_value as *mut _);
        let _ = WaitForSingleObject(handle, INFINITE);
        let _ = CloseHandle(handle);
        std::process::exit(0);
    });
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    if !initialized {
        anyhow::bail!("Shell COM unavailable");
    }
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    while let Ok(frame) = read_frame(&mut input, MAX_REQUEST) {
        let request: Request = serde_json::from_slice(&frame)?;
        let result = match request {
            Request::Icon(path) => {
                Reply::Icon(super::icons::load(&path, crate::icon_art::MASTER as i32))
            }
            Request::Catalogue => {
                let (entries, limited) = super::launcher::read_catalogue();
                Reply::Catalogue(entries, limited)
            }
        };
        write_frame(&mut output, &serde_json::to_vec(&result)?, MAX_REPLY)?;
    }
    unsafe {
        CoUninitialize();
    }
    Ok(())
}
