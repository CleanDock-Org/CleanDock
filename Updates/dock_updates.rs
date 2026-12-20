//! Dock update orchestration, background checks and safe installer launch.
use super::*;
use crate::updater;

impl DockApp {
    pub(super) fn check_updates(&mut self) {
        if self.update.busy() || self.safe_mode || REPO.is_empty() {
            return;
        }
        self.retry_release = None;
        self.update = UpdateStatus::Checking;
        self.update_at = Instant::now();
        let tx = self.bus_tx.clone();
        let beta = self.settings.beta_updates;
        std::thread::spawn(move || {
            let result = if beta {
                updater::check_beta()
            } else {
                updater::check()
            };
            let _ = tx.send(Event::UpdateStatus(result));
        });
    }
    pub(super) fn install_update(&mut self) {
        if self.safe_mode {
            self.notify("Failed · Updates are disabled in safe mode.".into());
            return;
        }
        let UpdateStatus::Available(release) = self.update.clone() else {
            return;
        };
        let valid = semver::Version::parse(&release.version)
            .ok()
            .is_some_and(|v| self.settings.beta_updates || v.pre.is_empty());
        if !valid {
            self.notify("Failed · Release is not on the selected update channel.".into());
            return;
        }
        self.retry_release = Some(release.clone());
        self.update = UpdateStatus::Downloading {
            release: release.clone(),
            received: 0,
            total: release.setup_size,
        };
        let tx = self.bus_tx.clone();
        self.cancel_update = Arc::new(AtomicBool::new(false));
        let cancelled = self.cancel_update.clone();
        let preferences = self.settings.clone();
        std::thread::spawn(move || {
            if let Err(e) = preferences.backup_before_update() {
                let _ = tx.send(Event::UpdateStatus(UpdateStatus::Failed(format!(
                    "Settings backup failed; update not started: {e}"
                ))));
                return;
            }
            updater::install(release, &cancelled, |status| {
                let _ = tx.send(Event::UpdateStatus(status));
            })
        });
    }
    pub(super) fn retry_update(&mut self) {
        if self.safe_mode || !matches!(self.update, UpdateStatus::Failed(_)) {
            return;
        }
        if let Some(release) = self.retry_release.clone() {
            // Reuse the same verified-download pipeline. No cached executable
            // is launched and the release/channel checks still run.
            self.update = UpdateStatus::Available(release);
            self.install_update();
        } else {
            self.check_updates();
        }
    }
    pub(super) fn open_updates(&mut self, _ctx: &Context) {
        self.settings_tab = controls::SettingsTab::Updates;
        self.open_panel(true);
        if matches!(self.update, UpdateStatus::Idle) {
            self.check_updates();
        }
    }
    pub(super) fn handle_update_timer(&mut self, _ctx: &Context) {
        if self.safe_mode || !self.settings.auto_check_updates || REPO.is_empty() {
            return;
        }
        if self.update_at.elapsed() >= Duration::from_secs(2 * 60) {
            if !self.update.busy()
                && !matches!(self.update, UpdateStatus::Available(_))
                && self.retry_release.is_none()
            {
                self.check_updates();
            }
            self.update_at = Instant::now();
        }
    }
}
