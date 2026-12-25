//! System media transport controls, queried off the UI thread.
//!
//! * **Event-driven**: subscribes to SMTC manager/session events instead of polling,
//!   so changes appear immediately and an idle dock costs ~nothing. A slow safety
//!   refresh covers apps that forget to raise events.
//! * **Every session is watched**, so a background player starting up wakes the dock
//!   even when it isn't the system's "current" session.
//! * **Commands are routed by `source_id`** to exactly the app the user clicked; if
//!   that app is gone the click is dropped (never sent to a different app).
//! * **No hangs**: every WinRT async call has a timeout and is cancelled on expiry.
//! * **Source names are cached per source id; artwork is cached per track**, so
//!   playback state changes do not repeatedly decode images.
//! * **Latest-value-wins delivery**: if the UI hasn't drained the channel yet, the
//!   newest state is held and retried, and the UI is nudged to repaint, so it can
//!   never be stuck on a stale track.
//! * Play/Pause planning is a pure function with unit tests.
//!
//! Public API is unchanged: `spawn(ctx) -> (Sender<Command>, Receiver<Option<NowPlaying>>)`.
//!
//! Needs Rust 1.82+ (`Option::is_none_or`) and these `windows` features:
//! `Foundation`, `Foundation_Collections`, `Media_Control`, `Graphics_Imaging`,
//! `Storage_Streams`, `Win32_System_Com`.
use crate::media_kind::{self, Kind};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError, TrySendError},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result, RuntimeType},
    Foundation::{AsyncOperationCompletedHandler, IAsyncInfo, IAsyncOperation, TypedEventHandler},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    },
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Media::MediaPlaybackType,
    Storage::Streams::IRandomAccessStream,
    Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};

/// Fallback refresh when no events arrive.
const SAFETY_REFRESH: Duration = Duration::from_secs(5);
/// Wait this long for more events so a burst becomes a single refresh.
const COALESCE: Duration = Duration::from_millis(25);
const MAX_COALESCE_ROUNDS: usize = 16;
/// Retry interval while the UI hasn't drained the previous update.
const DELIVERY_RETRY: Duration = Duration::from_millis(40);
/// Upper bound for any single WinRT async call.
const OP_TIMEOUT: Duration = Duration::from_secs(2);
/// Retry if the player exposes artwork after its metadata arrives.
const ART_RETRY: Duration = Duration::from_secs(5);
const MAX_CACHED_IDENTITIES: usize = 32;
/// A tab is renamed slightly after its media changes, so look again a few times.
const TAB_RETRY: Duration = Duration::from_secs(2);
const TAB_TRIES: u8 = 3;

// ───────────────────────────── public types ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artwork {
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
    pub artwork: Option<Arc<Artwork>>,
    pub can_previous: bool,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub kind: Kind,
    /// Name of the streaming site, when a browser is playing and it is known.
    pub site: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Play,
    Pause,
    Toggle,
    Next,
}

#[derive(Clone, Debug)]
pub struct Command {
    pub source_id: String,
    pub action: Action,
}

// ───────────────────────────── source identity ─────────────────────────────

/// A well-known player, matched against the lowercase SMTC source id.
struct Known {
    label: &'static str,
    exe: &'static str,
    /// Exact matches on the last path component.
    names: &'static [&'static str],
    /// Prefix matches on the last path component.
    name_prefixes: &'static [&'static str],
    /// Prefix matches on the whole id (packaged apps).
    id_prefixes: &'static [&'static str],
}

