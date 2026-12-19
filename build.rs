use std::path::{Path, PathBuf};

fn embed(out: &Path, filename: &str, output: &str) {
    let lower = PathBuf::from("installer").join(filename);
    let upper = PathBuf::from("Installer").join(filename);
    let input = if lower.exists() { lower } else { upper };
    let bytes = match std::fs::read(&input) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("Could not read {}: {error}", input.display()),
    };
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
    for (file, output) in [
        ("cleandock-startmenu.ico", "cleandock-startmenu.ico"),
        ("CleanDock-SettingsIcon.ico", "cleandock-settings.ico"),
        ("SettingsGeneral-Icon.ico", "SettingsGeneral-Icon.ico"),
        ("SettingsSoftware-Icon.ico", "SettingsSoftware-Icon.ico"),
        ("SettingAbout-Icon.ico", "SettingAbout-Icon.ico"),
        ("SettingsDesktop-Icon.ico", "SettingsDesktop-Icon.ico"),
        ("CheckForUpdsIconWhite.ico", "CheckForUpdsIconWhite.ico"),
        ("CheckForUpdsBlack.ico", "CheckForUpdsBlack.ico"),
        ("DesktopDockWhite.ico", "DesktopDockWhite.ico"),
        ("DesktopDockDark.ico", "DesktopDockDark.ico"),
    ] {
        embed(&out, file, output);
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
