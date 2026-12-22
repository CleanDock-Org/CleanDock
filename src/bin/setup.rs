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
struct Setup {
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
        CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(20, 24, 35))
                    .inner_margin(30.),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(20.);
                    let (r, _) = ui.allocate_exact_size(vec2(96., 64.), Sense::hover());
                    ui.painter()
                        .rect_filled(r, 18., Color32::from_rgb(58, 80, 155));
                    for x in [-26., 0., 26.] {
                        ui.painter().rect_filled(
                            Rect::from_center_size(r.center() + vec2(x, 0.), vec2(20., 26.)),
                            6.,
                            Color32::from_rgb(198, 216, 255),
                        );
                    }
                    ui.add_space(12.);
                    ui.label(RichText::new("DesktopUI").size(34.).strong());
                    ui.label(format!(
                        "Windows 11  /  Version {}",
                        env!("CARGO_PKG_VERSION")
                    ));
                    ui.add_space(24.);
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.label("Installing DesktopUI. Please keep this window open.");
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    } else if matches!(self.result, Some(Ok(()))) {
                        ui.heading("You're ready to go");
                        ui.label("DesktopUI has been installed. Your preferences are preserved.");
                        if ui.button("Done").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    } else {
                        if let Some(Err(error)) = &self.result {
                            ui.colored_label(Color32::LIGHT_RED, error);
                            ui.label("Setup did not complete. Your preferences were preserved. Retry this verified installer or use a previous official release.");
                        } else {
                            ui.label(
                                "Install or update your dock. No administrator access required.",
                            );
                            ui.label("Your settings and pinned apps stay intact.");
                        }
                        ui.add_space(18.);
                        if ui
                            .add_sized(
                                [250., 44.],
                                Button::new("Install DesktopUI")
                                    .fill(Color32::from_rgb(68, 102, 205)),
                            )
                            .clicked()
                        {
                            let (tx, rx) = mpsc::channel();
                            self.pending = Some(rx);
                            self.succeeded.store(false, Ordering::Release);
                            self.result = None;
                            std::thread::spawn(move || {
                                let _ = tx.send(install().map_err(|e| format!("{e:#}")));
                            });
                        }
                    }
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
                .with_inner_size([500., 420.])
                .with_resizable(false),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(Visuals::dark());
            Ok(Box::new(Setup {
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
