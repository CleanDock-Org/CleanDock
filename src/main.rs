#[cfg(not(windows))]
compile_error!("CleanDock targets Windows only (build with --target x86_64-pc-windows-msvc).");

mod app;
mod bus;
mod platform;
mod settings;
mod types;
mod updater;

use bus::{Bus, Event};
use eframe::egui;
use settings::{Mode, Settings};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    // Used by the uninstaller so a removed CleanDock never leaves the Windows taskbar hidden.
    if std::env::args().any(|a| a == "--restore-taskbar") { platform::taskbar::restore(); return Ok(()); }
    if !platform::single_instance() { return Ok(()); }
    updater::cleanup_old();
    platform::taskbar::recover(); // undo a previous crash that left the taskbar hidden

    std::panic::set_hook(Box::new(|info| {
        platform::appbar::unregister();
        platform::taskbar::restore();
        eprintln!("CleanDock panic: {info}");
    }));

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let handle = rt.handle().clone();
    let bus = Bus::new();
    let settings = Settings::load();
    let _ = settings.save();
    if settings.mode == Mode::Replacement { platform::taskbar::hide(); }

    let tx = bus.sender();
    platform::winwatch::spawn(tx.clone());
    platform::power::spawn(tx.clone());
    platform::net::spawn(tx.clone());
    platform::theme::spawn(tx.clone());
    platform::clickaway::spawn(tx.clone());
    { let tx = tx.clone(); std::thread::spawn(move || { let _ = tx.send(Event::BatteryHealth(platform::battery::health_percent())); }); }
    let audio_tx = platform::audio::spawn(tx.clone());
    let radio_tx = platform::radios::spawn(tx.clone());
    let icon_tx = platform::icons::spawn(tx.clone());
    {
        let tx = tx.clone();
        std::thread::spawn(move || match updater::check() {
            Ok(Some(u)) => { let _ = tx.send(Event::UpdateAvailable(u)); }
            Ok(None) => {}
            Err(e) => tracing::debug!("update check failed: {e}"),
        });
    }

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
    eframe::run_native(
        "CleanDock",
        opts,
        Box::new(move |cc| {
            let a = app::DockApp::new(cc, handle, bus, settings, icon_tx, audio_tx, radio_tx)?;
            Ok(Box::new(a))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
