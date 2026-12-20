#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(not(windows))]
compile_error!("CleanDock targets Windows only (build with --target x86_64-pc-windows-msvc).");

mod app;
mod bus;
mod controls;
mod dock_features;
mod geometry;
mod platform;
mod search_ranking;
mod settings;
#[path = "ui/settings_catalog.rs"]
mod settings_catalog;
mod shortcuts;
mod startup_health;
mod taskbar_visibility_state;
mod types;
#[path = "../Updates/update_state.rs"]
mod update_state;
#[path = "../Updates/updater.rs"]
mod updater;
mod win_key_state;

use bus::{Bus, Event};
use eframe::egui;
use settings::Settings;
use std::time::Duration;

const INSTANCE_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Try to become the single running instance, retrying while a predecessor exits.
fn acquire_instance(attempts: u32) -> bool {
    for _ in 0..attempts {
        if platform::single_instance() {
            return true;
        }
        std::thread::sleep(INSTANCE_RETRY_DELAY);
    }
    false
}

/// Persist settings, logging instead of silently dropping failures.
fn persist(settings: &Settings) {
    if let Err(e) = settings.save() {
        tracing::warn!("could not save settings: {e}");
    }
}

/// Undo everything that could leave the desktop in a modified state.
fn shutdown() -> anyhow::Result<()> {
    platform::win_key::stop();
    platform::appbar::unregister();
    platform::taskbar::restore_with_retry(3)
}

