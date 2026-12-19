#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Custom Rust-based web installer for CleanDock.
//! Downloads and verifies the latest stable release from GitHub, then launches the Inno Setup installer.

use anyhow::Context as AnyhowContext;
use eframe::egui::*;
use std::io::Read;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
#[allow(dead_code)]
#[path = "../update_state.rs"]
mod update_state;
use update_state::{Release, Status, REPO};

const MAX_SETUP: u64 = 150 * 1024 * 1024;
const MAX_META: u64 = 1024 * 1024;

fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    [owner, name].iter().all(|p| {
        !p.is_empty()
            && *p != "."
            && *p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}

fn allowed_host(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "api.github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

fn client() -> Result<reqwest::blocking::Client, Box<dyn std::error::Error + Send + Sync>> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(concat!(
            "CleanDock-WebInstaller/",
            env!("CARGO_PKG_VERSION")
        ))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(240))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if allowed_host(attempt.url()) && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.error("Unexpected GitHub download redirect")
            }
        }))
        .build()?)
}

fn get_small(
    c: &reqwest::blocking::Client,
    url: &str,
) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    let mut bytes = Vec::new();
    let mut response = c.get(url).send()?.error_for_status()?;
    response
        .by_ref()
        .take(MAX_META + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_META {
        return Err("Release metadata too large".into());
    }
    Ok(bytes)
}

fn parse_release(
    rel: &serde_json::Value,
) -> Result<Release, Box<dyn std::error::Error + Send + Sync>> {
    if rel["draft"].as_bool().unwrap_or(false) || rel["prerelease"].as_bool().unwrap_or(false) {
        return Err("No stable release available".into());
    }
    let tag = rel["tag_name"].as_str().ok_or("Release missing tag")?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let parsed = semver::Version::parse(version)?;
    if !parsed.pre.is_empty() || !parsed.build.is_empty() {
        return Err("Expected a stable version tag".into());
    }
    let setup_name = format!("CleanDock-Setup-{version}.exe");
    let assets = rel["assets"].as_array().ok_or("Release missing assets")?;
    let asset = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(&setup_name))
        .ok_or("Release has no matching Windows installer")?;
    if !assets
        .iter()
        .any(|a| a["name"].as_str() == Some("SHA256SUMS.txt"))
    {
        return Err("Release has no SHA256SUMS.txt".into());
    }
    let setup_size = asset["size"].as_u64().ok_or("Installer size missing")?;
    if setup_size == 0 || setup_size > MAX_SETUP {
        return Err("Invalid installer size".into());
    }
    let digest = asset["digest"].as_str().map(str::to_owned);
    Ok(Release {
        version: version.to_owned(),
        tag: tag.to_owned(),
        setup_name,
        setup_size,
        digest,
        notes: rel["body"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(16_000)
            .collect(),
    })
}

fn latest_release() -> Result<Release, Box<dyn std::error::Error + Send + Sync>> {
    if !valid_repo(REPO) {
        return Err("GitHub repository not configured".into());
    }
    let rel: serde_json::Value = serde_json::from_slice(&get_small(
        &client()?,
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
    )?)?;
    parse_release(&rel)
}

fn expected_hash(
    sums: &str,
    name: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let mut matches = sums.lines().filter_map(|line| {
        let (hash, filename) = line.split_once(char::is_whitespace)?;
        let filename = filename
            .trim_start()
            .strip_prefix('*')
            .unwrap_or(filename.trim_start());
        (filename == name).then_some(hash)
    });
    let hash = matches.next().ok_or("Installer checksum missing")?;
    if matches.next().is_some() {
        return Err("Duplicate installer checksum".into());
    }
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid SHA-256".into());
    }
    Ok(hash.to_ascii_lowercase())
}

fn asset_url(release: &Release, name: &str) -> String {
    format!(
        "https://github.com/{REPO}/releases/download/{}/{}",
        release.tag, name
    )
}

fn temp_dir() -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "CleanDock-WebInstaller-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&path)?;
    Ok(path)
}

