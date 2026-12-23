//! Per-version startup crash detection and upgrade acknowledgement.
//! This stores only version strings and a bounded attempt counter, not logs
//! or user preferences. The main single-instance lock serializes updates.
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FAILURE_LIMIT: u8 = 2;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    tracking_revision: u8,
    attempt_version: String,
    unfinished_starts: u8,
    newest_seen_version: String,
    pending_whats_new: String,
    session_open: bool,
}

#[derive(Default)]
struct Session {
    state: State,
    automatic_safe_mode: bool,
    marked_healthy: bool,
    // A failed read/write disables rewriting the state during this session.
    writable: bool,
}

static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();
static PANICKED: AtomicBool = AtomicBool::new(false);

fn session() -> &'static Mutex<Session> {
    SESSION.get_or_init(|| Mutex::new(Session::default()))
}

fn path() -> std::path::PathBuf {
    crate::settings::dir().join("runtime-health.toml")
}

fn persist(state: &State) -> anyhow::Result<()> {
    let text = toml::to_string(state)?;
    crate::settings::write_atomic(&path(), text.as_bytes())
}

fn newer(current: &str, previous: &str) -> bool {
    match (
        semver::Version::parse(current),
        semver::Version::parse(previous),
    ) {
        (Ok(current), Ok(previous)) => current > previous,
        _ => false,
    }
}

impl State {
    fn begin(&mut self, version: &str, existing_profile: bool) -> bool {
        if self.attempt_version != version {
            self.attempt_version = version.to_owned();
            self.unfinished_starts = 0;
        }
        let safe = self.unfinished_starts >= FAILURE_LIMIT;
        self.unfinished_starts = self
            .unfinished_starts
            .saturating_add(1)
            .min(FAILURE_LIMIT + 1);
        if self.newest_seen_version.is_empty() {
            // The first tracking-capable release can recognize an existing
            // installation by its saved profile. A fresh profile gets Welcome.
            if existing_profile {
                self.pending_whats_new = version.to_owned();
            }
            self.newest_seen_version = version.to_owned();
        } else if newer(version, &self.newest_seen_version) {
            self.newest_seen_version = version.to_owned();
            self.pending_whats_new = version.to_owned();
        }
        safe
    }

    fn begin_session(&mut self, version: &str, existing_profile: bool) -> bool {
        // Windows can end a healthy session without calling the GUI exit hook.
        // Only repeated starts that never completed a frame count as failures.
        // Earlier builds counted an unclosed Windows session as a failure.
        // Migrate once rather than inheriting their false failure counts.
        if self.tracking_revision != 1 {
            self.unfinished_starts = 0;
            self.tracking_revision = 1;
        }
        let safe = self.begin(version, existing_profile);
        self.session_open = true;
        safe
    }

    fn acknowledge(&mut self, version: &str) {
        if self.pending_whats_new == version {
            self.pending_whats_new.clear();
        }
    }
}

/// Call only after acquiring the dock's single-instance lock, before starting
/// desktop workers. The taskbar and profile protections are independent of
/// this best-effort diagnostic marker.
pub(crate) fn begin(existing_profile: bool) -> bool {
    let mut session = session().lock().unwrap_or_else(|e| e.into_inner());
    // `Err(true)`: the file's contents are corrupt, which is safe to replace.
    // `Err(false)`: it was refused by protected storage (link, size, I/O); leave it alone.
    let read = match crate::protected_storage::read_text(&path(), 4096) {
        Ok(text) => toml::from_str::<State>(&text).map_err(|_| true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(true),
        Err(_) => Err(false),
    };
    let state = match read {
        Ok(state) => state,
        Err(true) => {
            // Keep a copy for diagnosis, then start from a clean counter so one bad
            // write cannot trap the app in safe mode (which also disables updates).
            let backup = path().with_extension("toml.corrupt");
            if let Err(error) = crate::protected_storage::move_new(&path(), &backup) {
                tracing::warn!(%error, "Could not back up the unreadable startup health state");
            }
            tracing::warn!("Startup health state was corrupt and has been reset");
            State::default()
        }
        Err(false) => {
            session.automatic_safe_mode = true;
            tracing::warn!("Startup health state is unreadable; leaving it untouched in safe mode");
            return true;
        }
    };
    session.state = state;
    let safe = session.state.begin_session(VERSION, existing_profile);
    session.writable = match persist(&session.state) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "Startup health state could not be persisted");
            false
        }
    };
    if safe {
        tracing::warn!(
            version = VERSION,
            unfinished_starts = session.state.unfinished_starts,
            "Repeated unfinished startups triggered safe mode"
        );
    }
    session.automatic_safe_mode = safe;
    session.automatic_safe_mode
}

