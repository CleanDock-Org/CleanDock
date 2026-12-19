//! System media transport controls, queried off the UI thread.
//! Resolve source identities and their real installed Windows app icons once
//! per source; only deliver changed media state to the dock.
use std::{
    path::Path,
    sync::{mpsc, Arc},
    time::Duration,
};
use windows::{
    Media::Control::*,
    Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceIcon {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub source_id: String,
    pub source_name: String,
    pub source_icon: Option<Arc<SourceIcon>>,
    pub can_previous: bool,
    pub can_play_pause: bool,
    pub can_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Play,
    Pause,
    Next,
}

#[derive(Clone, Debug)]
pub struct Command {
    pub source_id: String,
    pub action: Action,
}

/// Recognize common desktop IDs when the Shell namespace has no registered
/// item. The logo itself is always extracted from the user's actual app.
fn known_source(id: &str) -> Option<(&'static str, &'static str)> {
    let id = id.to_ascii_lowercase();
    let name = id.rsplit(['\\', '/']).next().unwrap_or(&id);
    if matches!(name, "spotify" | "spotify.exe") || id.starts_with("spotifyab.spotifymusic_") {
        Some(("Spotify", "spotify.exe"))
    } else if matches!(name, "chrome" | "chrome.exe" | "google chrome")
        || name.starts_with("chrome.")
    {
        Some(("Google Chrome", "chrome.exe"))
    } else if matches!(name, "msedge" | "msedge.exe" | "microsoft edge")
        || name.starts_with("msedge.")
        || id.starts_with("microsoft.microsoftedge.stable_")
    {
        Some(("Microsoft Edge", "msedge.exe"))
    } else if matches!(name, "firefox" | "firefox.exe" | "mozilla.firefox")
        || name.starts_with("mozilla.firefox.")
        || name.starts_with("firefox.")
    {
        Some(("Firefox", "firefox.exe"))
    } else if matches!(name, "brave" | "brave.exe" | "brave browser") || name.starts_with("brave.")
    {
        Some(("Brave", "brave.exe"))
    } else if matches!(name, "vlc" | "vlc.exe" | "videolan.vlc") {
        Some(("VLC", "vlc.exe"))
    } else if matches!(name, "itunes" | "itunes.exe") {
        Some(("iTunes", "itunes.exe"))
    } else if matches!(name, "discord" | "discord.exe") {
        Some(("Discord", "discord.exe"))
    } else {
        None
    }
}

fn fallback_source_name(id: &str) -> String {
    if let Some((label, _)) = known_source(id) {
        return label.into();
    }
    if let Some(file) = Path::new(id).file_name().and_then(|s| s.to_str()) {
        if file.to_ascii_lowercase().ends_with(".exe") {
            return crate::types::display_name(Path::new(file));
        }
    }
    // A package family/hash is not a readable application name. If the
    // namespace lookup failed, don't show it to the user as a fake app name.
    "Media player".into()
}

impl NowPlaying {
    /// The dock can reuse an already-loaded real executable icon if the
    /// AppsFolder lookup failed. Match exact IDs/names, not arbitrary substrings.
    pub fn matches_executable(&self, exe: &Path) -> bool {
        let Some(name) = exe.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        if self.source_id.contains(['\\', '/']) {
            return crate::types::key_of(exe) == crate::types::key_of(Path::new(&self.source_id));
        }
        if let Some((_, expected)) = known_source(&self.source_id) {
            return name.eq_ignore_ascii_case(expected);
        }
        !self.source_id.is_empty() && name.eq_ignore_ascii_case(&self.source_id)
    }
}

#[derive(Clone)]
struct Identity {
    id: String,
    name: String,
    icon: Option<Arc<SourceIcon>>,
}
impl Identity {
    fn resolve(id: String) -> Self {
        let (label, pixels) = super::icons::media_source(&id);
        let name = label
            .filter(|name| {
                !name.to_ascii_lowercase().ends_with(".exe")
                    && !(name.eq_ignore_ascii_case(&id) && (id.contains('!') || id.contains('_')))
            })
            .unwrap_or_else(|| fallback_source_name(&id));
        Self {
            id,
            name,
            icon: pixels.map(|(size, rgba)| Arc::new(SourceIcon { size, rgba })),
        }
    }
}

fn source_id(session: &GlobalSystemMediaTransportControlsSession) -> String {
    session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default()
}

fn snapshot(
    session: &GlobalSystemMediaTransportControlsSession,
    identity: &mut Option<Identity>,
) -> Option<NowPlaying> {
    let properties = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = properties.Title().ok()?.to_string_lossy();
    if title.trim().is_empty() {
        return None;
    }
    let id = source_id(session);
    if identity.as_ref().is_none_or(|cached| cached.id != id) {
        *identity = Some(Identity::resolve(id));
    }
    let source = identity.as_ref()?;
    let playback = session.GetPlaybackInfo().ok();
    let playing = playback.as_ref().and_then(|p| p.PlaybackStatus().ok())
        == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let controls = playback.as_ref().and_then(|p| p.Controls().ok());
    let can_previous = controls
        .as_ref()
        .is_none_or(|c| c.IsPreviousEnabled().unwrap_or(true));
    let can_next = controls
        .as_ref()
        .is_none_or(|c| c.IsNextEnabled().unwrap_or(true));
    let can_play_pause = controls.as_ref().is_none_or(|c| {
        c.IsPlayPauseToggleEnabled().unwrap_or(false)
            || if playing {
                c.IsPauseEnabled().unwrap_or(true)
            } else {
                c.IsPlayEnabled().unwrap_or(true)
            }
    });
    Some(NowPlaying {
        title,
        artist: properties
            .Artist()
            .ok()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default(),
        playing,
        source_id: source.id.clone(),
        source_name: source.name.clone(),
        source_icon: source.icon.clone(),
        can_previous,
        can_play_pause,
        can_next,
    })
}

fn execute(session: &GlobalSystemMediaTransportControlsSession, command: Command) {
    // Never send a stale button click to a newly-selected, different app.
    if command.source_id != source_id(session) {
        return;
    }
    let info = session.GetPlaybackInfo().ok();
    let status = info.as_ref().and_then(|i| i.PlaybackStatus().ok());
    let playing = status == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let controls = info.as_ref().and_then(|i| i.Controls().ok());
    let toggle = controls
        .as_ref()
        .is_some_and(|c| c.IsPlayPauseToggleEnabled().unwrap_or(false));
    let operation = match command.action {
        Action::Previous => session.TrySkipPreviousAsync(),
        Action::Next => session.TrySkipNextAsync(),
        Action::Play if playing => return,
        Action::Pause if status.is_some() && !playing => return,
        Action::Play => {
            if toggle
                && status.is_some()
                && controls
                    .as_ref()
                    .is_some_and(|c| !c.IsPlayEnabled().unwrap_or(true))
            {
                session.TryTogglePlayPauseAsync()
            } else {
                session.TryPlayAsync()
            }
        }
        Action::Pause => {
            if toggle
                && controls
                    .as_ref()
                    .is_some_and(|c| !c.IsPauseEnabled().unwrap_or(true))
                && status.is_some()
            {
                session.TryTogglePlayPauseAsync()
            } else {
                session.TryPauseAsync()
            }
        }
    };
    let _ = operation.and_then(|op| op.get());
}

pub fn spawn(
    ctx: eframe::egui::Context,
) -> (mpsc::Sender<Command>, mpsc::Receiver<Option<NowPlaying>>) {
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
            let mut identity = None;
            let mut delivered: Option<Option<NowPlaying>> = None;
            loop {
                let value = manager
                    .GetCurrentSession()
                    .ok()
                    .and_then(|s| snapshot(&s, &mut identity));
                if delivered.as_ref() != Some(&value) {
                    match updates.try_send(value.clone()) {
                        Ok(()) => {
                            delivered = Some(value);
                            ctx.request_repaint();
                        }
                        Err(mpsc::TrySendError::Full(_)) => {}
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                    }
                }
                match commands.recv_timeout(Duration::from_millis(900)) {
                    Ok(command) => {
                        if let Ok(session) = manager.GetCurrentSession() {
                            execute(&session, command);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        }
        unsafe {
            CoUninitialize();
        }
    });
    (tx, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_source_ids_use_the_real_executable() {
        for (id, exe, label) in [
            ("Spotify.exe", "spotify.exe", "Spotify"),
            (
                "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
                "spotify.exe",
                "Spotify",
            ),
            ("Chrome", "chrome.exe", "Google Chrome"),
            ("MSEdge", "msedge.exe", "Microsoft Edge"),
            ("Mozilla.Firefox", "firefox.exe", "Firefox"),
        ] {
            let media = NowPlaying {
                source_id: id.into(),
                ..Default::default()
            };
            assert_eq!(fallback_source_name(id), label);
            assert!(media.matches_executable(Path::new(exe)));
            assert!(!media.matches_executable(Path::new("unrelated.exe")));
        }
    }

    #[test]
    fn source_identity_does_not_guess_at_unrelated_apps_or_websites() {
        let media = NowPlaying {
            source_id: "not-spotify.exe".into(),
            ..Default::default()
        };
        assert!(!media.matches_executable(Path::new("spotify.exe")));
        let media = NowPlaying {
            source_id: "C:\\Apps\\player.exe".into(),
            ..Default::default()
        };
        assert!(media.matches_executable(Path::new("c:\\apps\\player.exe")));
        assert!(!media.matches_executable(Path::new("D:\\Other\\player.exe")));
    }
}
