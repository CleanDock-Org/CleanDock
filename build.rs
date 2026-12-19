fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=installer/cleandock.ico");
    let start_icon = "installer/cleandock-startmenu.ico";
    if std::path::Path::new(start_icon).exists() {
        println!("cargo:rerun-if-changed={start_icon}");
    } else {
        // Notice a newly added icon without rebuilding on every Cargo run.
        println!("cargo:rerun-if-changed=installer");
    }

    // Embed the optional Start button artwork in every build. An empty file
    // in OUT_DIR means the dock should use its built-in logo instead.
    let bytes = match std::fs::read(start_icon) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("Could not read {start_icon}: {error}"),
    };
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Missing OUT_DIR"));
    std::fs::write(out_dir.join("cleandock-startmenu.ico"), bytes)
        .expect("Could not embed Start menu icon");

    let settings_icon = "installer/CleanDock-SettingsIcon.ico";
    println!("cargo:rerun-if-changed={settings_icon}");
    println!("cargo:rerun-if-changed=installer");
    let settings_bytes = match std::fs::read(settings_icon) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("Could not read {settings_icon}: {error}"),
    };
    std::fs::write(out_dir.join("cleandock-settings.ico"), settings_bytes)
        .expect("Could not embed settings icon");

    // Target OS, not host OS: cfg!(windows) in a build script describes the host.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let icon = "installer/cleandock.ico";
    assert!(
        std::path::Path::new(icon).exists(),
        "Missing {icon}: the Windows build embeds it as the app icon."
    );

    winresource::WindowsResource::new()
        .set_icon(icon)
        .compile()
        .expect("Failed to embed CleanDock icon");
}