const KNOWN: &[Known] = &[
    Known {
        label: "Spotify",
        exe: "spotify.exe",
        names: &["spotify", "spotify.exe"],
        name_prefixes: &[],
        id_prefixes: &["spotifyab.spotifymusic_"],
    },
    Known {
        label: "Google Chrome",
        exe: "chrome.exe",
        names: &["chrome", "chrome.exe", "google chrome"],
        name_prefixes: &["chrome."],
        id_prefixes: &[],
    },
    Known {
        label: "Microsoft Edge",
        exe: "msedge.exe",
        names: &["msedge", "msedge.exe", "microsoft edge"],
        name_prefixes: &["msedge."],
        id_prefixes: &["microsoft.microsoftedge.stable_"],
    },
    Known {
        label: "Firefox",
        exe: "firefox.exe",
        names: &["firefox", "firefox.exe", "mozilla.firefox"],
        name_prefixes: &["mozilla.firefox.", "firefox."],
        id_prefixes: &[],
    },
    Known {
        label: "Brave",
        exe: "brave.exe",
        names: &["brave", "brave.exe", "brave browser"],
        name_prefixes: &["brave."],
        id_prefixes: &[],
    },
    Known {
        label: "VLC",
        exe: "vlc.exe",
        names: &["vlc", "vlc.exe", "videolan.vlc"],
        name_prefixes: &[],
        id_prefixes: &[],
    },
    Known {
        label: "iTunes",
        exe: "itunes.exe",
        names: &["itunes", "itunes.exe"],
        name_prefixes: &[],
        id_prefixes: &["appleinc.itunes_"],
    },
    Known {
        label: "Discord",
        exe: "discord.exe",
        names: &["discord", "discord.exe"],
        name_prefixes: &[],
        id_prefixes: &[],
    },
];

/// Recognize common desktop IDs when the Shell namespace has no registered
/// item. The logo itself is always extracted from the user's actual app.
fn known_source(id: &str) -> Option<(&'static str, &'static str)> {
    let id = id.to_ascii_lowercase();
    let name = id.rsplit(['\\', '/']).next().unwrap_or(&id);
    KNOWN
        .iter()
        .find(|k| {
            k.names.contains(&name)
                || k.name_prefixes.iter().any(|p| name.starts_with(p))
                || k.id_prefixes.iter().any(|p| id.starts_with(p))
        })
        .map(|k| (k.label, k.exe))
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

/// Prepare a single bounded display line without changing the raw metadata
/// used by hover text. Keep the attribution separator reserved for the source.
fn attribution_part(value: &str, fallback: &str, source: bool) -> String {
    let Some(line) = value.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return fallback.to_owned();
    };
    let mut chars = line.chars().map(|ch| {
        if ch.is_control() {
            ' '
        } else if source && ch == '•' {
            '·'
        } else {
            ch
        }
    });
    let mut result: String = chars.by_ref().take(128).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    if result.trim().is_empty() {
        fallback.to_owned()
    } else {
        result
    }
}

/// Keep the playback application at the end of the artist line. The caller
/// supplies either a pixel-width or UTF-16-budget measurement. If even the
/// short attribution cannot fit, prioritize the app name before shortening it.
pub(crate) fn fit_artist_source(
    artist: &str,
    source: &str,
    mut fits: impl FnMut(&str) -> bool,
) -> String {
    let artist = attribution_part(artist, "Unknown artist", false);
    let source = attribution_part(source, "Unknown app", true);
    let complete = format!("{artist} • {source}");
    if fits(&complete) {
        return complete;
    }

    let minimum = format!("… • {source}");
    if fits(&minimum) {
        let chars: Vec<char> = artist.chars().collect();
        let candidate = |n: usize| {
            let prefix: String = chars[..n].iter().collect();
            format!("{prefix}… • {source}")
        };
        let (mut lo, mut hi) = (0, chars.len().saturating_sub(1));
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(&candidate(mid)) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        return candidate(lo);
    }
    if fits(&source) {
        return source;
    }
    if !fits("…") {
        return String::new();
    }
    let chars: Vec<char> = source.chars().collect();
    let candidate = |n: usize| {
        let prefix: String = chars[..n].iter().collect();
        format!("{prefix}…")
    };
    let (mut lo, mut hi) = (0, chars.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&candidate(mid)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    candidate(lo)
}

impl NowPlaying {
    /// Browser whose own picture-in-picture can show this. Music has none.
    pub fn pip_browser(&self) -> Option<&'static str> {
        media_kind::browser_exe(&self.source_id).filter(|_| self.kind != Kind::Music)
    }

    /// Match the session's exact player identity, never arbitrary substrings.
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

    /// A registered app identity outranks a desktop executable alias.
    pub fn matches_app_id(&self, id: &str) -> bool {
        !self.source_id.is_empty() && self.source_id.eq_ignore_ascii_case(id)
    }

    /// Return a priority for a detected window. Do not match a different
    /// packaged app solely because it shares an executable name.
    pub fn window_match_rank(&self, window: &crate::types::AppWindow) -> u8 {
        if window
            .app_id
            .as_deref()
            .is_some_and(|id| self.matches_app_id(id))
        {
            return 2;
        }
        if self.source_id.contains('!') && window.app_id.is_some() {
            return 0;
        }
        u8::from(self.matches_executable(&window.exe))
    }

    /// A launch target must come from the installed-app catalogue, not an
    /// executable path or arbitrary shell command supplied by SMTC metadata.
    pub fn launcher_match_rank(&self, target: &Path) -> u8 {
        let key = crate::types::key_of(target);
        if let Some(id) = key.strip_prefix("shell:appsfolder\\") {
            return if self.matches_app_id(id) { 2 } else { 0 };
        }
        let bytes = key.as_bytes();
        let local_drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        if local_drive
            && target.is_absolute()
            && target
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            && self.matches_executable(target)
        {
            return 1;
        }
        0
    }

    /// A bare, syntactically valid Windows app ID can be resolved by the
    /// AppsFolder namespace. Never accept navigation or command syntax here.
    pub fn registered_shell_target(&self) -> Option<std::path::PathBuf> {
        let id = &self.source_id;
        if id.is_empty()
            || id.len() > 255
            || !id.as_bytes()[0].is_ascii_alphanumeric()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-!".contains(&c))
            || id.contains("..")
        {
            return None;
        }
        Some(std::path::PathBuf::from(format!("shell:AppsFolder\\{id}")))
    }
}