fn main() -> anyhow::Result<()> {
    controls::start_measurement();
    tracing_subscriber::fmt::init();
    let args: Vec<String> = std::env::args().collect();
    let has_flag = |name: &str| args.iter().skip(1).any(|a| a == name);

    // Used by the uninstaller so a removed CleanDock never leaves the Windows taskbar hidden.
    if args.get(1).map(String::as_str) == Some("--watch-taskbar") {
        let pid = args
            .get(2)
            .and_then(|p| p.parse::<u32>().ok())
            .ok_or_else(|| anyhow::anyhow!("--watch-taskbar requires a numeric process id"))?;
        platform::taskbar::watch_parent(pid);
        return Ok(());
    }
    if has_flag("--enable-startup") {
        return platform::autostart::set(true);
    }
    if has_flag("--disable-startup") {
        return platform::autostart::set(false);
    }
    if has_flag("--prepare-upgrade") {
        platform::maintenance::prepare()?;
        return Settings::backup_saved_profile();
    }
    if has_flag("--prepare-maintenance") {
        return platform::maintenance::prepare();
    }
    if has_flag("--restore-taskbar") {
        if acquire_instance(30) {
            return platform::taskbar::restore_with_retry(3);
        }
        anyhow::bail!("Close CleanDock before restoring the Windows taskbar");
    }
    if has_flag("--wait-for-instance") {
        // The installer launches us shortly before its process exits.
        // Wait for the setup mutex to disappear instead of racing file replacement.
        for _ in 0..300 {
            if !platform::setup_active() {
                break;
            }
            std::thread::sleep(INSTANCE_RETRY_DELAY);
        }
        if platform::setup_active() || !acquire_instance(100) {
            tracing::info!("previous instance still running; exiting");
            return Ok(());
        }
        // Legacy 0.4.x ZIP updater may have renamed its executable.
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(exe.with_file_name("cleandock.old.exe"));
        }
    } else if platform::setup_active() || !acquire_instance(10) {
        // A healthy dock already owns the desktop. A short retry also covers
        // the previous instance's watchdog completing taskbar restoration.
        tracing::info!("Another CleanDock instance owns the desktop");
        return Ok(());
    }
    let automatic_safe_mode = startup_health::begin(Settings::path().exists());
    platform::maintenance::register()?;
    let logon_start = has_flag("--startup");
    let deferred_recovery = logon_start && platform::taskbar::shell_handle().is_none();
    let recovery = if deferred_recovery {
        Ok(())
    } else {
        platform::taskbar::restore_with_retry(if platform::taskbar::recovery_pending() {
            3
        } else {
            1
        })
    }; // undo previous crash
    if let Err(e) = &recovery {
        tracing::warn!("Taskbar recovery incomplete: {e}");
    }

    std::panic::set_hook(Box::new(|info| {
        startup_health::mark_panicked();
        platform::win_key::set_enabled(false);
        platform::taskbar_visibility::deactivate();
        // A worker may have panicked while holding a recovery lock. Do not
        // synchronously acquire that same lock in the panic hook.
        let _ = std::thread::Builder::new()
            .name("cleandock-panic-restore".into())
            .spawn(|| {
                platform::appbar::unregister();
                if let Err(error) = platform::taskbar::restore_with_retry(3) {
                    tracing::warn!("Panic taskbar recovery incomplete: {error}");
                }
            });
        tracing::error!("CleanDock panic: {info}");
        eprintln!("CleanDock panic: {info}");
    }));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let handle = rt.handle().clone();
    let bus = Bus::new();
    // Receivers must exist before any worker can publish its initial state.
    let rx = bus.subscribe();

    let requested_safe_mode = has_flag("--safe-mode") || automatic_safe_mode || recovery.is_err();
    let (mut settings, load_outcome) = if requested_safe_mode {
        (Settings::load_read_only(), settings::LoadOutcome::Loaded)
    } else {
        Settings::load_detailed()
    };
    let first_profile = matches!(&load_outcome, settings::LoadOutcome::Missing);
    let load_message = load_outcome.user_message();
    if let Some(message) = &load_message {
        tracing::warn!("{message}");
    }
    let mut safe_mode = requested_safe_mode || load_outcome.requires_read_only();
    controls::set_diagnostic_logging(settings.diagnostic_logging);
    if safe_mode {
        settings.apply_safe_mode();
    }
    platform::set_resource_mode(settings.low_resource_mode, false);
    // Saving can flush to disk; defer it off the logon critical path.
    // Existing files are written by the app on changes and clean exit.
    if !logon_start && !safe_mode {
        persist(&settings);
    }
    let _ = std::thread::Builder::new()
        .name("cleandock-temp-sweep".into())
        .spawn(updater::sweep_stale_installers);
    // Start the catalogue and system workers while Explorer initializes.
    // No fixed post-logon delay, nor any administrator-only startup action.
    let migration_tx = bus.sender();
    let _ = std::thread::Builder::new()
        .name("cleandock-startup-migration".into())
        .spawn(move || {
            if let Err(e) = platform::autostart::migrate() {
                let message = format!("Could not migrate startup to Task Scheduler: {e}. The existing startup entry was kept.");
                tracing::warn!("{message}");
                let _ = migration_tx.send(Event::Notice(message));
            }
        });

    let tx = bus.sender();
    if let Some(message) = load_message {
        let _ = tx.send(Event::Notice(message));
    }
    if safe_mode {
        let _ = tx.send(Event::Notice("Recovery: Safe mode is active. Preferences are read-only and taskbar replacement is disabled.".into()));
    }
    // Validate embedded artwork off the rendering thread. Missing art uses the
    // existing local fallback rather than breaking the dock or downloading icons.
    let art_tx = tx.clone();
    let _ = std::thread::Builder::new().name("cleandock-artwork-check".into()).spawn(move || {
        let missing = controls::invalid_embedded_artwork();
        if !missing.is_empty() {
            let _ = art_tx.send(Event::Notice(format!("Failed · Built-in artwork: {}. Reinstall a verified CleanDock release; fallback icons are active.", missing.join(", "))));
        }
    });
    if let Err(e) = &recovery {
        if platform::taskbar::shell_handle().is_some() {
            let _ = tx.send(Event::Notice(format!(
                "Taskbar recovery incomplete: {e}. Close CleanDock and run --restore-taskbar if needed."
            )));
        }
    }
    platform::taskbar_visibility::spawn(tx.clone());
    platform::winwatch::spawn(tx.clone());
    platform::power::spawn(tx.clone());
    platform::net::spawn(tx.clone());
    let theme_watcher = platform::theme::spawn(tx.clone());
    platform::clickaway::spawn(tx.clone());
    platform::win_key::set_shortcuts(settings.shortcuts);
    platform::win_key::spawn(tx.clone());
    let audio_tx = platform::audio::spawn(tx.clone());
    let radio_tx = platform::radios::spawn(tx.clone());
    let brightness_tx = platform::brightness::spawn(tx.clone());
    let icon_tx = platform::icons::spawn(tx.clone());
    let wifi_tx = platform::wifi::spawn(tx.clone());
    let bluetooth_tx = platform::bluetooth::spawn(tx.clone());
    let launcher_tx = platform::launcher::spawn(tx.clone());
    let file_search_tx = platform::file_search::spawn(tx.clone());

    // Open the dock promptly. Replacement and Floating recovery are retried
    // by the existing UI recovery paths once Explorer is available.
    if logon_start {
        if deferred_recovery && platform::taskbar::shell_handle().is_some() {
            if let Err(e) = platform::taskbar::recover() {
                safe_mode = true;
                settings.apply_safe_mode();
                let _ = tx.send(Event::Notice(format!(
                    "Taskbar recovery incomplete: {e}. Safe mode is active."
                )));
            }
        }
    }
    controls::record_workers_ready();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_inner_size([520.0, 220.0]),
        ..Default::default()
    };
    let manual_launch = !logon_start && (!has_flag("--wait-for-instance") || first_profile);
    let result = eframe::run_native(
        "CleanDock",
        opts,
        Box::new(move |cc| {
            let a = app::DockApp::new(
                cc,
                handle,
                bus,
                rx,
                settings,
                safe_mode,
                manual_launch,
                icon_tx,
                audio_tx,
                radio_tx,
                brightness_tx,
                wifi_tx,
                bluetooth_tx,
                launcher_tx,
                file_search_tx,
            )?;
            Ok(Box::new(a))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"));
    let restored = shutdown();
    if restored.is_ok() && result.is_ok() {
        startup_health::clean_exit();
    }
    if let Err(error) = &restored {
        tracing::warn!("Taskbar recovery remains pending: {error}");
    }
    if let Some(watcher) = theme_watcher {
        watcher.stop();
    }
    drop(rt);
    result.and(restored)
}
