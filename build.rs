use std::path::{Path, PathBuf};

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
    let bytes = match std::fs::read(&input) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("Could not read {}: {error}", input.display()),
    };
    if bytes.len() < 6 || bytes[..4] != [0, 0, 1, 0] {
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
    assert!(
        Path::new(icon).exists(),
        "Missing {icon}: the Windows build embeds it as the app icon."
    );
    winresource::WindowsResource::new()
        .set_icon(icon)
        .compile()
        .expect("Failed to embed CleanDock icon");
}