#[derive(Clone)]
struct Identity {
    id: String,
    name: String,
}

impl Identity {
    fn resolve(id: String) -> Self {
        let label = super::icons::media_source_name(&id);
        let name = label
            .filter(|name| {
                !name.to_ascii_lowercase().ends_with(".exe")
                    && !(name.eq_ignore_ascii_case(&id) && (id.contains('!') || id.contains('_')))
            })
            .unwrap_or_else(|| fallback_source_name(&id));
        Self { id, name }
    }
}

// ───────────────────────────── play/pause planning ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Previous,
    Next,
    Play,
    Pause,
    Toggle,
}

/// Which transport controls the app says are enabled. Unknown flags default to
/// "enabled" (except toggle) so a flaky app is still sent a plain Play/Pause.
#[derive(Clone, Copy, Debug)]
struct Ctl {
    toggle: bool,
    play: bool,
    pause: bool,
}
impl Default for Ctl {
    fn default() -> Self {
        Self {
            toggle: false,
            play: true,
            pause: true,
        }
    }
}

/// Decide which SMTC call realizes `action`. `playing` is `None` when the app
/// reports no playback status. Returns `None` when the action is a no-op.
fn plan(action: Action, playing: Option<bool>, ctl: Ctl) -> Option<Op> {
    match action {
        Action::Previous => Some(Op::Previous),
        Action::Next => Some(Op::Next),
        // Global shortcut resolves the actual playback state on the media
        // worker; a delayed UI snapshot must not turn two presses into two pauses.
        Action::Toggle if ctl.toggle => Some(Op::Toggle),
        Action::Toggle => match playing {
            Some(true) if ctl.pause => Some(Op::Pause),
            Some(false) if ctl.play => Some(Op::Play),
            _ => None,
        },
        Action::Play if playing == Some(true) => None,
        Action::Pause if playing == Some(false) => None,
        // Toggle-only players (play/pause not individually enabled) need Toggle.
        Action::Play if ctl.toggle && playing.is_some() && !ctl.play => Some(Op::Toggle),
        Action::Pause if ctl.toggle && playing.is_some() && !ctl.pause => Some(Op::Toggle),
        Action::Play => Some(Op::Play),
        Action::Pause => Some(Op::Pause),
    }
}

// ───────────────────────────── WinRT helpers ─────────────────────────────

/// Waits for an async operation, but never longer than `timeout`; on expiry the
/// operation is cancelled so a hung app can't wedge the worker.
fn wait<T: RuntimeType + 'static>(op: Result<IAsyncOperation<T>>, timeout: Duration) -> Option<T> {
    let op = op.ok()?;
    let (done, finished) = mpsc::channel::<()>();
    op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
        let _ = done.send(());
        Ok(())
    }))
    .ok()?;
    if finished.recv_timeout(timeout).is_err() {
        if let Ok(info) = op.cast::<IAsyncInfo>() {
            let _ = info.Cancel();
        }
        return None;
    }
    op.GetResults().ok()
}

