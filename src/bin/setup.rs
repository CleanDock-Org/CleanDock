#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[allow(dead_code)]
#[path = "../platform/system/protected_storage.rs"]
mod protected_storage;
use eframe::egui::*;
use std::{
    io::{Read, Seek, SeekFrom, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};
const MARKER: &[u8; 8] = b"CDSETUP1";
fn install() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use sha2::{Digest, Sha256};
    let mut source = std::fs::File::open(std::env::current_exe()?)?;
    let end = source.seek(SeekFrom::End(0))?;
    anyhow::ensure!(end > 16, "Missing installer payload");
    source.seek(SeekFrom::End(-16))?;
    let mut size = [0; 8];
    let mut marker = [0; 8];
    source.read_exact(&mut size)?;
    source.read_exact(&mut marker)?;
    let size = u64::from_le_bytes(size);
    anyhow::ensure!(
        &marker == MARKER && size > 0 && size <= 150 * 1024 * 1024 && size < end - 16,
        "Invalid installer payload"
    );
    source.seek(SeekFrom::Start(end - 16 - size))?;
    let dir = std::env::temp_dir().join(format!(
        "DesktopUI-setup-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let _temp_guard = protected_storage::directory(&std::env::temp_dir(), false)?;
    std::fs::create_dir(&dir)?;
    let dir_guard = protected_storage::directory(&dir, false)?;
    let mut safe_to_clean = true;
    let result = (|| -> anyhow::Result<()> {
        let path = dir.join("install-engine.exe");
        let mut out = protected_storage::create_new(&path)?;
        let mut hash = Sha256::new();
        let mut remaining = size;
        let mut buffer = [0u8; 64 * 1024];
        while remaining > 0 {
            let count = remaining.min(buffer.len() as u64) as usize;
            source.read_exact(&mut buffer[..count])?;
            hash.update(&buffer[..count]);
            out.write_all(&buffer[..count])?;
            remaining -= count as u64;
        }
        out.sync_all()?;
        drop(out);
        let (_engine_guard, mut engine_file) = protected_storage::open_read(&path)?;
        anyhow::ensure!(
            engine_file.metadata()?.len() == size,
            "Installer payload changed size"
        );
        let mut staged_hash = Sha256::new();
        loop {
            let n = engine_file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            staged_hash.update(&buffer[..n]);
        }
        anyhow::ensure!(
            hash.finalize() == staged_hash.finalize(),
            "Installer payload changed before launch"
        );
        let mut engine = std::process::Command::new(&path)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
            .spawn()
            .context("Start installation engine")?;
        safe_to_clean = false;
        drop(engine_file);
        let status = engine.wait().context("Wait for installation engine")?;
        safe_to_clean = true;
        anyhow::ensure!(status.success(), "Installation failed: {status}");
        Ok(())
    })();
    if safe_to_clean {
        let _ = protected_storage::remove_file(&dir.join("install-engine.exe"));
    }
    drop(dir_guard);
    if safe_to_clean {
        let _ = std::fs::remove_dir(&dir);
    }
    result
}
#[path = "../../Updates/installer_ui.rs"]
mod installer_ui;
struct Setup {
    logo: TextureHandle,
    updating: bool,
    succeeded: Arc<AtomicBool>,
    pending: Option<mpsc::Receiver<Result<(), String>>>,
    result: Option<Result<(), String>>,
}
impl eframe::App for Setup {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.succeeded.store(result.is_ok(), Ordering::Release);
                    self.result = Some(result);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.result = Some(Err("Installer worker stopped".into()));
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let dark = ctx.style().visuals.dark_mode;
        let (background, surface, muted, accent) = installer_ui::palette(dark);
        CentralPanel::default()
            .frame(Frame::none().fill(background).inner_margin(28.))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(8.);
                    ui.image((self.logo.id(), vec2(76., 76.)));
                    ui.add_space(10.);
                    ui.label(
                        RichText::new(if self.updating {
                            "Update DesktopUI"
                        } else {
                            "Welcome to DesktopUI"
                        })
                        .size(29.)
                        .strong(),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Windows 11  /  Version {}",
                            env!("CARGO_PKG_VERSION")
                        ))
                        .color(muted),
                    );
                    ui.add_space(22.);
                    Frame::none()
                        .fill(surface)
                        .rounding(14.)
                        .inner_margin(18.)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                if self.pending.is_some() {
                                    ui.spinner();
                                    ui.label(if self.updating {
                                        "Applying your update…"
                                    } else {
                                        "Installing DesktopUI…"
                                    });
                                    ui.label(
                                        RichText::new(
                                            "Keep this window open until setup finishes.",
                                        )
                                        .color(muted),
                                    );
                                    ctx.request_repaint_after(std::time::Duration::from_millis(
                                        100,
                                    ));
                                } else if matches!(self.result, Some(Ok(()))) {
                                    ui.heading("You're ready to go");
                                    ui.label("DesktopUI is ready. Your preferences are preserved.");
                                    ui.add_space(12.);
                                    if ui.add_sized([260., 42.], Button::new("Done")).clicked() {
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                } else {
                                    if let Some(Err(error)) = &self.result {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                        ui.label(
                                            "Setup did not complete. Retry the verified installer.",
                                        );
                                    } else {
                                        ui.label(if self.updating {
                                            "Install the selected version of DesktopUI."
                                        } else {
                                            "Make your Windows desktop your own."
                                        });
                                        ui.label(
                                            RichText::new(
                                                "Your settings and pinned apps stay intact.",
                                            )
                                            .color(muted),
                                        );
                                    }
                                    ui.add_space(16.);
                                    let action = if self.result.is_some() {
                                        "Try again"
                                    } else if self.updating {
                                        "Update DesktopUI"
                                    } else {
                                        "Install DesktopUI"
                                    };
                                    if ui
                                        .add_sized(
                                            [280., 46.],
                                            Button::new(
                                                RichText::new(action)
                                                    .color(Color32::WHITE)
                                                    .strong(),
                                            )
                                            .fill(accent)
                                            .rounding(10.),
                                        )
                                        .clicked()
                                    {
                                        let (tx, rx) = mpsc::channel();
                                        self.pending = Some(rx);
                                        self.succeeded.store(false, Ordering::Release);
                                        self.result = None;
                                        std::thread::spawn(move || {
                                            let _ =
                                                tx.send(install().map_err(|e| format!("{e:#}")));
                                        });
                                    }
                                }
                            });
                        });
                    ui.add_space(16.);
                    ui.label(
                        RichText::new("Per-user setup · No administrator access required")
                            .small()
                            .color(muted),
                    );
                });
            });
    }
}
fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--silent") {
        std::process::exit(if install().is_ok() { 0 } else { 1 });
    }
    let succeeded = Arc::new(AtomicBool::new(false));
    let app_succeeded = succeeded.clone();
    let result = eframe::run_native(
        "DesktopUI Setup",
        eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size([520., 460.])
                .with_icon(installer_ui::window_icon())
                .with_resizable(false),
            ..Default::default()
        },
        Box::new(move |cc| {
            installer_ui::configure(&cc.egui_ctx);
            Ok(Box::new(Setup {
                logo: installer_ui::logo(&cc.egui_ctx),
                updating: installer_ui::installed(),
                succeeded: app_succeeded,
                pending: None,
                result: None,
            }))
        }),
    );
    // Closing before a successful install must not report success to the
    // updater/downloader (this includes cancellation and setup-engine errors).
    if result.is_ok() && !succeeded.load(Ordering::Acquire) {
        std::process::exit(1);
    }
    result
}
