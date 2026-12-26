<div align="center">

# DesktopUI

### Your desktop, your way.

A modern, macOS-inspired dock and desktop customization experience for Windows 11. DesktopUI brings your applications, window management, media, and everyday system controls together in one customizable interface.

[![Download DesktopUI](https://img.shields.io/badge/Download-DesktopUI-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/DesktopUI-Team/DesktopUI/releases/latest/download/DesktopUI-Web-Installer.exe)
[![Official website](https://img.shields.io/badge/Official-Website-2563EB?style=for-the-badge)](https://desktopui.1chenyip.dev/#)

[![Latest release](https://img.shields.io/github/v/release/DesktopUI-Team/DesktopUI?label=Latest%20release)](https://github.com/DesktopUI-Team/DesktopUI/releases/latest)
[![Windows checks](https://github.com/DesktopUI-Team/DesktopUI/actions/workflows/check.yml/badge.svg)](https://github.com/DesktopUI-Team/DesktopUI/actions)
![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust](https://img.shields.io/badge/Built%20with-Rust-orange?logo=rust&logoColor=white)

[Website](https://desktopui.1chenyip.dev/#) · [Releases](https://github.com/DesktopUI-Team/DesktopUI/releases) · [What's New](CHANGELOG.md) · [Report an Issue](https://github.com/DesktopUI-Team/DesktopUI/issues)

</div>

---

## Overview

DesktopUI gives Windows a flexible desktop experience without replacing the Windows shell. It combines a customizable dock, searchable application launcher, live window previews, an optional top bar, media controls, and a dedicated settings application.

Use DesktopUI alongside the native Windows taskbar in **Floating mode**, or opt in to **Replacement mode** to use DesktopUI as your primary dock.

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
| Feature | Description |
| --- | --- |
| **Customizable dock** | Pin, reorder and launch applications, customize icon size, dock size, spacing, opacity, themes, and animations. |
| **Application launcher** | Search installed apps, Windows system shortcuts, and optionally personal filenames. Pin apps directly from the launcher. |
| **Live window previews** | Preview and switch between running windows using native Windows DWM thumbnails. |
| **Desktop & TopBar** | Configure dock positioning, auto-hide, multi-monitor behavior, and an optional top bar. |
| **Control Center** | Access supported Wi-Fi, Bluetooth, volume, brightness, battery information, media, and other quick controls. |
| **Media playback** | Display current media information, album artwork when available, and playback controls. |
| **Notifications** | Optional notification badges and attention indicators, subject to Windows permissions. |
| **Personalization** | Light and dark themes, configurable glass materials, icon styles, animation profiles, and layout preferences. |
| **Searchable settings** | Find individual preferences and navigate directly to their settings sections. |
| **Accessibility** | Reduced motion, high-contrast settings, configurable global shortcuts, and presentation mode. |
| **Performance controls** | Adaptive rendering, cached artwork, background workers, low-resource mode, and inactive-display suspension. |
| **Privacy & Safety** | Permission controls, system-modification warnings, configuration backups, recovery tools, diagnostic information, and compatibility checks. |
| **Software updates** | In-app update checks, verified installer downloads, and a What's New page. |

Feature availability depends on your Windows version, hardware, drivers, permissions, and other applications.

## Download & installation

### System requirements

- Windows 11 (build 22000 or newer).
- 64-bit x86-64 compatible Windows PC.
- Internet connection for the web installer and online update checks.
- Administrator access is not normally required.

### Recommended: DesktopUI Web Installer

**[Download DesktopUI-Web-Installer.exe](https://github.com/DesktopUI-Team/DesktopUI/releases/latest/download/DesktopUI-Web-Installer.exe)**

The web installer obtains the latest stable setup from the official GitHub release feed.

1. Download and open **DesktopUI-Web-Installer.exe**.
2. Select **Download & install**.
3. Allow the installer to download and verify the setup package.
4. Confirm **Install DesktopUI** when prompted.
5. Launch DesktopUI from the Start menu if it does not open automatically.

You can also download DesktopUI from the [official website](https://desktopui.1chenyip.dev/#).

### Alternative downloads

All available packages and their checksums are listed on the [GitHub Releases page](https://github.com/DesktopUI-Team/DesktopUI/releases).

| Download | Description |
| --- | --- |
| `DesktopUI-Web-Installer.exe` | Recommended online installer. |
| `DesktopUI-Setup-<version>.exe` | Full offline installer. |
| `DesktopUI-Downloader.exe` | Graphical downloader for the stable installer. |
| `DesktopUI-v<version>-x86_64-pc-windows-msvc.zip` | Portable Windows x64 build. |
| `SHA256SUMS.txt` | SHA-256 checksums for release assets. |

For the portable version, extract the ZIP to a permanent folder before opening `DesktopUI.exe`. If you enable startup, keep the executable in a stable location. To stay portable when updating, download and extract a new portable ZIP manually.

Download only from official project sources. Installer signatures depend on the release's signing configuration; check the published SHA-256 checksum and signature, if provided.

### Upgrading from CleanDock

DesktopUI is the renamed CleanDock project. For the first upgrade, download and run the new DesktopUI installer manually, as previous builds may not recognize the renamed installer asset.

The existing installation identity and compatible settings profile are retained to help preserve pinned apps, preferences, and taskbar recovery information. See [MIGRATION.md](MIGRATION.md) for more details.

## Getting started

1. Open **DesktopUI Settings** from the dock or Control Center.
2. Under **General → Taskbar Integration**, choose Floating or Replacement mode.
3. Customize your dock under **Desktop & Dock**.
4. Review permissions and safety options before enabling system integrations.
5. Enable **Launch when I sign in** under **General → Startup & Maintenance** if desired.

### Dock modes

| Mode | Behavior |
| --- | --- |
| **Floating** | Keep the native Windows taskbar visible and use DesktopUI alongside it. |
| **Replacement** | Hide the native Windows taskbar using reversible desktop integration. |

DesktopUI uses a per-user startup task when launch at sign-in is enabled. It starts within your interactive Windows session, not before sign-in. Explorer and the native taskbar may appear briefly while Windows initializes.

### Dock and launcher controls

| Action | Result |
| --- | --- |
| Click the Windows logo | Open or close the Windows Start menu |
| Right-click the Windows logo | Open DesktopUI's app and file launcher |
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
| Click the Windows logo | Open the Windows Start menu. |
| Right-click the Windows logo | Open the app and file launcher. |
| Click an app | Launch, activate, or minimize it as applicable. |
| Hover over a running app | View its available window previews. |
| Click a window preview | Switch to that window. |
| Click a preview's close button | Request the window to close normally. |
| Right-click an app | Open its context menu. |
| Drag an app onto the dock | Pin the application. |
| Drag a pinned icon | Reorder or remove its shortcut. |
| Scroll over a crowded dock | Browse overflow icons. |
| Click the status cluster | Open Control Center. |
| Right-click empty dock space | Open dock actions and settings. |

### Keyboard shortcuts

| Default shortcut | Action |
| --- | --- |
| `Ctrl + K` | Open or close the launcher. |
| `Ctrl + Space` | Play or pause media. |
| `Ctrl + N` | Next track. |
| `Ctrl + S` | Previous track. |
| `Ctrl + Alt + Shift + D` | Emergency Windows desktop restoration, when registered. |

Global launcher and media shortcuts are customizable in **General → Keyboard Shortcuts**. Other apps and Windows may reserve the same shortcuts; DesktopUI reports registration conflicts where detected.

## Settings

| Page | Purpose |
| --- | --- |
| **General** | Taskbar integration, startup and maintenance, notifications, and keyboard shortcuts. |
| **Desktop & Dock** | Appearance, dock and icons, position and displays, TopBar, animations, and performance. |
| **Control Center** | Quick controls, sound, display, and media preferences. |
| **App Updates** | Installed version, update checks, installation, and What's New. |
| **About** | App version, build details, and device information. |
| **Privacy & Safety** | Integration permissions, accessibility, local storage, backups, recovery, and diagnostics. |
| **Issues** | Bug reports, suggestions, and support through GitHub Issues. |

Use the settings search to locate individual options. The Privacy & Safety page also provides category resets, recent-change review, and recovery options for supported settings.

## Performance & resource management

DesktopUI includes several optimizations intended to reduce background activity:

- Windows event-based detection with fallback polling.
- Adaptive background polling and rendering rates.
- Asynchronous icon loading and persistent icon caching.
- Low-resource and battery-aware animation settings.
- Inactive-display suspension and fullscreen-aware behavior.
- Coalesced settings writes, bounded write budgets, and a final-save path.
- Background worker health monitoring and performance diagnostics.

These features help limit unnecessary CPU, GPU, memory, and disk activity. Actual resource use varies with your enabled settings, applications, hardware, display count, and Windows configuration.

## Privacy & Safety

DesktopUI provides controls for choosing which desktop and system integrations to enable.

- Protected system modifications require confirmation.
- Restore normal Windows desktop behavior from Privacy & Safety.
- Pause desktop integrations and manage notification or session permissions.
- Review compatibility information, application exclusions, and local activity.
- Back up, import, export, and restore supported configuration data.
- Review diagnostic reports before sharing them with support.
- Personal file search, when enabled, indexes supported file names and paths rather than file contents.
- The Issues page opens GitHub; it does not submit feedback automatically through a Discord webhook.

Read the [Privacy Policy](https://desktopui.1chenyip.dev/privacy) and [Terms of Service](https://desktopui.1chenyip.dev/terms) for more information.

### Control Center compatibility

Some system controls depend on capabilities exposed by Windows and hardware providers. Wi-Fi and Bluetooth may require Windows consent or pairing confirmation, and external monitor brightness may depend on DDC/CI support.

Airplane mode does not automatically open Windows Quick Settings. Direct control is limited to an available, verified native switch; when unavailable, use the separate Windows Settings option. Night light and other quick controls may similarly require supported Windows integration or manual configuration.

## Recovery & troubleshooting

### Restore the Windows taskbar

DesktopUI is designed to restore the original taskbar configuration when switching to Floating mode or exiting normally. Recovery records and a separate watchdog help recover from unexpected shutdowns.

If the Windows taskbar is missing:

1. Open **Privacy & Safety → Restore Windows Desktop**.
2. Use the emergency restoration shortcut, **Ctrl + Alt + Shift + D**, if registered.
3. Quit DesktopUI before attempting command-line recovery.

For a default installed copy, open PowerShell and run:

```powershell
& "$env:LOCALAPPDATA\Programs\DesktopUI\DesktopUI.exe" --restore-taskbar
```

For an upgraded or portable installation, use the actual path to `DesktopUI.exe` instead. If Explorer is unresponsive, restart **Windows Explorer** through Task Manager and retry.

The Windows-key hook consumes standalone left/right Windows-key taps in the supported replacement configuration and replays key combinations on a best-effort basis. Protected/elevated foreground apps, secure desktops, remote sessions and third-party keyboard remappers can affect its behavior. Switch to Floating if you prefer the native Windows Start menu. When enabled, Ctrl + K is registered independently of Windows-key suppression. The keyboard shortcuts are off by default because they are system-wide and can take keys such as Ctrl + S from other apps.
DesktopUI does not replace the Windows shell or install a driver. Taskbar suppression is best-effort; third-party desktop customization tools and Windows updates may affect compatibility.

### Common issues

- **DesktopUI does not start at sign-in:** check General → Startup & Maintenance and the DesktopUI task in Windows Task Scheduler.
- **An icon is missing:** refresh application discovery; some Windows Shell entries do not expose usable icons.
- **A quick control is unavailable:** confirm that Windows and the device support it, then use the native settings option when necessary.
- **A global shortcut does not work:** choose an alternative combination if Windows or another application already owns it.
- **An update is not available:** check the latest public stable release and confirm its matching setup asset and checksum file are present.

## Software updates

Open **Settings → App Updates** to check for a new version, view What's New, and download an available update.

DesktopUI uses the public [DesktopUI GitHub Releases](https://github.com/DesktopUI-Team/DesktopUI/releases) feed by default. Available installers are checked against the expected asset filename, size, and published SHA-256 checksum, with GitHub asset-digest validation when available.

Automatic update checks can be disabled. Installation requires confirmation; automatic checking does not mean unattended installation. The installer requests a cooperative shutdown and restores the native taskbar as necessary before replacing application files.

View the [changelog](CHANGELOG.md) for the latest changes.

## Uninstall

To uninstall an installed copy, open **Windows Settings → Apps → Installed apps → DesktopUI → Uninstall**, or use the Uninstall DesktopUI Start menu shortcut.

The uninstaller requests a safe shutdown, restores the Windows taskbar, removes the startup registration, and offers to remove saved preferences.

For a portable copy, disable startup, restore the taskbar, and exit DesktopUI before deleting its extracted directory.

By default, new profiles are stored in:

```text
%APPDATA%\DesktopUI\settings.toml
```

Existing CleanDock profiles may continue to use their original directory. Do not remove taskbar recovery records while Replacement mode is active.

---

## Building from source

### Prerequisites

- [Rust](https://rustup.rs/) with the stable MSVC toolchain.
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with Desktop development with C++ and the Windows SDK.
- [Git](https://git-scm.com/).
- [Inno Setup 6](https://jrsoftware.org/isdl.php) for Windows installer packaging.

### Clone and run

```powershell
git clone https://github.com/DesktopUI-Team/DesktopUI.git
cd DesktopUI
rustup default stable
rustup target add x86_64-pc-windows-msvc
rustup component add rustfmt
cargo run
```

### Check and test

```powershell
cargo fmt --all
cargo check --locked --all-targets --target x86_64-pc-windows-msvc
cargo test --locked --target x86_64-pc-windows-msvc
```

For an optimized executable:

```powershell
cargo build --locked --release --bin DesktopUI --target x86_64-pc-windows-msvc
```

Output:

```text
target\x86_64-pc-windows-msvc\release\DesktopUI.exe
```

### Build installers

```powershell
.\build.ps1 -Package
```

To rebuild the distribution directory from scratch, remove its old generated artifacts first:

```powershell
if (Test-Path .\dist) { Remove-Item -LiteralPath .\dist -Recurse -Force }
.\build.ps1 -Package
```

The script runs tests, builds the app and installers, packages the offline setup and portable ZIP, and generates checksums. Completed packages are placed in `dist\`.

The optional `DESKTOPUI_UPDATE_REPO` environment variable or `-Repo owner/repository` argument changes the embedded update repository for deliberate custom builds. Official builds should use `DesktopUI-Team/DesktopUI`.

### Publish a release

Before publishing, update [CHANGELOG.md](CHANGELOG.md) with the changes for the upcoming release, complete the [Windows test checklist](WINDOWS-TEST-CHECKLIST.md), and verify the working tree and Git remotes.

```powershell
git add .
git commit -m "Prepare DesktopUI update"
.\release.ps1 patch
```

Use `minor` or `major` instead of `patch` when appropriate. The release script handles versioning and tagging, and [GitHub Actions](https://github.com/DesktopUI-Team/DesktopUI/actions) builds and publishes the release assets.

For an existing checkout, verify the remote before releasing:

```powershell
git remote -v
git remote set-url origin https://github.com/DesktopUI-Team/DesktopUI.git
git remote set-url --push origin https://github.com/DesktopUI-Team/DesktopUI.git
```

Do not release until the build and Windows tests pass. Microsoft Store publication and code signing are separate processes.

### Project structure

| Path | Purpose |
| --- | --- |
| `src/main.rs` | Application startup and command-line recovery. |
| `src/app.rs` | Dock behavior, rendering, and application state. |
| `src/controls.rs`, `src/ui/` | Settings, Control Center, launcher, and interface components. |
| `src/platform/` | Windows desktop, device, input, and system integrations. |
| `src/settings.rs` | Settings, persistence, validation, and backups. |
| `src/settings_writer.rs`, `src/write_budget.rs` | Coalesced preference writes and write-rate limits. |
| `Updates/` | Update management, web installer, downloader, and package verification. |
| `native/` | Native Windows components. |
| `config/artwork.ini`, `icons/` | Artwork configuration and supplied icons. |
| `installer/DesktopUI.iss` | Inno Setup installation engine. |
| `build.ps1`, `release.ps1` | Build, packaging, and release automation. |
| `.github/workflows/` | Windows validation and release workflows. |

## Issues & contributions

Have a bug, compatibility problem, or feature request? Open an issue on the [official GitHub issue tracker](https://github.com/DesktopUI-Team/DesktopUI/issues).

For bug reports, include:

- Your DesktopUI version and Windows build.
- A clear description and steps to reproduce.
- What you expected and what actually happened.
- Relevant error messages and optional screenshots.

Review diagnostic information before posting. Do not include credentials, personal data, or sensitive files in public issues.

For contributions, read [CONTRIBUTING.md](CONTRIBUTING.md) and the [project license](LICENSE) before submitting changes.

## Legal

DesktopUI is provided under the project's custom code license. The source-code permissions and restrictions on branding, interface designs, artwork, and redistribution are defined in [LICENSE](LICENSE). Third-party components remain subject to their own licenses.

DesktopUI is an independent desktop customization project for Windows. It is not affiliated with or endorsed by Microsoft or Apple.

- **Official website:** [desktopui.1chenyip.dev](https://desktopui.1chenyip.dev/#)
- **Terms of Service:** [Read the Terms of Service](https://desktopui.1chenyip.dev/terms) · [Repository copy](Terms%20of%20Service.md)
- **Privacy Policy:** [Read the Privacy Policy](https://desktopui.1chenyip.dev/privacy) · [Repository copy](Privacy%20Policy.md)
- **License:** [LICENSE](LICENSE)

---

<div align="center">

**DesktopUI** — Built for a more personal Windows desktop.

[Website](https://desktopui.1chenyip.dev/#) · [Download](https://github.com/DesktopUI-Team/DesktopUI/releases/latest/download/DesktopUI-Web-Installer.exe) · [GitHub](https://github.com/DesktopUI-Team/DesktopUI) · [Issues](https://github.com/DesktopUI-Team/DesktopUI/issues)

</div>