struct ArtworkCache {
    key: (String, String, String, String),
    image: Option<Arc<Artwork>>,
    at: Instant,
}

/// Decode the content thumbnail provided by GSMTC, not the player's app icon.
/// Bound the size and decode time; keep aspect ratio for video thumbnails.
fn decode_artwork(properties: &Properties) -> Option<Artwork> {
    let reference = properties.Thumbnail().ok()?;
    let stream = wait(reference.OpenReadAsync(), OP_TIMEOUT)?;
    let stream: IRandomAccessStream = stream.cast().ok()?;
    if stream.Size().ok()? > 16 * 1024 * 1024 {
        return None;
    }
    let decoder = wait(BitmapDecoder::CreateAsync(&stream), OP_TIMEOUT)?;
    let width = decoder.PixelWidth().ok()?;
    let height = decoder.PixelHeight().ok()?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64_000_000 {
        return None;
    }
    let scale = (256.0 / width.max(height) as f64).min(1.0);
    let w = (width as f64 * scale).round().max(1.0) as u32;
    let h = (height as f64 * scale).round().max(1.0) as u32;
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(w).ok()?;
    transform.SetScaledHeight(h).ok()?;
    let pixels = wait(
        decoder.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        ),
        OP_TIMEOUT,
    )?;
    let rgba = pixels.DetachPixelData().ok()?.to_vec();
    let size = [w as usize, h as usize];
    if rgba.len() != size[0] * size[1] * 4 {
        return None;
    }
    Some(Artwork { size, rgba })
}

fn source_id(session: &Session) -> String {
    session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default()
}

fn is_playing(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .ok()
        == Some(Status::Playing)
}

enum Msg {
    Command(Command),
    Refresh,
    Shutdown,
}

/// A handler that only asks the worker to refresh.
fn notifier<T, U>(tx: &Sender<Msg>) -> TypedEventHandler<T, U>
where
    T: RuntimeType + 'static,
    U: RuntimeType + 'static,
{
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        let _ = tx.send(Msg::Refresh);
        Ok(())
    })
}

/// Runs a cleanup closure on drop (used to remove event registrations).
struct Unsub(Option<Box<dyn FnOnce()>>);
impl Unsub {
    fn new(f: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(f)))
    }
}
impl Drop for Unsub {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

fn subscribe_session(s: &Session, tx: &Sender<Msg>) -> Result<Vec<Unsub>> {
    let mut subs = Vec::with_capacity(2); // on error, earlier ones are removed by Drop
    let token = s.MediaPropertiesChanged(&notifier(tx))?;
    let owner = s.clone();
    subs.push(Unsub::new(move || {
        let _ = owner.RemoveMediaPropertiesChanged(token);
    }));
    let token = s.PlaybackInfoChanged(&notifier(tx))?;
    let owner = s.clone();
    subs.push(Unsub::new(move || {
        let _ = owner.RemovePlaybackInfoChanged(token);
    }));
    Ok(subs)
}

// ───────────────────────────── worker ─────────────────────────────

/// Browser tab of the current track, looked up once per track.
struct TabCache {
    key: (String, String),
    tab: Option<String>,
    at: Instant,
    tries: u8,
}

struct Worker {
    tab: Option<TabCache>,
    manager: Manager,
    tx: Sender<Msg>,
    subs: HashMap<String, Vec<Unsub>>,
    identities: HashMap<String, Identity>,
    artwork: Option<ArtworkCache>,
}

impl Worker {
    /// Keep exactly one subscription set per live session.
    fn reconcile(&mut self, sessions: &[Session]) {
        let ids: Vec<String> = sessions.iter().map(source_id).collect();
        self.subs.retain(|id, _| ids.contains(id));
        for (id, s) in ids.into_iter().zip(sessions) {
            if !self.subs.contains_key(&id) {
                if let Ok(subs) = subscribe_session(s, &self.tx) {
                    self.subs.insert(id, subs);
                }
            }
        }
    }

