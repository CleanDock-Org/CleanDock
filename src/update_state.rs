//! Shared update/downloader view model. No network or Windows APIs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub setup_name: String,
    pub setup_size: u64,
    pub digest: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading {
        release: Release,
        received: u64,
        total: u64,
    },
    Cancelling,
    InstallerOpen,
    Finished(String),
    Failed(String),
    Unconfigured,
}
impl Status {
    pub fn busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Cancelling | Self::InstallerOpen
        )
    }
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

pub const REPO: &str = match option_env!("CLEANDOCK_UPDATE_REPO") {
    Some(repo) => repo,
    None => "Aidenthebest6789/CleanDock",
};
