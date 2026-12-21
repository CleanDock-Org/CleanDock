#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Custom Rust-based web installer for CleanDock.
//! Downloads and verifies the latest stable release from GitHub, then launches the Inno Setup installer.

use eframe::egui::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
#[allow(dead_code)]
#[path = "update_state.rs"]
mod update_state;
use update_state::{Status, REPO};
#[allow(dead_code)]
#[allow(dead_code)]
#[path = "../src/platform/system/protected_storage.rs"]
mod protected_storage;
#[path = "updater.rs"]
mod updater;

struct WebInstaller {
    status: Status,
    tx: mpsc::Sender<Status>,
    rx: mpsc::Receiver<Status>,
    cancelled: Arc<AtomicBool>,
}

impl WebInstaller {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut visuals = Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(23, 25, 29);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(44, 48, 55);
        visuals.selection.bg_fill = Color32::from_rgb(86, 143, 221);
        cc.egui_ctx.set_visuals(visuals);
        let mut app = Self {
            status: Status::Idle,
            tx,
            rx,
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        app.check(cc.egui_ctx.clone());
        app
    }
    fn check(&mut self, ctx: eframe::egui::Context) {
        if REPO.is_empty() {
            self.status = Status::Unconfigured;
            return;
        }
        self.status = Status::Checking;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let status = match updater::latest() {
                Ok(r) => Status::Available(r),
                Err(e) => Status::Failed(format!("Unable to check GitHub: {e:#}")),
            };
            let _ = tx.send(status);
            ctx.request_repaint();
        });
    }
    fn download(&mut self, ctx: eframe::egui::Context) {
        let Status::Available(r) = self.status.clone() else {
            return;
        };
        self.status = Status::Downloading {
            release: r.clone(),
            received: 0,
            total: r.setup_size,
        };
        let tx = self.tx.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = self.cancelled.clone();
        std::thread::spawn(move || {
            updater::install(r, &cancelled, |status| {
                let _ = tx.send(status);
                ctx.request_repaint();
            });
        });
    }
}

impl eframe::App for WebInstaller {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        while let Ok(s) = self.rx.try_recv() {
            if !matches!(self.status, Status::Cancelling)
                || !matches!(s, Status::Downloading { .. })
            {
                self.status = s;
            }
        }
        if matches!(self.status, Status::Downloading { .. })
            && ctx.input(|i| i.viewport().close_requested())
        {
            self.cancelled.store(true, Ordering::Release);
            self.status = Status::Cancelling;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        CentralPanel::default().frame(Frame::none().fill(Color32::from_rgb(23,25,29)).inner_margin(24.)).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 12.);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(56.,56.), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, 13., Color32::from_rgb(48, 83, 124));
                let shelf = Rect::from_center_size(r.center() + vec2(0.,5.),vec2(40.,21.));
                p.rect_filled(shelf,6.,Color32::from_rgb(25,37,54));
                for x in [-11.,0.,11.] {
                    p.rect_filled(Rect::from_center_size(shelf.center()+vec2(x,-2.),vec2(8.,10.)),2.,Color32::from_rgb(171,208,255));
                }
                ui.add_space(4.);
                ui.vertical(|ui| {
                    ui.label(RichText::new("CleanDock").size(29.).strong());
                    ui.label(RichText::new("Online installer · Windows 11").color(Color32::from_gray(175)));
                });
            });
            ui.separator();
            ui.add_space(4.);
            let body_height = (ui.available_height() - 90.).max(60.);
            ScrollArea::vertical().max_height(body_height).auto_shrink([false,false]).show(ui, |ui| {
                match &self.status {
                    Status::Checking => { ui.horizontal(|ui| { ui.spinner(); ui.label("Checking for the latest stable release…"); }); }
                    Status::Available(r) => {
                        ui.heading(format!("Version {}", r.version));
                        ui.label(format!("{:.1} MB · 64-bit Windows", r.setup_size as f64 / 1_048_576.));
                        ui.label("Install CleanDock for your user account. No administrator access required.");
                    }
                    Status::Downloading { release, received, total } => {
                        ui.heading(format!("Downloading {}", release.version));
                        ui.add(ProgressBar::new(*received as f32 / (*total).max(1) as f32).show_percentage());
                        ui.label(format!("{:.1} of {:.1} MB", *received as f64 / 1_048_576., *total as f64 / 1_048_576.));
                        ui.label("Verifying the installer before opening setup.");
                    }
                    Status::Cancelling => { ui.label("Cancelling download…"); }
                    Status::InstallerOpen => { ui.heading("Setup is open"); ui.label("Follow the installer instructions. You can close this downloader."); }
                    Status::Finished(s) => { ui.heading("Installation finished"); ui.label(s); }
                    Status::Failed(s) => { ui.heading("Unable to continue"); ui.label(s); }
                    Status::Unconfigured => { ui.heading("Repository not configured"); ui.label("Build this installer with a CleanDock GitHub repository, or use the offline installer."); }
                    _ => { ui.label("Ready to check GitHub."); }
                }
            });
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    if matches!(self.status, Status::Downloading { .. }) {
                        if ui.button("Cancel download").clicked() { self.cancelled.store(true, Ordering::Release); self.status = Status::Cancelling; }
                    } else if ui.button("Close").clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    if matches!(self.status, Status::Available(_)) {
                        if ui.add_sized([175., 36.], Button::new("Download & install").fill(Color32::from_rgb(47,102,174))).clicked() { self.download(ctx.clone()); }
                    } else if !matches!(self.status, Status::Checking | Status::Downloading { .. } | Status::Cancelling | Status::InstallerOpen) && !REPO.is_empty() && ui.button("Try again").clicked() {
                        self.check(ctx.clone());
                    }
                });
                if !REPO.is_empty() { ui.hyperlink_to("GitHub releases", format!("https://github.com/{REPO}/releases")); }
                ui.label(RichText::new("Downloaded files are SHA-256 verified.").small().color(Color32::from_gray(165)));
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    eframe::run_native(
        "CleanDock Web Installer",
        eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size([480., 365.])
                .with_min_inner_size([480., 365.]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(WebInstaller::new(cc)))),
    )
}