    /// Resolve the display name once per source.
    fn identity(&mut self, id: &str) -> Identity {
        if !self.identities.contains_key(id) {
            if self.identities.len() >= MAX_CACHED_IDENTITIES {
                self.identities.clear();
            }
            self.identities
                .insert(id.to_owned(), Identity::resolve(id.to_owned()));
        }
        self.identities[id].clone()
    }

    fn artwork(
        &mut self,
        key: (String, String, String, String),
        properties: &Properties,
    ) -> Option<Arc<Artwork>> {
        let stale = self.artwork.as_ref().is_none_or(|cache| {
            cache.key != key || (cache.image.is_none() && cache.at.elapsed() >= ART_RETRY)
        });
        if stale {
            self.artwork = Some(ArtworkCache {
                key,
                image: decode_artwork(properties).map(Arc::new),
                at: Instant::now(),
            });
        }
        self.artwork.as_ref().and_then(|cache| cache.image.clone())
    }

    fn tab(&mut self, exe: &str, source: &str, title: &str) -> Option<String> {
        let same = |c: &TabCache| c.key.0 == source && c.key.1 == title;
        let tries = match self.tab.as_ref().filter(|c| same(c)) {
            Some(c) if c.tab.is_some() || c.tries >= TAB_TRIES || c.at.elapsed() < TAB_RETRY => {
                return c.tab.clone();
            }
            Some(c) => c.tries,
            None => 0,
        };
        let tab = super::browser_media::tab_title(exe, title);
        self.tab = Some(TabCache {
            key: (source.to_owned(), title.to_owned()),
            tab: tab.clone(),
            at: Instant::now(),
            tries: tries + 1,
        });
        tab
    }

    fn snapshot(&mut self, session: &Session) -> Option<NowPlaying> {
        let properties = wait(session.TryGetMediaPropertiesAsync(), OP_TIMEOUT)?;
        let title = properties.Title().ok()?.to_string_lossy();
        if title.trim().is_empty() {
            return None;
        }
        let text = |r: Result<windows::core::HSTRING>| {
            r.map(|s| s.to_string_lossy())
                .ok()
                .filter(|s| !s.trim().is_empty())
        };
        let artist = text(properties.Artist())
            .or_else(|| text(properties.AlbumArtist()))
            .unwrap_or_default();

        let source = self.identity(&source_id(session));
        let album = text(properties.AlbumTitle()).unwrap_or_default();
        let artwork = self.artwork(
            (
                source.id.clone(),
                title.clone(),
                artist.clone(),
                album.clone(),
            ),
            &properties,
        );
        let playback = session.GetPlaybackInfo().ok();
        let playing =
            playback.as_ref().and_then(|p| p.PlaybackStatus().ok()) == Some(Status::Playing);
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
        let browser = media_kind::browser_exe(&source.id);
        let tab = browser.and_then(|exe| self.tab(exe, &source.id, &title));
        let (kind, site) = media_kind::classify(&media_kind::Clues {
            browser: browser.is_some(),
            windows_video: properties
                .PlaybackType()
                .and_then(|t| t.Value())
                .is_ok_and(|t| t == MediaPlaybackType::Video),
            title: &title,
            artist: &artist,
            album: &album,
            tab: tab.as_deref(),
        });
        Some(NowPlaying {
            kind,
            site: site.map(|s| s.name),
            title,
            artist,
            playing,
            source_id: source.id,
            source_name: source.name,
            artwork,
            can_previous,
            can_play_pause,
            can_next,
        })
    }

    /// The system's current session if it has media; otherwise any playing one.
    fn refresh(&mut self) -> Option<NowPlaying> {
        let sessions: Vec<Session> = self
            .manager
            .GetSessions()
            .map(|v| v.into_iter().collect())
            .unwrap_or_default();
        self.reconcile(&sessions);
        if let Ok(current) = self.manager.GetCurrentSession() {
            if let Some(now) = self.snapshot(&current) {
                return Some(now);
            }
        }
        let current = sessions
            .iter()
            .filter(|s| is_playing(s))
            .find_map(|s| self.snapshot(s));
        if current.is_none() {
            self.artwork = None;
        }
        current
    }

