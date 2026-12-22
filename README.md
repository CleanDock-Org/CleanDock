<div align="center">

# CleanDock

**A modern, macOS-inspired dock for Windows 11.**

A customizable desktop dock, searchable application launcher, live window previews and integrated system controls — built with Rust and egui.

[![Website](https://img.shields.io/badge/Website-CleanDock-2563eb?style=for-the-badge)](https://desktopui.1chenyip.dev)
[![Download](https://img.shields.io/badge/Download-Windows-0078D4?style=for-the-badge&logo=windows)](https://github.com/CleanDock-Org/CleanDock/releases/latest/download/CleanDock-Web-Installer.exe)

[![Latest release](https://img.shields.io/github/v/release/CleanDock-Org/CleanDock)](https://github.com/CleanDock-Org/CleanDock/releases/latest)
![Platform](https://img.shields.io/badge/Platform-Windows%2011-blue)
![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange?logo=rust)

[Official website](https://desktopui.1chenyip.dev) · [All releases](https://github.com/CleanDock-Org/CleanDock/releases) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/CleanDock-Org/CleanDock/issues)

</div>

---

## About CleanDock

CleanDock brings application launching, window management, media playback and everyday system controls together in a single customizable dock. Use it alongside the native Windows taskbar in Floating mode or enable reversible Replacement mode for a cleaner desktop.

## Official website

Visit **[desktopui.1chenyip.dev](https://desktopui.1chenyip.dev)**, the official CleanDock website. Windows downloads and release history are also available directly through GitHub.

## Contents

- [Features](#features)
- [Installation](#installation)
- [Getting started](#getting-started)
- [Dock and launcher controls](#dock-and-launcher-controls)
- [Settings](#settings)
- [Replacement mode and recovery](#replacement-mode-and-recovery)
- [Software updates](#software-updates)
- [Uninstall](#uninstall)
- [Developer guide](#developer-guide)
- [Troubleshooting](#troubleshooting)
- [Project structure](#project-structure)
- [Privacy and permissions](#privacy-and-permissions)
- [Validation](#validation)
- [Maintaining release notes](#maintaining-release-notes)

## Features

- **Customizable dock:** pin apps, see running windows, reorder icons, move the dock, adjust icon size, dock height, icon spacing, hover magnification and opacity independently, and choose light, dark or Windows theme.
- **Live window previews:** hover over a running app to preview its windows. Click a thumbnail to switch to that window, or use its red close button to close only that window.
- **Searchable app launcher:** find installed applications, Windows system items such as Recycle Bin and This PC, files and folders. Pin or unpin applications directly from search.
- **Control center:** access Wi-Fi, Bluetooth, audio, brightness, battery information, clock and media playback controls. Open Windows notifications from the status area.
- **Now playing:** see the current song or video's title, artist, playback artwork when provided by the player, and previous, play/pause and next controls.
- **Integrated settings:** a separate settings window with General, Desktop & Dock, Software Updates and About in a sidebar, animated transitions and macOS-inspired window controls.
- **Startup and replacement:** launch at user sign-in, restore the selected dock mode and use the optional Ctrl + K shortcut (off by default; enable it under General → Keyboard Shortcuts) to toggle CleanDock's launcher.
- **Automatic update checks:** check the public GitHub release feed at launch and every two minutes when enabled.
- **Performance-conscious rendering:** compact native rendering surfaces, event-driven system updates, cached icons and artwork, and native DWM thumbnails rather than continuous screen capture.

## Installation

### Requirements

- Windows 11, version 21H2 (build 22000) or later.
- A 64-bit Windows PC. Published builds target x86-64.
- Internet access for the online installer and update checker.
- Administrator rights are not normally required.

### Recommended: web installer

Visit the [official website](https://desktopui.1chenyip.dev) or use the direct GitHub download below.

1. [Download CleanDock-Web-Installer.exe](https://github.com/CleanDock-Org/CleanDock/releases/latest/download/CleanDock-Web-Installer.exe).
2. Open the downloaded file. The online installer checks GitHub for the newest stable version.
3. Select **Download & install**, wait for verification, and confirm **Install CleanDock** when setup opens.
4. Open CleanDock from the Windows Start menu if it does not launch automatically.

The main download link always points to the `CleanDock-Web-Installer.exe` asset in the latest public release. You do not need to update the link when publishing a new version, provided that the asset keeps the same name.

For an offline installation, open [All releases](https://github.com/CleanDock-Org/CleanDock/releases) and download the versioned `CleanDock-Setup-<version>.exe` asset instead.

The default installation directory is:

```text
%LOCALAPPDATA%\Programs\CleanDock
```

Existing pinned apps, dock layout and preferences are preserved during upgrades.

The distributed installers are unsigned unless a separate signing workflow is configured. Verify the source of the download and its SHA-256 checksum before running an installer.

### Portable version

Download `cleandock-v<version>-x86_64-pc-windows-msvc.zip` from the release assets, extract it to a permanent directory and open `cleandock.exe`.

Do not run the portable app directly from inside the ZIP. If you enable startup, keep the executable in a stable location so the logon task can find it. The in-app updater uses the installer-based upgrade path; download the newer portable ZIP separately if you want to remain portable.

For an existing checkout upgrading to the organized source tree, see [MIGRATION.md](MIGRATION.md).

## Getting started

1. Click the pinned **CleanDock Settings** icon, or open the control center and select its settings gear.
2. Open **General → Taskbar Integration** and choose a taskbar mode:
   - **Floating:** keep the Windows taskbar and use CleanDock alongside it.
   - **Replacement:** hide the Windows taskbar and use CleanDock instead.
3. Enable **Launch when I sign in** if you want CleanDock to start automatically.
4. In Replacement mode, keep **Prevent native taskbar edge reveal** enabled for the intended replacement experience. Change keyboard shortcuts in General → Keyboard Shortcuts.
5. Open **Desktop & Dock** to personalize the dock. Your changes are saved automatically.

### Launch at sign-in

CleanDock uses a per-user Windows Task Scheduler task with an immediate logon trigger and a session-unlock recovery trigger. It uses the interactive user token, supports battery power and does not require elevation. Existing enabled Run entries and older task definitions are migrated when possible. The task ignores duplicate launches; if you deliberately quit CleanDock, the next unlock can relaunch it while startup is enabled.

When Replacement mode is saved, CleanDock retries taskbar replacement once Explorer becomes available instead of discarding your preference during early startup.

CleanDock starts building its user interface without waiting for Explorer to finish loading; actual startup depends on Windows and system load. It cannot run on the secure sign-in desktop before your interactive session exists. Once signed in, it stays running through lock/unlock unless closed. The native taskbar may appear briefly.

To stop CleanDock from opening at sign-in, turn off **Launch when I sign in** in General → Startup & Maintenance.

## Dock and launcher controls

| Action | Result |
| --- | --- |
| Click the Windows logo | Open or close CleanDock's app and file launcher |
| Ctrl + K (after enabling Keyboard Shortcuts) | Open or close the launcher (Floating or Replacement) |
| Ctrl + Space (after enabling Keyboard Shortcuts) | Play or pause the current media session |
| Ctrl + N (after enabling Keyboard Shortcuts) | Next track |
| Ctrl + S (after enabling Keyboard Shortcuts) | Previous track |
| Click an app that is not running | Launch the app |
| Click an app with one window | Activate it, or minimize it if it is already active |
| Click an app with multiple windows | The blue number shows its window count. Open its window picker when Application overview is enabled |
| Hover over a running app | Show live window previews; single-window previews depend on the tooltip setting |
| Click a window preview | Activate that specific window |
| Click the red × in a preview's top-right corner | Request that specific window to close normally |
| Middle-click an app | Launch another instance, if the application supports it |
| Right-click an app | Open its context menu with applicable launch, window and pin actions |
| Drag an executable or shortcut onto the dock | Pin the app |
| Drag a pinned icon | Reorder it, or drag it off the dock to unpin |
| Drag the dock grip or empty dock surface | Reposition the dock |
| Scroll over a crowded dock | Browse additional icons |
| Click the status cluster | Open CleanDock's control center |
| Right-click the status cluster | Open Windows notifications |
| Right-click empty dock space | Access settings, taskbar options, native Windows features, startup, updates and Quit |

All four shortcuts can be customized or disabled in General → Keyboard Shortcuts. They are global and may take precedence over ordinary application shortcuts such as Save, New and Search. If a registration is already owned by another app, CleanDock reports that conflict. The existing emergency restore shortcut remains separate. Media shortcuts target the current session shown by CleanDock, if it supports that action.

Window grouping is by application executable identity; Windows native cross-application Snap Groups are not detected.

When a preview close button is clicked, the application receives a normal window-close request. The app may ask you to save unsaved work. CleanDock does not forcibly terminate it.

### Searching for apps and files

Open the launcher, type a search and choose **All**, **Apps** or **Files**. Click a result or press Enter to open the best match.

- Applications are discovered through Windows AppsFolder, per-user and shared Start Menu/Desktop shortcuts, and registered Win32 App Paths.
- System entries include Recycle Bin, File Explorer, This PC, Control Panel and Network.
- App icons are extracted from the Windows Shell where available; a neutral icon is used if extraction fails.
- Choose **Pin** or **Unpin** beside an application to manage its dock shortcut.
- Choose **Location** next to a file to open its location in File Explorer.
- **Refresh** rebuilds the application list and can refresh file search results.

File search indexes names and paths in the current user's Desktop, Documents, Downloads, Pictures, Music and Videos. It does not read file contents. The bounded index skips hidden/system files and nested reparse-point directories, and supports exact absolute local paths.

CleanDock cannot guarantee discovery of every portable executable or application hidden from Windows' registered application sources. Use file search for a known executable or drag it onto the dock manually.

### Control center

| Control | What it does |
| --- | --- |
| Wi-Fi | View nearby networks, connection state and saved profiles; connect, disconnect or forget supported networks |
| Bluetooth | View paired or discoverable devices, request pairing/removal and toggle radio state when permitted |
| Volume | Adjust the real default audio endpoint and mute/unmute |
| Sound output | View available devices and open Windows sound settings when necessary |
| Brightness | Adjust compatible displays supported by Windows' brightness provider |
| Battery | View percentage, charging state, battery saver and remaining time or battery health when reported |
| Media | View song/video information and thumbnail artwork; skip, play or pause the active media session |
| Accessibility, airplane mode, night light | Open available controls and relevant native Windows settings |

Radio access, network information, pairing, brightness and battery health depend on hardware, drivers and Windows permissions. External monitors may require their own brightness controls. Windows may ask for Wi-Fi location consent or Bluetooth pairing confirmation. Media artwork depends on what Spotify, browsers or other media applications expose through Windows' media-session API.

### Widgets and additional quick controls

The dock's Widgets button opens the native Windows Widgets board. It respects
the available Windows Widgets preference and can be hidden in CleanDock
Appearance settings. Windows does not expose an API to embed arbitrary
Explorer taskbar widgets in CleanDock; their original native content is not
copied. Quick toggles for Airplane mode and Night light use the Windows
accessibility provider on demand. The native flyout may appear; if Windows
does not expose those controls (including localized or unsupported builds),
right-click the CleanDock tile to open its Windows settings.
Brightness is hardware-dependent: WMI is used on supported single-display
systems, and compatible external monitors can use DDC/CI when enabled.

## Settings

### System

- Floating or Replacement mode.
- Prevent native taskbar edge reveal.
- Reserve a bottom work-area strip (optional).
- Configurable global launcher and media shortcuts; native Windows-key suppression in Replacement mode.
- Launch when I sign in.
- Restore taskbar, refresh system status and quit CleanDock.

### Appearance

- Follow Windows, Light or Dark theme.
- Dock height, icon size and icon spacing.
- Hover zoom and dock opacity.
- Smooth animations and compact rendering.
- Running application visibility, app-name tooltips and clock.
- Display selection, reset dock position and reset appearance.

Dock height and icon size have separate controls. The minimum dock height follows the icon dimensions so the icons cannot be clipped by an undersized dock. Use **Compact dock (minimum fit)** for the smallest supported height with your current icon size.

### Updates

- View the installed version.
- Enable or disable automatic update checks.
- Check GitHub for a newer stable release.
- Download and install an available update.

## Replacement mode and recovery

CleanDock enables Windows' native auto-hide state through the AppBar API. With edge suppression enabled, a visibility guard attempts to keep Explorer's primary and secondary taskbar windows hidden using DWM cloaking or reversible hide operations.

The app does **not** replace the Windows shell, kill Explorer, install a driver, or permanently change undocumented taskbar configuration. Suppression and keyboard remapping are best-effort and depend on Windows compatibility.

- Native taskbar state and owned visibility changes are recorded before modification.
- Switching to Floating mode or quitting CleanDock restores the original taskbar state.
- A separate watchdog helps recover taskbar visibility after an unexpected process exit.
- If you explicitly turn off native auto-hide in Windows Settings, CleanDock relinquishes Replacement mode.
- The optional bottom-strip reservation changes usable work area only when appropriate. It is off by default to avoid a full-width wallpaper band.

If the native taskbar does not return, open **CleanDock Settings → System → Restore taskbar** or quit CleanDock. If needed, run the following for an installed copy after quitting the app:

```powershell
& "$env:LOCALAPPDATA\Programs\CleanDock\cleandock.exe" --restore-taskbar
```

For a portable installation, run `cleandock.exe --restore-taskbar` using its actual path. If Explorer is unresponsive, restart Windows Explorer through Task Manager and retry.

The Windows-key hook consumes standalone left/right Windows-key taps in the supported replacement configuration and replays key combinations on a best-effort basis. Protected/elevated foreground apps, secure desktops, remote sessions and third-party keyboard remappers can affect its behavior. Switch to Floating if you prefer the native Windows Start menu. When enabled, Ctrl + K is registered independently of Windows-key suppression. The keyboard shortcuts are off by default because they are system-wide and can take keys such as Ctrl + S from other apps.

## Software updates

CleanDock checks for updates on startup and approximately every two minutes when automatic checks are enabled. An available release remains listed until you act on it or check again.

1. Open **CleanDock Settings → Updates**.
2. Choose **Check for updates** if needed.
3. When a newer version is available, select **Download & install**.
4. Confirm through the custom installer. CleanDock cooperatively shuts down, restores the taskbar as needed and the installer replaces the app and relaunches it.

Automatic checking is not the same as unattended installation: the current in-app update flow requires user confirmation.

Only public, stable GitHub releases with a newer version are eligible. Downloads are validated against the exact installer filename, declared size, SHA-256 checksum and GitHub asset digest when available. The HTTPS download is restricted to supported GitHub endpoints.

No GitHub access token is required for the public release feed. Checksums validate integrity against the configured repository; they are not a substitute for Authenticode signatures.

## Uninstall

Use **Windows Settings → Apps → Installed apps → CleanDock → Uninstall**, or the **Uninstall CleanDock** Start menu shortcut.

The installed uninstaller requests a cooperative shutdown, restores the Windows taskbar, removes the startup registration, installed files and shortcuts, and offers to remove saved settings. Recovery failures are reported instead of blindly removing files.

For the portable version, disable startup, restore the taskbar and quit CleanDock before deleting the extracted application directory.

Settings and pins are stored in:

```text
%APPDATA%\CleanDock\settings.toml
```

The same folder contains taskbar recovery journals and the startup-task registration marker. Do not delete recovery journals while the native taskbar is hidden.

---

## Developer guide

### Prerequisites

Install:

- [Rust](https://rustup.rs/) using the current stable MSVC toolchain.
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with **Desktop development with C++** and the Windows SDK.
- [Git](https://git-scm.com/) for repository and release operations.
- [Inno Setup 6](https://jrsoftware.org/isdl.php) for packaging installers.

Clone the source:

```powershell
git clone https://github.com/CleanDock-Org/CleanDock.git
cd CleanDock
rustup default stable
rustup target add x86_64-pc-windows-msvc
rustup component add rustfmt
```

If you already have a CleanDock checkout, apply changed source files to that checkout instead. Preserve your existing `.git` directory.

### Development and testing

From the project root:

```powershell
cargo fmt --all
cargo check --locked --all-targets --target x86_64-pc-windows-msvc
cargo test --locked --target x86_64-pc-windows-msvc
cargo run
```

For an optimized build:

```powershell
cargo run --release --locked --target x86_64-pc-windows-msvc
```

To build the main executable without launching it:

```powershell
cargo build --locked --release --bin cleandock --target x86_64-pc-windows-msvc
```

The optimized executable is written to:

```text
target\x86_64-pc-windows-msvc\release\cleandock.exe
```

The release build hides the console window. You can also run `.\build.ps1 -Run` to test, build and launch the optimized app using the project's build script.

### Build Windows installers

```powershell
.\build.ps1 -Package
```

The build script detects Inno Setup in the user's local Programs folder, the standard Program Files locations or PATH. It installs the required Rust target, runs tests, builds the application and three installer executables, compiles the Inno Setup installation engine, embeds that engine into the custom installer, and generates the portable ZIP and checksums.

The finished downloads are in the project root's **`dist\`** directory.

| File | Purpose |
| --- | --- |
| `CleanDock-Setup-<version>.exe` | Custom graphical offline installer with embedded Inno Setup engine |
| `CleanDock-Downloader.exe` | Graphical online downloader and installer launcher |
| `CleanDock-Web-Installer.exe` | Rust-based graphical web installer that obtains the latest stable setup |
| `cleandock-v<version>-x86_64-pc-windows-msvc.zip` | Portable Windows x64 application |
| `SHA256SUMS.txt` | SHA-256 hashes for the four distributed assets |

All packages use the public release repository `CleanDock-Org/CleanDock` by default. The script can also infer the GitHub repository from the current Git origin or accept an explicit override:

```powershell
.\build.ps1 -Package -Repo owner/repository
```

The repository value is embedded into the compiled update checker and downloaders. The current packaged web installer is the Rust executable; the older PowerShell bootstrap source remains in the installer directory.

After packaging, the release verification script can check the expected asset names, executable format and checksums:

```powershell
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
.\Updates\verify-package.ps1 -Directory dist -Version $version
```

### Add an icon to Windows executables (optional)

The project already includes a multi-resolution Windows icon at `Icons/cleandock.ico`. To embed it in the web installer and other Rust executables, add the resource build dependency from the project root:

```powershell
cargo add winresource --build
```

Create `build.rs` beside `Cargo.toml`:

```rust
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Icons/cleandock.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        winresource::WindowsResource::new()
            .set_icon("Icons/cleandock.ico")
            .compile()
            .expect("Could not embed the CleanDock icon");
    }
}
```

Run `cargo check` to update the lockfile and verify the resource build, then run `.\build.ps1 -Package`. The newly compiled executables should contain the Windows icon. The resource compiler is part of the Windows SDK installed with the Visual Studio C++ Build Tools.

Commit the new build script, updated Cargo.toml and Cargo.lock with the next release. Build the icon into the executable before packaging so the generated SHA-256 checksums remain correct.

### Publish a release automatically

Run the following from the **main** branch after reviewing and testing your changes:

```powershell
git status --short
git add .
git diff --cached --stat
.\release.ps1 patch
```

Review the list of staged changes before running the release script. Do not commit credentials, local build artifacts or unrelated files.

The existing release script:

1. Fetches remote tags and checks that your local branch includes the remote main branch.
2. Chooses the next version using Cargo.toml and existing stable version tags.
3. Updates Cargo.toml and refreshes Cargo.lock through Cargo.
4. Checks and formats the source.
5. Creates the release commit and annotated version tag.
6. Pushes the commit and tag to GitHub atomically.

There is no need to manually edit Cargo.toml, run a separate Cargo release command, or upload the five release assets yourself. Select the bump type as needed:

```powershell
.\release.ps1 patch
# OR:
.\release.ps1 minor
# OR:
.\release.ps1 major
```

You may also supply an explicit stable version greater than the current manifest version and latest stable tag, for example `.\release.ps1 0.6.0` when that version is new.

After the push, [GitHub Actions](https://github.com/CleanDock-Org/CleanDock/actions) builds and tests the tagged source, packages Windows executables, verifies checksums, uploads the build artifact and publishes the stable release with all five files.

Wait until the workflow succeeds and the [release](https://github.com/CleanDock-Org/CleanDock/releases) is public before testing the update checker. Existing releases are not silently overwritten.

### Build or publish using GitHub Actions

If you do not need to create a release locally:

1. Push the intended source to GitHub, including both workflow files under `.github/workflows/` and the installer scripts.
2. Open **Actions → Build Windows installer and release → Run workflow**.
3. Leave **Publish to GitHub Releases** unchecked for a build-only run.
4. Download the **`CleanDock-Windows-<version>`** artifact from the successful workflow. It is retained for 30 days.

To publish manually through Actions, select the default branch and enable **Publish to GitHub Releases**. The workflow validates a stable Cargo version and exact source commit, creates or verifies the matching tag and publishes the verified assets. A pushed matching version tag also triggers publication.

The separate **Windows checks** workflow verifies formatting, checks all Cargo targets and runs Windows-target tests on main and pull requests.

## Troubleshooting

### CleanDock does not start when I sign in

- Open the installed app and enable **System → Launch when I sign in**.
- Confirm Replacement mode is selected if you want to use it instead of the Windows taskbar.
- If necessary, turn startup off and back on to refresh the task registration.
- Check **Task Scheduler → Task Scheduler Library** for the CleanDock logon task.

In PowerShell, you can inspect the task for your user account:

```powershell
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
Get-ScheduledTask -TaskName "CleanDock-Logon-$sid"
```

If Windows rejects registration, verify that Task Scheduler is available and that account policy permits per-user tasks. Enterprise-managed PCs may restrict this feature.

### Release has no matching Windows installer

The release tag, Cargo version and installer filename must match exactly. For example, a release tagged `v0.5.12` requires `CleanDock-Setup-0.5.12.exe` and a corresponding `SHA256SUMS.txt`.

Do not rename an old setup executable to match a new version: rebuild the intended version so the binary, filename and checksum agree.

Inspect the latest publicly published release:

```powershell
$r = Invoke-RestMethod "https://api.github.com/repos/CleanDock-Org/CleanDock/releases/latest"
$r.tag_name
$r.assets | Select-Object name
```

GitHub's automatically generated source-code ZIP and TAR files are not the Windows installer assets. A release must be public, non-draft and not a prerelease for the updater to discover it.

### Inno Setup cannot be located

Install Inno Setup 6. If it is already installed under your user account, check:

```powershell
Test-Path "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
```

Then rerun `.\build.ps1 -Package`. The current build script searches that location automatically. A custom installation path may need to be added to PATH.

### Cargo is waiting for a build-directory lock

Another Cargo build, test, check or development session may be running. Let it finish or stop the extra build you started. Then retry the command.

### Icons or app search results are missing

Refresh the CleanDock launcher. Registered applications and shortcuts are discovered through the Windows Shell; unregistered portable apps may need to be pinned manually. Actual icons may be unavailable for certain Shell items.

### Media artwork or controls are missing

Play media in a player or browser that exposes a Windows media session. Some apps do not publish thumbnails or all playback commands, so CleanDock displays a neutral fallback and disables unsupported controls.

### A native taskbar, keyboard shortcut or thumbnail behaves incorrectly

Use Floating mode, disable the relevant replacement option or restore the original taskbar. DWM previews and input hooks depend on Windows' shell and foreground input permissions. Some minimized, protected or hardware-accelerated windows may not produce usable thumbnails.

## Project structure

| File or directory | Responsibility |
| --- | --- |
| `src/main.rs` | Application startup, maintenance commands and worker initialization |
| `src/app.rs` | Dock rendering, layout, actions, settings window integration and update timer |
| `Icons/` | All original icon and installer image assets |
| `Updates/` | Update checks, installer verification, update UI, changelog and online installer tools |
| `src/ui/` | General, Desktop & Dock and shortcut Settings pages |
| `src/shortcuts.rs`, `src/platform/input/global_hotkeys.rs` | Shortcut definitions and Windows registration |
| `src/controls.rs` | Launcher, control center, media card, settings UI and UI tests |
| `src/settings.rs` | Preference defaults, validation, persistence and migration |
| `src/geometry.rs` | Dock and popup layout geometry |
| `src/platform/system/autostart.rs` | Per-user logon/unlock task and legacy startup migration |
| `src/platform/desktop/taskbar.rs`, `appbar.rs`, `taskbar_visibility.rs` | Reversible replacement, work-area reservation and visibility recovery |
| `src/platform/input/win_key.rs`, `src/win_key_state.rs` | Windows-key suppression and tap/chord state machine |
| `src/platform/desktop/launcher.rs`, `icons.rs`, `file_search.rs` | Application discovery, real Shell icons and bounded file search |
| `src/platform/desktop/preview.rs` | Live DWM window thumbnails, window selection and close buttons |
| `src/platform/devices/media.rs` | Media-session events, playback commands and track/video artwork |
| `src/platform/desktop/menu.rs` | Native context menus |
| `src/platform/desktop/theme.rs`, `monitors.rs` | Windows appearance and monitor integration |
| `src/platform/devices/audio.rs`, `power.rs`, `net.rs`, `wifi.rs`, `bluetooth.rs`, `brightness.rs` | System-control backends |
| `Updates/updater.rs`, `Updates/update_state.rs` | Stable release checks, verified downloads and update state |
| `src/bin/setup.rs`, `Updates/downloader.rs`, `Updates/web_installer.rs` | Custom graphical installer and online downloaders |
| `src/platform/system/maintenance.rs`, `installer/cleandock.iss` | Safe update, installation and uninstallation |
| `build.ps1`, `release.ps1` | Local Windows builds, packaging and automated releases |
| `.github/workflows/` | GitHub Actions validation and publishing |

## Privacy and permissions

For the project website, visit [desktopui.1chenyip.dev](https://desktopui.1chenyip.dev).

CleanDock runs in user space with normal user privileges. It uses native Windows APIs for system integrations, including radio access requested from user actions and best-effort replacement of the visible taskbar. It does not record typed text, passwords or general keyboard input. Windows manages saved Wi-Fi credentials.

File search examines local filenames and paths rather than file contents. The update checker accesses the configured GitHub repository, and the updater does not require a private GitHub token for a public release.

## Validation

Unit tests cover settings migration, search ranking, geometry, Windows-key state, window-preview hit targets, update integrity and several UI/system-state regressions. Passing a build or automated test does not guarantee hardware compatibility.

Use [WINDOWS-TEST-CHECKLIST.md](WINDOWS-TEST-CHECKLIST.md) before publishing, particularly after changes to startup, Explorer replacement, Windows-key shortcuts, monitor DPI, media playback, previews or installation. Test sign-in, application upgrades, exit and uninstall on Windows 11.

For problems, include your CleanDock version, Windows build, steps to reproduce and relevant compiler or application errors in a [GitHub issue](https://github.com/CleanDock-Org/CleanDock/issues).


## Maintaining release notes

Before releasing a new version, replace the contents of the repository's
`CHANGELOG.md` with the changes for that version. The file is embedded in
CleanDock's Updates tab when compiled. GitHub Actions also uses the same file
as the release description, so older CleanDock versions can show the upcoming
release's notes before installation.

After editing the source and changelog:

```powershell
cargo fmt --all
cargo test --locked --target x86_64-pc-windows-msvc
git add .
git commit -m "Improve CleanDock and update release notes"
.\release.ps1 patch
```

---

<div align="center">

**CleanDock — a cleaner Windows desktop.**

[Official website](https://desktopui.1chenyip.dev) · [Download](https://github.com/CleanDock-Org/CleanDock/releases/latest/download/CleanDock-Web-Installer.exe) · [GitHub](https://github.com/CleanDock-Org/CleanDock)