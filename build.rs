use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const ARTWORK_MANIFEST: &str = "config/artwork.ini";

const EMBEDDED_ARTWORK: &[&str] = &[
    "DesktopUI.ico",
    "DesktopUI-startmenu.ico",
    "DesktopUI-White.ico",
    "DesktopUI-SettingsIcon-Dark.ico",
    "RecycleBin-Empty.ico",
    "RecycleBin-Full.ico",
    "SettingsGeneral-Light.ico",
    "SettingsGeneral-Dark.ico",
    "SettingsSoftware-Icon.ico",
    "SettingsSoftware-Light.ico",
    "SettingAbout-Icon.ico",
    "SettingAbout-Light.ico",
    "CheckForUpdsIconWhite.ico",
    "CheckForUpdsBlack.ico",
    "DesktopDockWhite.ico",
    "DesktopDockDark.ico",
    "SettingsControlCenter-Light.ico",
    "SettingsControlCenter-Dark.ico",
    "SettingsPrivacySafety-Light.ico",
    "SettingsPrivacySafety-Dark.ico",
    "SettingsIssues-Light.ico",
    "SettingsIssues-Dark.ico",
];

const OPTIONAL_ARTWORK: &[&str] = &[
    "SettingsControlCenter-Light.ico",
    "SettingsControlCenter-Dark.ico",
    "SettingsPrivacySafety-Light.ico",
    "SettingsPrivacySafety-Dark.ico",
    "SettingsIssues-Light.ico",
    "SettingsIssues-Dark.ico",
];

fn valid_artwork_path(path: &str) -> bool {
    let mut parts = path.split('/');

    parts
        .next()
        .is_some_and(|root| root.eq_ignore_ascii_case("icons"))
        && path.to_ascii_lowercase().ends_with(".ico")
        && parts.all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.ends_with(' ')
                && !part.ends_with('.')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        })
}

fn artwork_manifest() -> BTreeMap<String, (PathBuf, usize)> {
    println!("cargo:rerun-if-changed={ARTWORK_MANIFEST}");
    println!("cargo:rerun-if-changed=icons");

    let text = std::fs::read_to_string(ARTWORK_MANIFEST).expect("Read config/artwork.ini");

    let mut assets = BTreeMap::new();

    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let (name, path) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("Invalid artwork mapping on line {}", index + 1));

        let (name, path) = (name.trim(), path.trim());

        assert!(
            EMBEDDED_ARTWORK.contains(&name),
            "Unknown artwork identifier: {name}"
        );

        assert!(
            valid_artwork_path(path),
            "Artwork must be an ICO path under icons/: {path}"
        );

        assert!(
            assets
                .insert(name.to_owned(), (PathBuf::from(path), index + 1))
                .is_none(),
            "Duplicate artwork mapping: {name}"
        );
    }

    for &name in EMBEDDED_ARTWORK {
        assert!(
            assets.contains_key(name),
            "Missing artwork mapping for {name} in {ARTWORK_MANIFEST}"
        );
    }

    assets
}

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

/// Missing or invalid developer artwork uses an empty generated
/// resource. Packaging still requires valid artwork.
fn embed(out: &Path, input: &Path, output: &str, line: usize) -> bool {
    println!("cargo:rerun-if-changed={}", input.display());

    let mut bytes = match std::fs::read(input) {
        Ok(bytes) => bytes,

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),

        Err(error) => {
            panic!("Could not read {}: {error}", input.display())
        }
    };

    let valid = valid_ico(&bytes);

    if !valid {
        println!(
            "cargo:warning={ARTWORK_MANIFEST}:{line}:1: warning: \
             Artwork {output}: missing or invalid {}. \
             Set the right-hand path; fallback active.",
            input.display()
        );

        bytes.clear();
    }

    std::fs::write(out.join(output), bytes).expect("Could not embed icon");

    valid
}

/// Compile the native Direct2D and DirectComposition TopBar.
fn build_native_topbar() {
    println!("cargo:rerun-if-changed=native/topbar.cpp");
    println!("cargo:rerun-if-changed=native/audio_watch.cpp");
    println!("cargo:rerun-if-changed=native/recovery_tray.cpp");
    println!("cargo:rerun-if-changed=native/confirmation.cpp");

    let mut build = cc::Build::new();

    build
        .cpp(true)
        .file("native/topbar.cpp")
        .file("native/audio_watch.cpp")
        .file("native/recovery_tray.cpp")
        .file("native/confirmation.cpp")
        .std("c++17")
        .warnings(true)
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("NOMINMAX", None)
        .define("WIN32_LEAN_AND_MEAN", None);

    let compiler = build.get_compiler();

    if compiler.is_like_msvc() {
        build.flag_if_supported("/EHsc").flag_if_supported("/utf-8");
    } else {
        build.flag_if_supported("-fexceptions");
    }

    build.compile("cd_native_topbar");

    for lib in [
        "d3d11", "dxgi", "d2d1", "dcomp", "dwrite", "user32", "ole32", "shell32", "gdi32",
    ] {
        println!("cargo:rustc-link-lib={lib}");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let is_windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");

    if is_windows {
        build_native_topbar();
    }

    let assets = artwork_manifest();

    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Missing OUT_DIR"));

    println!("cargo:rerun-if-env-changed=DESKTOPUI_REQUIRE_ICONS");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");

    let strict = std::env::var("DESKTOPUI_REQUIRE_ICONS").as_deref() == Ok("1");

    let revision = std::env::var("GITHUB_SHA")
        .ok()
        .filter(|s| s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_else(|| "local build".into());

    println!("cargo:rustc-env=DESKTOPUI_BUILD_REVISION={revision}");

    let mut missing = Vec::new();

    for &output in EMBEDDED_ARTWORK {
        let (input, line) = assets.get(output).expect("Validated artwork mapping");

        // Only the new, explicit placeholder entries are allowed to remain
        // unfilled in a package; custom paths must still contain valid ICOs.
        let issue_placeholder = match output {
            "SettingsIssues-Light.ico" => {
                input.as_path() == Path::new("icons/Settings-Issues-LightMode.ico")
            }
            "SettingsIssues-Dark.ico" => {
                input.as_path() == Path::new("icons/Settings-Issues-DarkMode.ico")
            }
            _ => false,
        };
        let placeholder = OPTIONAL_ARTWORK.contains(&output)
            && (issue_placeholder
                || input == &PathBuf::from(format!("icons/PLACEHOLDER-{output}")))
            && !input.exists();
        if placeholder {
            println!("cargo:rerun-if-changed={}", input.display());
            std::fs::write(out.join(output), b"").expect("Could not embed fallback glyph");
        } else if !embed(&out, input, output, *line) {
            missing.push(output);
        }
    }

    assert!(
        !strict || missing.is_empty(),
        "Required release artwork is missing or invalid: {}. \
         Update {ARTWORK_MANIFEST}",
        missing.join(", ")
    );

    if !is_windows {
        return;
    }

    // Preserve Windows application icons and version resources.
    let mut resource = winresource::WindowsResource::new();

    let icon = out.join("DesktopUI.ico");

    if !missing.contains(&"DesktopUI.ico") {
        resource.set_icon(icon.to_str().expect("UTF-8 application icon resource path"));
    }

    resource
        .compile()
        .expect("Failed to embed DesktopUI resources");
}
