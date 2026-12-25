//! Dock update orchestration, background checks and safe installer launch.
use super::*;
use crate::updater;

impl DockApp {
    pub(super) fn find_rollback(&mut self, _ctx: &Context) {
        if self.update.busy() || self.safe_mode || !platform::standalone_distribution() {
            self.notify(
                "Rollback is only available in a normal standalone session with no update running."
                    .into(),
            );
            return;
        }
        if !self.confirm_system_change("Find an earlier release",
            "Older builds may have security or compatibility issues. Pause automatic update checks and find a previous stable installer? Nothing installs until you approve it.") {
            return;
        }
        self.settings.auto_check_updates = false;
        if let Err(error) = self.settings.save() {
            self.notify(format!(
                "Failed · Could not save rollback preference: {error}"
            ));
            return;
        }
        self.save_at = None;
        self.save_notice = false;
        self.retry_release = None;
        self.update = UpdateStatus::Checking;
        self.settings_tab = controls::SettingsTab::Updates;
        self.open_panel(true);
        let tx = self.bus_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::UpdateStatus(updater::previous_stable()));
        });
    }

    pub(super) fn check_updates(&mut self) {
        if !platform::standalone_distribution() {
            self.notify("Updates are managed by your package distribution.".into());
            return;
        }
        if self.update.busy() || self.safe_mode || REPO.is_empty() {
            return;
        }
        if let Some(last) = self.last_update_request {
            let remaining = Duration::from_secs(30).saturating_sub(last.elapsed());
            if !remaining.is_zero() {
                let seconds = remaining.as_millis().div_ceil(1000);
                let message = format!(
                    "Update check cooldown: wait {seconds} seconds before checking again. This protects against excessive requests."
                );
                self.notify(format!("Failed · {message}"));
                // Keep a previously verified available release actionable.
                if !matches!(self.update, UpdateStatus::Available(_))
                    && self.retry_release.is_none()
                {
                    self.update = UpdateStatus::Failed(message);
                }
                return;
            }
        }
        self.retry_release = None;
        self.update = UpdateStatus::Checking;
        self.update_at = Instant::now();
        self.last_update_request = Some(self.update_at);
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
        if self.safe_mode || !platform::standalone_distribution() {
            self.notify("Failed · Standalone updates are unavailable in this session.".into());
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
        let rollback = semver::Version::parse(&release.version)
            .ok()
            .zip(semver::Version::parse(env!("CARGO_PKG_VERSION")).ok())
            .is_some_and(|(target, current)| target < current);
        if !self.confirm_system_change(
            if rollback { "Install earlier DesktopUI release" } else { "Install DesktopUI update" },
            &if rollback {
                format!("Download and verify DesktopUI {}? This is a downgrade. Your settings may not be compatible; automatic checks remain paused until you enable them.", release.version)
            } else {
                format!("Download and verify DesktopUI {}, back up preferences, and open setup to update the installed application?", release.version)
            },
        ) {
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
            let backup = if rollback {
                preferences
                    .preserve_before_rollback()
                    .and_then(|_| preferences.backup_before_update())
            } else {
                preferences.backup_before_update()
            };
            if let Err(e) = backup {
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
        if self.safe_mode
            || !self.settings.auto_check_updates
            || REPO.is_empty()
            || !platform::standalone_distribution()
        {
            return;
        }
        if self.update_at.elapsed() >= Duration::from_secs(3 * 60) {
            if !self.update.busy() && self.retry_release.is_none() {
                self.check_updates();
            }
            self.update_at = Instant::now();
        }
    }
}
