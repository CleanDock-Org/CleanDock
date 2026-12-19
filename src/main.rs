#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(not(windows))]
compile_error!("CleanDock targets Windows only (build with --target x86_64-pc-windows-msvc).");

mod app;
mod bus;
mod controls;
mod dock_features;
mod file_search;
mod geometry;
mod platform;
mod settings;
mod taskbar_visibility_state;
mod types;
mod update_state;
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
fn shutdown() {
    platform::win_key::stop();
    platform::appbar::unregister();
    if let Err(e) = platform::taskbar::restore() {
        tracing::warn!("taskbar restore failed: {e}");
    }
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
    if has_flag("--prepare-maintenance") {
        return platform::maintenance::prepare();
    }
    if has_flag("--restore-taskbar") {
        if acquire_instance(30) {
            return platform::taskbar::restore();
        }
        anyhow::bail!("Close CleanDock before restoring the Windows taskbar");
    }
    if has_flag("--wait-for-instance") {
        if !acquire_instance(100) {
            tracing::info!("previous instance still running; exiting");
            return Ok(());
        }
        // Legacy 0.4.x ZIP updater may have renamed its executable.
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(exe.with_file_name("cleandock.old.exe"));
        }
    } else if !platform::single_instance() {
        return Ok(());
    }
    platform::maintenance::register()?;
    let logon_start = has_flag("--startup");
    let deferred_recovery = logon_start && platform::taskbar::shell_handle().is_none();
    let recovery = if deferred_recovery {
        Ok(())
    } else {
        platform::taskbar::recover()
    }; // undo previous crash
    if let Err(e) = &recovery {
        tracing::warn!("Taskbar recovery incomplete: {e}");
    }

    std::panic::set_hook(Box::new(|info| {
        platform::win_key::set_enabled(false);
        platform::taskbar_visibility::deactivate();
        // A worker may have panicked while holding a recovery lock. Do not
        // synchronously acquire that same lock in the panic hook.
        let _ = std::thread::Builder::new()
            .name("cleandock-panic-restore".into())
            .spawn(|| {
                platform::appbar::unregister();
                let _ = platform::taskbar::restore();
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

    let safe_mode = has_flag("--safe-mode");
    let (mut settings, load_outcome) = Settings::load_detailed();
    if let Some(message) = load_outcome.user_message() {
        tracing::warn!("{message}");
    }
    // An unreadable file (locked, permissions) is not known to be corrupt, so
    // never replace it with defaults at startup.
    let settings_unreadable = matches!(load_outcome, settings::LoadOutcome::Unreadable(_));
    controls::set_diagnostic_logging(settings.diagnostic_logging);
    platform::set_resource_mode(settings.low_resource_mode, false);
    if safe_mode {
        settings.mode = settings::Mode::Floating;
        settings.avoid_window_overlap = false;
        settings.intelligent_hide = false;
        settings.fullscreen_hide = false;
        settings.animations = false;
        settings.auto_check_updates = false;
        settings.show_notification_badges = false;
        settings.show_recent_apps = false;
        settings.show_minimized_windows = false;
        settings.show_recycle_bin = false;
        settings.folder_stacks = false;
        settings.spring_loaded_folders = false;
        settings.show_media = false;
        settings.compact_rendering = false;
    }
    // Saving can flush to disk; defer it off the logon critical path.
    // Existing files are written by the app on changes and clean exit.
    if !logon_start && !safe_mode && !settings_unreadable {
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
    platform::win_key::spawn(tx.clone());
    let audio_tx = platform::audio::spawn(tx.clone());
    let radio_tx = platform::radios::spawn(tx.clone());
    let brightness_tx = platform::brightness::spawn(tx.clone());
    let icon_tx = platform::icons::spawn(tx.clone());
    let wifi_tx = platform::wifi::spawn(tx.clone());
    let bluetooth_tx = platform::bluetooth::spawn(tx.clone());
    let launcher_tx = platform::launcher::spawn(tx.clone());
    let file_search_tx = platform::file_search::spawn(tx.clone());

    if logon_start {
        platform::autostart::wait_for_explorer();
        if deferred_recovery && platform::taskbar::shell_handle().is_some() {
            if let Err(e) = platform::taskbar::recover() {
                let _ = tx.send(Event::Notice(format!("Taskbar recovery incomplete: {e}")));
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
    let manual_launch = !logon_start && !has_flag("--wait-for-instance");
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
    shutdown();
    if let Some(watcher) = theme_watcher {
        watcher.stop();
    }
    drop(rt);
    result
}
