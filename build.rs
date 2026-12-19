fn main() {
    println!("cargo:rerun-if-changed=installer/cleandock.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        winresource::WindowsResource::new()
            .set_icon("installer/cleandock.ico")
            .compile()
            .expect("Failed to embed CleanDock icon");
    }
}