pub(crate) fn automatic_safe_mode() -> bool {
    session()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .automatic_safe_mode
}

pub(crate) fn whats_new_pending() -> bool {
    let session = session().lock().unwrap_or_else(|e| e.into_inner());
    session.writable && session.state.pending_whats_new == VERSION
}

pub(crate) fn acknowledge_whats_new() -> anyhow::Result<()> {
    let mut session = session().lock().unwrap_or_else(|e| e.into_inner());
    if !session.writable {
        anyhow::bail!("Startup state is read-only");
    }
    if session.state.pending_whats_new != VERSION {
        return Ok(());
    }
    let mut next = session.state.clone();
    next.acknowledge(VERSION);
    persist(&next)?;
    session.state = next;
    Ok(())
}

pub(crate) fn mark_panicked() {
    PANICKED.store(true, Ordering::Release);
}

pub(crate) fn panicked() -> bool {
    PANICKED.load(Ordering::Acquire)
}

fn mark_healthy(session: &mut Session) {
    if session.marked_healthy || !session.writable || panicked() {
        return;
    }
    let mut next = session.state.clone();
    next.unfinished_starts = 0;
    if let Err(e) = persist(&next) {
        tracing::warn!("Could not record healthy startup: {e}");
        session.writable = false;
    } else {
        session.state = next;
        session.marked_healthy = true;
    }
}

/// A completed dock frame confirms startup. Runtime health is monitored
/// separately; a healthy session ended by Windows is not a failed launch.
pub(crate) fn frame_completed() {
    let mut session = session().lock().unwrap_or_else(|e| e.into_inner());
    if session.marked_healthy || !session.writable || panicked() {
        return;
    }
    mark_healthy(&mut session);
}

/// A deliberate, successful UI exit is not a startup failure.
pub(crate) fn clean_exit() {
    let mut session = session().lock().unwrap_or_else(|e| e.into_inner());
    if session.writable && !panicked() {
        let mut next = session.state.clone();
        next.unfinished_starts = 0;
        next.session_open = false;
        match persist(&next) {
            Ok(()) => session.state = next,
            Err(error) => tracing::warn!("Could not record clean shutdown: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_shutdown_after_healthy_start_does_not_trigger_safe_mode() {
        let mut state = State::default();
        assert!(!state.begin_session("1.0.0", false));
        state.unfinished_starts = 0;
        assert!(!state.begin_session("1.0.0", true));
        state.unfinished_starts = 0;
        state.session_open = false;
        assert!(!state.begin_session("1.0.0", true));
    }

    #[test]
    fn old_crash_counter_is_migrated_once() {
        let mut state = State {
            attempt_version: "1.0.0".into(),
            unfinished_starts: 3,
            session_open: true,
            ..State::default()
        };
        assert!(!state.begin_session("1.0.0", true));
        assert_eq!(state.unfinished_starts, 1);
        assert!(!state.begin_session("1.0.0", true));
        assert!(state.begin_session("1.0.0", true));
    }

    #[test]
    fn repeated_incomplete_sessions_still_trigger_recovery() {
        let mut state = State::default();
        assert!(!state.begin_session("1.0.0", true));
        assert!(!state.begin_session("1.0.0", true));
        assert!(state.begin_session("1.0.0", true));
    }

    #[test]
    fn two_incomplete_attempts_trigger_safe_mode_only_for_that_version() {
        let mut s = State::default();
        assert!(!s.begin("1.0.0", false));
        assert!(!s.begin("1.0.0", false));
        assert!(s.begin("1.0.0", false));
        assert!(!s.begin("1.0.1", true));
        s.unfinished_starts = 0;
        assert!(!s.begin("1.0.1", true));
    }

    #[test]
    fn upgrade_is_pending_until_acknowledged_and_not_repeated_on_downgrade() {
        let mut s = State::default();
        s.begin("1.0.0", false);
        assert!(s.pending_whats_new.is_empty());
        s.begin("1.0.1", true);
        assert_eq!(s.pending_whats_new, "1.0.1");
        s.begin("1.0.1", true);
        assert_eq!(s.pending_whats_new, "1.0.1");
        s.acknowledge("1.0.1");
        s.begin("1.0.0", true);
        s.begin("1.0.1", true);
        assert!(s.pending_whats_new.is_empty());
        s.begin("1.1.0-beta.1", true);
        assert_eq!(s.pending_whats_new, "1.1.0-beta.1");
    }

    #[test]
    fn first_tracking_release_recognizes_existing_profile() {
        let mut s = State::default();
        s.begin("1.0.0", true);
        assert_eq!(s.pending_whats_new, "1.0.0");
    }
}
