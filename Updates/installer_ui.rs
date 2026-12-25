//! Shared branding for the graphical installers.
use eframe::egui::*;
use std::sync::Arc;
fn pixels() -> image::RgbaImage {
    image::load_from_memory_with_format(
        include_bytes!("../icons/DesktopUI.ico"),
        image::ImageFormat::Ico,
    )
    .map(|i| {
        i.resize(128, 128, image::imageops::FilterType::Lanczos3)
            .to_rgba8()
    })
    .unwrap_or_else(|_| image::RgbaImage::new(128, 128))
}
pub fn window_icon() -> Arc<IconData> {
    let p = pixels();
    Arc::new(IconData {
        width: p.width(),
        height: p.height(),
        rgba: p.into_raw(),
    })
}
pub fn logo(ctx: &Context) -> TextureHandle {
    let p = pixels();
    ctx.load_texture(
        "DesktopUI installer logo",
        ColorImage::from_rgba_unmultiplied([p.width() as usize, p.height() as usize], p.as_raw()),
        TextureOptions::LINEAR,
    )
}
pub fn installed() -> bool {
    std::env::var_os("LOCALAPPDATA").is_some_and(|root| {
        let root = std::path::PathBuf::from(root).join("Programs");
        [
            "DesktopUI/desktopui.exe",
            "CleanDock/cleandock.exe",
            "OneUI/oneui.exe",
        ]
        .iter()
        .any(|p| root.join(p).is_file())
    })
}
pub fn palette(dark: bool) -> (Color32, Color32, Color32, Color32) {
    if dark {
        (
            Color32::from_rgb(19, 23, 32),
            Color32::from_rgb(32, 38, 50),
            Color32::from_rgb(170, 182, 200),
            Color32::from_rgb(52, 93, 190),
        )
    } else {
        (
            Color32::from_rgb(245, 247, 251),
            Color32::WHITE,
            Color32::from_rgb(78, 91, 112),
            Color32::from_rgb(42, 82, 176),
        )
    }
}
pub fn configure(ctx: &Context) {
    let mut visuals = ctx.style().visuals.clone();
    let (background, surface, _, accent) = palette(visuals.dark_mode);
    visuals.panel_fill = background;
    visuals.widgets.inactive.bg_fill = surface;
    visuals.selection.bg_fill = accent;
    ctx.set_visuals(visuals);
}