fn verify_stream(
    mut source: impl std::io::Read,
    mut out: impl std::io::Write,
    size: u64,
    expected: &str,
    progress: &mut impl FnMut(u64, u64),
    cancelled: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if size == 0 || size > MAX_SETUP {
        return Err("Invalid installer size".into());
    }
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    progress(0, size);
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err("Download cancelled".into());
        }
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > size || total > MAX_SETUP {
            return Err("Installer larger than expected".into());
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        if last.elapsed() >= std::time::Duration::from_millis(120) {
            progress(total, size);
            last = std::time::Instant::now();
        }
    }
    if total != size {
        return Err("Incomplete installer download".into());
    }
    let actual = format!("{:x}", hash.finalize());
    if actual != expected {
        return Err("Checksum mismatch: installer was not started".into());
    }
    Ok(())
}

fn download_release(
    release: &Release,
    dir: &std::path::Path,
    progress: &mut impl FnMut(u64, u64),
    cancelled: &AtomicBool,
) -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    if cancelled.load(Ordering::Acquire) {
        return Err("Download cancelled".into());
    }
    let c = client()?;
    let sums = get_small(&c, &asset_url(release, "SHA256SUMS.txt"))?;
    let expected = expected_hash(std::str::from_utf8(&sums)?, &release.setup_name)?;
    if let Some(digest) = &release.digest {
        if !digest.eq_ignore_ascii_case(&format!("sha256:{expected}")) {
            return Err("GitHub asset digest disagrees with release checksum".into());
        }
    }
    let mut source = c
        .get(asset_url(release, &release.setup_name))
        .send()?
        .error_for_status()?;
    let part = dir.join("setup.part");
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
    verify_stream(
        &mut source,
        &mut out,
        release.setup_size,
        &expected,
        progress,
        cancelled,
    )?;
    out.sync_all()?;
    drop(out);
    let path = dir.join(&release.setup_name);
    std::fs::rename(part, &path)?;
    progress(release.setup_size, release.setup_size);
    Ok(path)
}

struct WebInstaller {
    status: Status,
    tx: mpsc::Sender<Status>,
    rx: mpsc::Receiver<Status>,
    cancelled: Arc<AtomicBool>,
    setup_process: Option<std::process::Child>,
    setup_dir: Option<std::path::PathBuf>,
    release: Option<Release>,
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
            setup_process: None,
            setup_dir: None,
            release: None,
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
            let status = match latest_release() {
                Ok(r) => Status::Available(r),
                Err(e) => Status::Failed(format!("Unable to check GitHub: {e:#}")),
            };
            let _ = tx.send(status);
            ctx.request_repaint();
        });
    }
    fn download(&mut self, ctx: eframe::egui::Context) {
        let Some(r) = self.release.clone() else {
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
            let dir = temp_dir().ok();
            let result = (|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                let dir = dir.as_ref().ok_or("Failed to create temp directory")?;
                let path = download_release(
                    &r,
                    dir,
                    &mut |received, total| {
                        let _ = tx.send(Status::Downloading {
                            release: r.clone(),
                            received,
                            total,
                        });
                        ctx.request_repaint();
                    },
                    &cancelled,
                )?;
                if cancelled.load(Ordering::Acquire) {
                    return Err("Download cancelled".into());
                }
                let mut child = std::process::Command::new(&path)
                    .arg("/NORESTART")
                    .spawn()
                    .with_context(|| "Unable to start verified installer")?;
                let _ = tx.send(Status::InstallerOpen);
                ctx.request_repaint();
                let status = child.wait()?;
                if !status.success() {
                    return Err(format!(
                        "Setup cancelled or did not finish (exit code {:?})",
                        status.code()
                    )
                    .into());
                }
                Ok(())
            })();
            if let Some(dir) = dir {
                let _ = std::fs::remove_dir_all(dir);
            }
            let _ = tx.send(match result {
                Ok(()) => Status::Finished(
                    "Setup completed. Launch CleanDock from Start if it did not restart.".into(),
                ),
                Err(e) => Status::Failed(format!("{e:#}")),
            });
            ctx.request_repaint();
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
        if let Some(proc) = &mut self.setup_process {
            if let Ok(Some(_)) = proc.try_wait() {
                self.setup_process = None;
                if let Some(dir) = self.setup_dir.take() {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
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
                        self.release = Some(r.clone());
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