    /// Routed by id: the click goes to the app it was made for, or nowhere.
    fn find_session(&self, id: &str) -> Option<Session> {
        if id.is_empty() {
            return self.manager.GetCurrentSession().ok();
        }
        self.manager
            .GetSessions()
            .ok()?
            .into_iter()
            .find(|s| source_id(s) == id)
    }

    fn execute(&self, command: Command) {
        let Some(session) = self.find_session(&command.source_id) else {
            return;
        };
        let info = session.GetPlaybackInfo().ok();
        let playing = info
            .as_ref()
            .and_then(|i| i.PlaybackStatus().ok())
            .map(|s| s == Status::Playing);
        let ctl = info
            .as_ref()
            .and_then(|i| i.Controls().ok())
            .map(|c| Ctl {
                toggle: c.IsPlayPauseToggleEnabled().unwrap_or(false),
                play: c.IsPlayEnabled().unwrap_or(true),
                pause: c.IsPauseEnabled().unwrap_or(true),
            })
            .unwrap_or_default();
        let Some(op) = plan(command.action, playing, ctl) else {
            return;
        };
        let operation = match op {
            Op::Previous => session.TrySkipPreviousAsync(),
            Op::Next => session.TrySkipNextAsync(),
            Op::Play => session.TryPlayAsync(),
            Op::Pause => session.TryPauseAsync(),
            Op::Toggle => session.TryTogglePlayPauseAsync(),
        };
        let _ = wait(operation, OP_TIMEOUT); // `false` = app declined; nothing to do
    }
}

/// Latest-value-wins delivery over a 1-slot channel: only changed states are
/// sent, and a state the UI couldn't take yet is held, replaced by newer ones,
/// and retried.
struct Outbox {
    updates: SyncSender<Option<NowPlaying>>,
    ctx: eframe::egui::Context,
    delivered: Option<Option<NowPlaying>>,
    pending: Option<Option<NowPlaying>>,
}

impl Outbox {
    fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Returns `false` once the UI side has hung up.
    fn offer(&mut self, value: Option<NowPlaying>) -> bool {
        self.pending = (self.delivered.as_ref() != Some(&value)).then_some(value);
        self.flush()
    }

