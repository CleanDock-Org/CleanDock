#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(not(windows))]
compile_error!("CleanDock targets Windows only (build with --target x86_64-pc-windows-msvc).");

mod app;
mod bus;
mod controls;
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
use settings::{Mode, Settings};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    // Used by the uninstaller so a removed CleanDock never leaves the Windows taskbar hidden.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--watch-taskbar") {
        if let Some(pid) = args.get(2).and_then(|p| p.parse::<u32>().ok()) {
            platform::taskbar::watch_parent(pid);
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--prepare-maintenance") {
        return platform::maintenance::prepare();
    }
    if args.iter().any(|a| a == "--restore-taskbar") {
        for _ in 0..30 {
            if platform::single_instance() {
                return platform::taskbar::restore();
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        anyhow::bail!("Close CleanDock before restoring the Windows taskbar");
    }
    if args.iter().any(|a| a == "--wait-for-instance") {
        let mut acquired = false;
        for _ in 0..100 {
            if platform::single_instance() {
                acquired = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if !acquired {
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
    let recovery = platform::taskbar::recover(); // undo a previous crash that left the taskbar hidden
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
    let mut settings = Settings::load();
    if recovery.is_err() {
        settings.mode = Mode::Floating;
    }
    let _ = settings.save();
    if settings.mode == Mode::Replacement {
        if let Err(e) = platform::taskbar::hide() {
            tracing::warn!("replacement unavailable: {e}");
            settings.mode = Mode::Floating;
            let _ = settings.save();
        }
    }

    let tx = bus.sender();
    if let Err(e) = &recovery {
        let _ = tx.send(Event::Notice(format!("Taskbar recovery incomplete: {e}. Close CleanDock and run --restore-taskbar if needed.")));
    }
    platform::taskbar_visibility::spawn(tx.clone());
    platform::winwatch::spawn(tx.clone());
    platform::power::spawn(tx.clone());
    platform::net::spawn(tx.clone());
    platform::theme::spawn(tx.clone());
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
    platform::win_key::stop();
    platform::appbar::unregister();
    let _ = platform::taskbar::restore();
    result
}