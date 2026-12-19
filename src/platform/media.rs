//! System media transport controls, queried off the UI thread.
use std::{sync::mpsc, time::Duration};
use windows::{
    Media::Control::*,
    Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};

#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}
#[derive(Clone, Copy)]
pub enum Command {
    Previous,
    Toggle,
    Next,
}

pub fn spawn() -> (mpsc::Sender<Command>, mpsc::Receiver<Option<NowPlaying>>) {
    let (tx, commands) = mpsc::channel();
    let (updates, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        if !initialized {
            return;
        }
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.get());
        if let Ok(manager) = manager {
            loop {
                let command = match commands.recv_timeout(Duration::from_secs(1)) {
                    Ok(c) => Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                let current = manager.GetCurrentSession().ok();
                if let (Some(c), Some(s)) = (command, current.as_ref()) {
                    let operation = match c {
                        Command::Previous => s.TrySkipPreviousAsync(),
                        Command::Toggle => s.TryTogglePlayPauseAsync(),
                        Command::Next => s.TrySkipNextAsync(),
                    };
                    let _ = operation.and_then(|op| op.get());
                }
                let value = current.and_then(|s| {
                    let p = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
                    let title = p.Title().ok()?.to_string_lossy();
                    if title.is_empty() {
                        return None;
                    }
                    Some(NowPlaying {
                        title,
                        artist: p
                            .Artist()
                            .ok()
                            .map(|a| a.to_string_lossy())
                            .unwrap_or_default(),
                        playing: s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).ok()
                            == Some(
                                GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
                            ),
                    })
                });
                let _ = updates.try_send(value);
            }
        }
        unsafe {
            CoUninitialize();
        }
    });
    (tx, rx)
}