    fn flush(&mut self) -> bool {
        let Some(value) = self.pending.take() else {
            return true;
        };
        match self.updates.try_send(value.clone()) {
            Ok(()) => {
                self.delivered = Some(value);
                self.ctx.request_repaint();
                true
            }
            Err(TrySendError::Full(_)) => {
                self.pending = Some(value);
                self.ctx.request_repaint(); // nudge the UI to drain
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }
}

struct ComGuard;
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn absorb(m: Msg, commands: &mut Vec<Command>, shutdown: &mut bool) {
    match m {
        Msg::Command(c) => commands.push(c),
        Msg::Refresh => {}
        Msg::Shutdown => *shutdown = true,
    }
}

fn run(rx: Receiver<Msg>, tx: Sender<Msg>, mut out: Outbox) {
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    let _com = ComGuard; // declared first, so it drops last
    let Some(manager) = wait(Manager::RequestAsync(), Duration::from_secs(10)) else {
        return;
    };

    // Manager-level events (current session switched / sessions added or removed).
    let mut _manager_subs = Vec::new();
    if let Ok(t) = manager.CurrentSessionChanged(&notifier(&tx)) {
        let m = manager.clone();
        _manager_subs.push(Unsub::new(move || {
            let _ = m.RemoveCurrentSessionChanged(t);
        }));
    }
    if let Ok(t) = manager.SessionsChanged(&notifier(&tx)) {
        let m = manager.clone();
        _manager_subs.push(Unsub::new(move || {
            let _ = m.RemoveSessionsChanged(t);
        }));
    }

    let mut worker = Worker {
        manager,
        tx,
        subs: HashMap::new(),
        identities: HashMap::new(),
        artwork: None,
        tab: None,
    };
    let mut commands = Vec::new();
    let mut first = true;

    loop {
        let mut refresh = true;
        let mut shutdown = false;

        if !first {
            let timeout = if out.has_pending() {
                DELIVERY_RETRY
            } else {
                super::resource_poll(SAFETY_REFRESH.as_secs(), 15, 30)
            };
            match rx.recv_timeout(timeout) {
                Ok(m) => {
                    absorb(m, &mut commands, &mut shutdown);
                    // Collapse bursts, bounded so a chatty app can't starve us.
                    for _ in 0..MAX_COALESCE_ROUNDS {
                        match rx.recv_timeout(COALESCE) {
                            Ok(m) => absorb(m, &mut commands, &mut shutdown),
                            Err(_) => break,
                        }
                    }
                }
                // Only retrying delivery: no need to re-query Windows.
                Err(mpsc::RecvTimeoutError::Timeout) => refresh = !out.has_pending(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        first = false;
        if shutdown {
            break;
        }

        // Drain anything that raced in, then run commands before sampling state.
        loop {
            match rx.try_recv() {
                Ok(m) => absorb(m, &mut commands, &mut shutdown),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    shutdown = true;
                    break;
                }
            }
        }
        if !commands.is_empty() {
            refresh = true;
            for c in commands.drain(..) {
                worker.execute(c);
            }
        }
        if shutdown {
            break;
        }

        let alive = if refresh {
            out.offer(worker.refresh())
        } else {
            out.flush()
        };
        if !alive {
            break;
        }
    }
    // `worker`, `_manager_subs` drop here (unsubscribing), then `_com`.
}

pub(crate) fn inactive_channels() -> (Sender<Command>, Receiver<Option<NowPlaying>>) {
    let (tx, _) = mpsc::channel();
    let (_, rx) = mpsc::channel();
    (tx, rx)
}

pub fn spawn(ctx: eframe::egui::Context) -> (Sender<Command>, Receiver<Option<NowPlaying>>) {
    let (tx, public_commands) = mpsc::channel::<Command>();
    let (updates, rx) = mpsc::sync_channel(1);
    let (msg_tx, msg_rx) = mpsc::channel::<Msg>();

    // Merge the public command channel with WinRT events into one wait point.
    let forward = msg_tx.clone();
    std::thread::Builder::new()
        .name("smtc-commands".into())
        .spawn(move || {
            for command in public_commands {
                if forward.send(Msg::Command(command)).is_err() {
                    return;
                }
            }
            let _ = forward.send(Msg::Shutdown); // UI dropped its Sender
        })
        .expect("failed to spawn media command thread");

    std::thread::Builder::new()
        .name("smtc-media".into())
        .spawn(move || {
            run(
                msg_rx,
                msg_tx,
                Outbox {
                    updates,
                    ctx,
                    delivered: None,
                    pending: None,
                },
            )
        })
        .expect("failed to spawn media thread");
    (tx, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_toggle_uses_live_playback_state() {
        let ctl = Ctl::default();
        assert_eq!(plan(Action::Toggle, Some(true), ctl), Some(Op::Pause));
        assert_eq!(plan(Action::Toggle, Some(false), ctl), Some(Op::Play));
        assert_eq!(plan(Action::Toggle, None, ctl), None);
        assert_eq!(
            plan(
                Action::Toggle,
                None,
                Ctl {
                    toggle: true,
                    ..ctl
                }
            ),
            Some(Op::Toggle)
        );
    }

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

    #[test]
    fn artist_source_attribution_preserves_the_app_when_artist_is_long() {
        let fit = |s: &str| s.encode_utf16().count() <= 24;
        assert_eq!(
            fit_artist_source("Artist", "Spotify", fit),
            "Artist • Spotify"
        );
        let result = fit_artist_source(&"Long artist name ".repeat(20), "Spotify", fit);
        assert!(result.ends_with("… • Spotify") && fit(&result));
        assert_eq!(
            fit_artist_source("Artist", "Spotify", |s| s.chars().count() <= 7),
            "Spotify"
        );
        assert_eq!(
            fit_artist_source("Artist", "Spotify", |s| s.chars().count() <= 4),
            "Spo…"
        );
        let result = fit_artist_source(&"🎵".repeat(80), "Browser", fit);
        assert!(result.ends_with(" • Browser") && fit(&result) && !result.contains('�'));
        assert_eq!(
            fit_artist_source("", "Spotify", |_| true),
            "Unknown artist • Spotify"
        );
        assert_eq!(
            fit_artist_source("Artist", "", |_| true),
            "Artist • Unknown app"
        );
    }

    #[test]
    fn source_activation_prefers_exact_app_identity_and_rejects_unrelated_apps() {
        let media = NowPlaying {
            source_id: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
            ..Default::default()
        };
        let mut window = crate::types::AppWindow {
            hwnd: 1,
            owner_pid: 1,
            owner_thread: 1,
            monitor_handle: 1,
            current_desktop: true,
            title: "Spotify".into(),
            exe: "C:\\Apps\\spotify.exe".into(),
            app_id: Some("another.Package_123!App".into()),
            minimized: false,
        };
        assert_eq!(media.window_match_rank(&window), 0);
        window.app_id = None;
        assert_eq!(media.window_match_rank(&window), 1);
        window.app_id = Some(media.source_id.to_lowercase());
        assert_eq!(media.window_match_rank(&window), 2);
        assert_eq!(
            media.launcher_match_rank(Path::new(
                "shell:AppsFolder\\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"
            )),
            2
        );
        assert_eq!(
            media.launcher_match_rank(Path::new("C:\\Apps\\spotify.exe")),
            1
        );
        assert_eq!(
            media.launcher_match_rank(Path::new("C:\\Apps\\not-spotify.exe")),
            0
        );
        assert_eq!(media.launcher_match_rank(Path::new("spotify.exe")), 0);
        assert_eq!(
            media.launcher_match_rank(Path::new(r"\\server\share\spotify.exe")),
            0
        );
        assert_eq!(
            media.registered_shell_target().unwrap(),
            Path::new("shell:AppsFolder\\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify")
        );
        for id in [
            "",
            "../Spotify",
            "shell:AppsFolder\\Other!App",
            "C:\\Apps\\spotify.exe",
            "spotify.exe -arg",
            "abc..def",
            "http://example.com",
        ] {
            let media = NowPlaying {
                source_id: id.into(),
                ..Default::default()
            };
            assert!(media.registered_shell_target().is_none(), "{id}");
        }
    }

    #[test]
    fn known_sources_match_full_paths_and_reject_lookalikes() {
        assert_eq!(
            known_source("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe").map(|k| k.0),
            Some("VLC")
        );
        assert_eq!(
            known_source("AppleInc.iTunes_nzyj5cx40ttqa!iTunes").map(|k| k.0),
            Some("iTunes")
        );
        assert!(known_source("my-chrome-clone").is_none());
        assert!(known_source("").is_none());
    }

    #[test]
    fn unknown_package_ids_never_become_display_names() {
        assert_eq!(
            fallback_source_name("Some.Vendor.App_abc123!App"),
            "Media player"
        );
    }

    #[test]
    fn play_pause_is_idempotent_when_state_is_known() {
        let ctl = Ctl::default();
        assert_eq!(plan(Action::Play, Some(true), ctl), None);
        assert_eq!(plan(Action::Pause, Some(false), ctl), None);
        assert_eq!(plan(Action::Play, Some(false), ctl), Some(Op::Play));
        assert_eq!(plan(Action::Pause, Some(true), ctl), Some(Op::Pause));
        // Unknown status: just send the request.
        assert_eq!(plan(Action::Play, None, ctl), Some(Op::Play));
        assert_eq!(plan(Action::Pause, None, ctl), Some(Op::Pause));
    }

    #[test]
    fn toggle_only_players_get_toggle() {
        let toggle_only = Ctl {
            toggle: true,
            play: false,
            pause: false,
        };
        assert_eq!(
            plan(Action::Play, Some(false), toggle_only),
            Some(Op::Toggle)
        );
        assert_eq!(
            plan(Action::Pause, Some(true), toggle_only),
            Some(Op::Toggle)
        );
        // Without a known state, toggling could invert the user's intent.
        assert_eq!(plan(Action::Play, None, toggle_only), Some(Op::Play));
        // Players with real play/pause keep using them even if toggle exists.
        let both = Ctl {
            toggle: true,
            play: true,
            pause: true,
        };
        assert_eq!(plan(Action::Play, Some(false), both), Some(Op::Play));
    }

    #[test]
    fn skips_are_always_forwarded() {
        let ctl = Ctl::default();
        assert_eq!(plan(Action::Next, Some(false), ctl), Some(Op::Next));
        assert_eq!(plan(Action::Previous, None, ctl), Some(Op::Previous));
    }
}
