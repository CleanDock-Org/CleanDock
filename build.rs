use std::path::{Path, PathBuf};

fn valid_ico(bytes: &[u8]) -> bool {
    if bytes.len() < 6 || bytes[..4] != [0, 0, 1, 0] {
        return false;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let directory_end = 6 + count * 16;
    if count == 0 || directory_end > bytes.len() {
        return false;
    }
    for entry in bytes[6..directory_end].chunks_exact(16) {
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        if size == 0
            || offset < directory_end
            || offset.checked_add(size).is_none_or(|end| end > bytes.len())
        {
            return false;
        }
    }
    true
}

fn embed(out: &Path, filename: &str, output: &str, required: bool) {
    let lower = PathBuf::from("installer").join(filename);
    let upper = PathBuf::from("Installer").join(filename);
    if lower.exists() {
        println!("cargo:rerun-if-changed={}", lower.display());
    }
    if upper.exists() {
        println!("cargo:rerun-if-changed={}", upper.display());
    }
    let input = if lower.exists() { lower } else { upper };
    let mut bytes = match std::fs::read(&input) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("Could not read {}: {error}", input.display()),
    };
    if !valid_ico(&bytes) {
        if required {
            panic!(
                "Missing or invalid required release icon: {}",
                input.display()
            );
        }
        println!(
            "cargo:warning=Missing or invalid optional icon {}; using fallback",
            input.display()
        );
        bytes.clear();
    }
    std::fs::write(out.join(output), bytes).expect("Could not embed icon");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for folder in ["installer", "Installer"] {
        if Path::new(folder).exists() {
            println!("cargo:rerun-if-changed={folder}");
        }
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Missing OUT_DIR"));
    println!("cargo:rerun-if-env-changed=CLEANDOCK_REQUIRE_ICONS");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let strict = std::env::var("CLEANDOCK_REQUIRE_ICONS").as_deref() == Ok("1");
    let revision = std::env::var("GITHUB_SHA")
        .ok()
        .filter(|s| s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_else(|| "local build".into());
    println!("cargo:rustc-env=CLEANDOCK_BUILD_REVISION={revision}");
    for (file, output) in [
        ("CleanDock-MenuLogo.ico", "cleandock-startmenu.ico"),
        (
            "CleanDockSettingsIcon-White.ico",
            "CleanDockSettingsIcon-White.ico",
        ),
        (
            "CleanDockSettingsIcon-Dark.ico",
            "CleanDockSettingsIcon-Dark.ico",
        ),
        ("SettingsGeneral-Icon.ico", "SettingsGeneral-Icon.ico"),
        ("SettingsSoftware-Icon.ico", "SettingsSoftware-Icon.ico"),
        ("SettingAbout-Icon.ico", "SettingAbout-Icon.ico"),
        ("SettingsDesktop-Icon.ico", "SettingsDesktop-Icon.ico"),
        ("CheckForUpdsIconWhite.ico", "CheckForUpdsIconWhite.ico"),
        ("CheckForUpdsBlack.ico", "CheckForUpdsBlack.ico"),
        ("DesktopDockWhite.ico", "DesktopDockWhite.ico"),
        ("DesktopDockDark.ico", "DesktopDockDark.ico"),
    ] {
        // The old Desktop artwork is optional now that two themed assets exist.
        embed(
            &out,
            file,
            output,
            strict && file != "SettingsDesktop-Icon.ico",
        );
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = if Path::new("installer/cleandock.ico").exists() {
        "installer/cleandock.ico"
    } else {
        "Installer/cleandock.ico"
    };
    let icon_bytes = std::fs::read(icon).expect("Missing Windows application icon");
    assert!(
        valid_ico(&icon_bytes),
        "Invalid Windows application icon: {icon}"
    );
    winresource::WindowsResource::new()
        .set_icon(icon)
        .compile()
        .expect("Failed to embed CleanDock icon");
}
