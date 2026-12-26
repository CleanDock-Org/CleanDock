//! Shared update/downloader view model. No network or Windows APIs.

/// A published, verified-in-principle GitHub release that can be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Bare semver, e.g. `1.2.3` (no leading `v`).
    pub version: String,
    /// Git tag as published, e.g. `v1.2.3`.
    pub tag: String,
    /// Installer asset file name, e.g. `DesktopUI-Setup-1.2.3.exe`.
    pub setup_name: String,
    /// Expected installer size in bytes, from the release metadata.
    pub setup_size: u64,
    /// GitHub's `sha256:<hex>` asset digest, when the API provides one.
    pub digest: Option<String>,
    /// Human-readable GitHub release notes (displayed as plain text).
    pub notes: String,
}

/// Where the update flow currently is.
///
/// Typical path: `Idle → Checking → Available → Downloading → InstallerOpen →
/// Finished`. `Current`, `Unconfigured` and `Failed` end a check early, and
/// `Cancelling` is entered from `Downloading` when the user backs out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    /// Already on the newest stable release.
    Current,
    /// A newer stable release exists.
    Available(Release),
    Downloading {
        release: Release,
        received: u64,
        total: u64,
    },
    Cancelling,
    /// The verified installer is running; the user is in its wizard.
    InstallerOpen,
    Finished(String),
    Failed(String),
    /// No valid GitHub repository was compiled in.
    Unconfigured,
}

impl Status {
    /// True while work is in flight, so the UI should disable "Check" and similar.
    pub fn busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Cancelling | Self::InstallerOpen
        )
    }

    /// Download progress in `0.0..=1.0`, only while downloading.
    pub fn progress(&self) -> Option<f32> {
        if let Self::Downloading {
            received, total, ..
        } = self
        {
            Some((*received as f64 / (*total).max(1) as f64).min(1.) as f32)
        } else {
            None
        }
    }
}

// Convenience accessors for UI code. Not every binary that shares this module
// uses them, so they are exempt from the dead-code lint.
#[allow(dead_code)]
impl Status {
    /// The release this status is about, if any.
    pub fn release(&self) -> Option<&Release> {
        match self {
            Self::Available(release) | Self::Downloading { release, .. } => Some(release),
            _ => None,
        }
    }

    /// Cancelling only makes sense while bytes are downloading; once the
    /// verified installer has started, the installer's own wizard owns cancel.
    pub fn can_cancel(&self) -> bool {
        matches!(self, Self::Downloading { .. })
    }
}

// `owner/repository` with GitHub-legal characters. Mirrors the runtime check in
// the downloader so a bad value is caught at compile time instead. (Some rustc
// versions don't count the use inside the `const _` assert below.)
#[allow(dead_code)]
const fn valid_repo_part(b: &[u8], start: usize, end: usize) -> bool {
    if start >= end {
        return false;
    }
    if end - start == 1 && b[start] == b'.' {
        return false;
    }
    if end - start == 2 && b[start] == b'.' && b[start + 1] == b'.' {
        return false;
    }
    let mut i = start;
    while i < end {
        let c = b[i];
        if !(c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-') {
            return false;
        }
        i += 1;
    }
    true
}

#[allow(dead_code)]
pub(crate) const fn is_valid_repo(repo: &str) -> bool {
    let b = repo.as_bytes();
    let mut slash = 0;
    let mut slashes = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' {
            slashes += 1;
            slash = i;
        }
        i += 1;
    }
    slashes == 1 && valid_repo_part(b, 0, slash) && valid_repo_part(b, slash + 1, b.len())
}

pub const REPO: &str = match option_env!("DESKTOPUI_UPDATE_REPO") {
    Some(repo) => repo,
    None => "DesktopUI-Team/DesktopUI",
};

// An empty value is allowed (it means "Unconfigured"); anything else must be a
// well-formed `owner/repository`, e.g. not a URL.
const _: () = assert!(
    REPO.is_empty() || is_valid_repo(REPO),
    "DESKTOPUI_UPDATE_REPO must be `owner/repository` (not a URL)"
);

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release {
            version: "1.2.3".into(),
            tag: "v1.2.3".into(),
            setup_name: "DesktopUI-Setup-1.2.3.exe".into(),
            setup_size: 100,
            digest: None,
            notes: String::new(),
        }
    }

    fn downloading(received: u64, total: u64) -> Status {
        Status::Downloading {
            release: release(),
            received,
            total,
        }
    }

    #[test]
    fn starts_idle() {
        assert_eq!(Status::default(), Status::Idle);
    }

    #[test]
    fn busy_only_while_work_is_in_flight() {
        for busy in [
            Status::Checking,
            downloading(0, 1),
            Status::Cancelling,
            Status::InstallerOpen,
        ] {
            assert!(busy.busy(), "{busy:?}");
        }
        for idle in [
            Status::Idle,
            Status::Current,
            Status::Available(release()),
            Status::Finished(String::new()),
            Status::Failed(String::new()),
            Status::Unconfigured,
        ] {
            assert!(!idle.busy(), "{idle:?}");
        }
    }

    #[test]
    fn progress_is_clamped_and_only_while_downloading() {
        assert_eq!(Status::Idle.progress(), None);
        assert_eq!(Status::Available(release()).progress(), None);
        assert_eq!(downloading(0, 0).progress(), Some(0.0)); // no divide-by-zero
        assert_eq!(downloading(50, 100).progress(), Some(0.5));
        assert_eq!(downloading(100, 100).progress(), Some(1.0));
        assert_eq!(downloading(500, 100).progress(), Some(1.0)); // overshoot clamps
        assert_eq!(downloading(u64::MAX, 1).progress(), Some(1.0));
    }

    #[test]
    fn release_and_cancel_accessors() {
        assert_eq!(Status::Available(release()).release(), Some(&release()));
        assert_eq!(downloading(1, 2).release(), Some(&release()));
        assert_eq!(Status::Current.release(), None);
        assert!(downloading(1, 2).can_cancel());
        assert!(!Status::Cancelling.can_cancel());
        assert!(!Status::InstallerOpen.can_cancel());
    }

    #[test]
    fn repo_validation_matches_the_downloader() {
        for good in ["owner/DesktopUI", "a/b", "A-b_c.d/e.f-g_h"] {
            assert!(is_valid_repo(good), "{good}");
        }
        for bad in [
            "",
            "owner",
            "https://github.com/a/b",
            "../repo",
            "./repo",
            "a/..",
            "a/b/c",
            "a/b?x",
            "a/",
            "/b",
            "a b/c",
        ] {
            assert!(!is_valid_repo(bad), "{bad}");
        }
    }

    #[test]
    fn compiled_repo_is_empty_or_valid() {
        assert!(REPO.is_empty() || is_valid_repo(REPO));
    }
}
