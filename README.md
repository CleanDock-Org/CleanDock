# CleanDock 0.5.1

A user-space Windows 11 dock in Rust, with a distinct, macOS-inspired floating application shelf and a custom control center. It can coexist with Explorer's taskbar or use a reversible replacement mode.

## What's new in 0.5.1

- Compact rendering uses a dock-sized native surface rather than a monitor-sized transparent window, expanding for the open panel or an active drag. Appearance → Compact rendering can restore the full-monitor compatibility mode.
- Coalesced window events, deduplicated snapshots, cached process lookups during enumeration, and idle animation settling reduce unnecessary work.
- CleanDock Settings is a permanent built-in pinned tile, also available through launcher search. The launcher button uses a four-pane Windows logo.
- A missing public stable release now produces a clearer update-check message.

Windows hardware testing is still required, especially for monitor DPI transitions, native resize/drag behavior and actual GPU/frame-rate measurements.

## Build and run on Windows

1. Install the current stable Rust toolchain and **Visual Studio Build Tools** with the Desktop development with C++ workload and Windows SDK.
2. Extract this ZIP to a separate directory or copy its source into your existing CleanDock Git project (keep your own `.git` folder).
3. From the project root in PowerShell:

   ```powershell
   rustup default stable
   rustup target add x86_64-pc-windows-msvc
   cargo test --locked --target x86_64-pc-windows-msvc
   cargo run --locked --release --bin cleandock --target x86_64-pc-windows-msvc
   ```

For a standalone release binary, use `cargo build --locked --release --bin cleandock --target x86_64-pc-windows-msvc`. The result is `target\x86_64-pc-windows-msvc\release\cleandock.exe`. The release build has no console window. This archive contains **source code**, not a prebuilt installer or executable.

## Build installer, downloader and uninstaller

Install **Inno Setup 6** from https://jrsoftware.org/isinfo.php as well as the Rust and Windows C++ tools above. Then run:

```powershell
.\build.ps1 -Package
```

The build uses `Aidenthebest6789/CleanDock` (from the original project's Git origin) unless an explicit `-Repo owner/repository`, the release CI environment, or a GitHub origin in your checkout overrides it. The repository must be public for the unauthenticated online downloader and update checker to work. To run a local development build without packaging, use `.\build.ps1 -Run`.

`dist\` contains:

- **CleanDock-Downloader.exe** — lightweight-in-purpose graphical online installer; discovers the latest stable GitHub release, displays its version and download size, verifies SHA-256, and opens the setup wizard. It is a Rust/egui desktop executable, not a web page.
- **CleanDock-Setup-0.5.1.exe** — offline branded wizard with per-user install directory, optional startup and desktop shortcut, Start menu entry, and launch-on-finish. It preserves pins and layout.
- **cleandock-v0.5.1-x86_64-pc-windows-msvc.zip** — portable binary for users who prefer to extract it, also compatible with the legacy 0.4.x updater.
- **SHA256SUMS.txt** — exact asset names and SHA-256 hashes.

Setup registers an uninstaller in Windows Settings → Apps → Installed apps and provides a Start menu Uninstall CleanDock shortcut. The uninstaller requests a cooperative shutdown and waits for confirmed taskbar recovery; it does not terminate Explorer or force-kill processes. It removes installed application files, shortcuts, startup registration and the installed-app entry. Users may choose whether to remove saved pins and preferences; recovery journals are not blindly deleted. A 0.4.x dock must be quit manually before upgrading if it does not respond to the new maintenance event. Setup aborts before replacing files if recovery fails.

### Build and publish without local Windows compilation

1. Push the project's updated source, including the hidden `.github/workflows/release.yml` folder and the `installer/verify-package.ps1` script, to your GitHub repository's default branch.
2. Open [Actions](https://github.com/Aidenthebest6789/CleanDock/actions) → **Build Windows installer and release** → **Run workflow**.
3. Leave **Publish to GitHub Releases** unchecked for a build-only run. The Windows runner builds and tests the app, compiles Inno Setup, checks the executable files and checksums, and uploads an artifact named `CleanDock-Windows-0.5.1`. Download that ZIP from the finished run's Artifacts section. It contains the actual setup and downloader EXEs, the portable app ZIP and checksums. No local Rust or Inno Setup installation is needed for this route. The artifact lasts 30 days.
4. To publish, check **Publish to GitHub Releases** when running the workflow on the default branch. It uses the stable Cargo.toml version, creates a matching tag if absent, verifies that the tag resolves to the built commit, then publishes the release with all assets. Alternatively, a pushed version tag automatically triggers the same publication.

For a subsequent release, update both Cargo.toml and Cargo.lock (e.g. 0.5.1 → 0.5.2), commit and push the project changes, then run the workflow with Publish enabled. Or push a matching tag:

```powershell
git tag v0.5.2
git push origin v0.5.2
```

Use the tag corresponding to the version actually in your project. The packaging job has read-only repository access; the separate publishing job has only the required contents-write access. Releases are created after all artifacts have passed validation, and the CLI uploads the assets before making the draft public. Existing releases are never silently replaced; if a failed upload leaves a draft, inspect it before retrying. Publish only after reviewing changes. Manual publication is restricted to the default branch.

The build artifact's files are verified for PE signatures and expected architecture (the setup launcher may be 32-bit while installing the x64 app), exact filenames and SHA-256. This does not replace a real Windows installation/upgrade test or code signing. If your repository is private, the unauthenticated updater and web installer cannot access its releases.

### Small standalone web installer

`CleanDock-WebInstaller.exe` is an optional small online installer, separate from the full egui `CleanDock-Downloader.exe` compiled by release CI. It fetches the latest published version from the original public GitHub repository and opens the versioned setup only after size and SHA-256 verification, comparing the GitHub asset digest when available. It uses the built-in Windows PowerShell 5.1 and WinForms runtime to display progress and does not request administrator permissions or change PowerShell execution policy. It will report a missing release if the repository has not been published yet.

Its auditable source is `installer/web-bootstrap.rs` and `installer/web-bootstrap.ps1`. To compile the lightweight native launcher with the Rust MSVC target and bundled LLVM linker, even on a non-Windows host:

```powershell
rustc --edition 2021 --target x86_64-pc-windows-msvc -C panic=abort -C opt-level=s -C lto=fat -C codegen-units=1 -C linker=rust-lld -C link-arg=/NODEFAULTLIB -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup -C link-arg=/MANIFEST:EMBED "-C" "link-arg=/MANIFESTUAC:level='asInvoker' uiAccess='false'" -C strip=symbols installer/web-bootstrap.rs -o CleanDock-WebInstaller.exe
```

The standalone launcher embeds the PowerShell source as a command, encoded only to preserve quoting. It does not extract or execute anything other than the verified setup, and the script source is available for inspection. A Windows runtime has not been available for end-to-end testing this bootstrap. The main installer still requires Inno Setup on the Windows CI runner. Neither is Authenticode signed.

### In-app updates

Open **CleanDock settings → Updates**, or right-click the dock and choose **Check for updates**. Automatic checks run at startup and periodically (six-hour interval), unless disabled. Manual checks can run at any time. Only strictly newer stable releases are offered. Select Download & install to download the exact versioned setup EXE. The updater checks the exact release checksum and GitHub's asset digest when present, validates the expected size, restricts downloads to HTTPS GitHub endpoints, and displays progress or errors. The install wizard requires user confirmation; updates do not install silently or elevate CleanDock. Checksums verify integrity against the configured repository, not independent publisher identity. No GitHub token is required or stored for public releases. Private repositories are not supported.

## Controls

- Click the dock’s four-dot button to open CleanDock’s searchable app and file launcher. Choose All, Apps or Files, search by name or path and press Enter, or click a result. Apps are imported from the installed Windows AppsFolder and Start Menu shortcuts; Pin/Unpin adds or removes them directly from the dock. Use Location to reveal files in Explorer. This button no longer invokes the Windows Start menu. In Replacement mode, a solo left or right Windows-key press/release also opens or closes the launcher. In Floating mode the Windows key behaves normally. Windows-key combinations are replayed to Windows on a best-effort basis.
- Click a pinned/running application to launch, activate, minimize or cycle its windows. Middle-click launches another instance.
- Right-click an application for windows, pin/unpin, properties, show in folder, close window or **Run as administrator**.
- Hold the small grip at the top center or empty dock glass and drag to move the entire dock; the position is clamped to the selected monitor, remembered, and resettable in Appearance. Flyouts follow the dock and flip to fit the screen.
- Drag an executable or shortcut onto the shelf to pin. Reorder pinned apps by dragging; drag off the shelf to unpin. Scroll over the shelf when there are more icons than can fit.
- Click the system status cluster for CleanDock Control center. The gear opens **CleanDock settings**; the footer button opens the actual **Windows Settings** app.
- Right-click empty dock space for CleanDock settings, Windows taskbar settings, native Windows Search, Task View, Notifications and Quick Settings.
- The Appearance tab controls theme, icon size, magnification, opacity, animations, running apps, tooltips, clock and display. Icon size and zoom update the rendered dock without resizing the native window. The settings panel stays anchored; work-area changes are applied once edits settle.
- In Control center, click the Wi-Fi or Bluetooth arrow for a built-in device/network panel; the main tile toggles the radio when its state is known. The back button returns to Control center. Wi-Fi supports nearby networks, saved profiles, connection/disconnection and forgetting. Bluetooth supports finding, pairing and removing devices. Sound and display arrows open in-app controls. Device lists and search results scroll inside fixed headers and footers, and long device names are fitted instead of overflowing.
- File search indexes the current user’s Desktop, Documents, Downloads, Pictures, Music and Videos on demand, matching names and paths rather than file contents. It skips hidden/system entries and nested reparse points, limits a scan to about six seconds and 60,000 entries, caches results in memory briefly, and supports exact absolute local paths. This is not a full-drive or Windows Search content index. The native Start menu’s private pin layout is not imported; CleanDock retains its own dock pins.

The following previews were rendered directly from the control center, launcher, connectivity panels and preferences UI source using **example data**, not readings from a connected Windows machine.

![Control center preview](docs/control-center-preview.png)
![App settings preview](docs/preferences-preview.png)
![Updates tab example (mock release)](docs/updates-preview.png)
![Application launcher preview](docs/launcher-preview.png)
![App and file search preview](docs/launcher-search-preview.png)
![Wi-Fi preview](docs/wifi-preview.png)
![Bluetooth preview](docs/bluetooth-preview.png)

## Replacement and Windows integration

In **CleanDock settings → Taskbar & system**, choose **Replacement**. CleanDock uses Windows' documented AppBar API to enable the native taskbar's auto-hide state. By default, no work-area strip is reserved (the earlier default could leave a full-width band of wallpaper visible). Existing settings from schema v2 are migrated with reservation disabled once. Optionally enable Reserve bottom strip to reserve work area when the dock is at the bottom. The **Prevent native taskbar edge reveal** checkbox is enabled by default in Replacement mode: CleanDock attempts to cloak the verified primary and secondary Explorer taskbar windows through DWM, falling back to journaled visibility hiding where needed and rechecks their visibility on shell show events and periodically. Uncheck it to allow ordinary auto-hide edge reveal. The **Windows key opens CleanDock launcher** checkbox is enabled by default in Replacement mode. Turn it off to keep native Start without changing dock placement.

- The keyboard hook is installed only in Replacement mode with the checkbox enabled, and removed when switching to Floating, restoring the taskbar, or exiting. It defers a standalone physical Windows-key down and consumes the matching release to toggle CleanDock without invoking native Start. For a chord, it replays the Windows-key down and the other key through SendInput. This requires live compatibility testing; protected input and shortcut policies can prevent replay. Elevated or uninspectable foreground processes fail open to native input. No keystrokes are recorded and the hook does not require administrator rights.
- With edge suppression on, CleanDock attempts to keep the native taskbar windows hidden instead of simply letting Windows auto-hide them. This is a reversible, best-effort compatibility feature: Explorer owns the shell, and a Windows update, policy, Explorer restart or shell animation can still briefly show a native surface. There is no documented third-party API guaranteeing permanent suppression of the shell edge. CleanDock does not kill Explorer, disable the real tray process or replace the Windows shell.
- Turning off auto-hide from native Windows taskbar settings returns CleanDock to Floating mode. Follow Windows theme also works.
- Windows does not provide a public extension point that makes its entire built-in Taskbar Settings page configure a third-party dock. Dock-specific settings live in CleanDock.
- The previous auto-hide state and identities of each explicitly hidden or cloaked native taskbar window are journaled **before** modification, restored when exiting or switching modes, and recoverable by a separate watchdog process if the main process is killed. The visibility record includes process creation time, PID and window handle to avoid restoring stale handles across Explorer restarts. Journals survive a machine failure; only taskbar windows changed by CleanDock are restored.
- Recover manually if needed: close CleanDock, then run `cleandock.exe --restore-taskbar`. Alternatively, disable auto-hide in Windows Settings → Personalization → Taskbar while CleanDock is running to return to Floating mode. If Explorer has stopped responding, restart Explorer through Task Manager and retry restoration.
- If the original taskbar was already set to auto-hide, recovery preserves that original preference.
- Explorer restart and monitor changes invalidate the reserved-space registration; the active display is checked periodically.

## Actual system integrations

| Feature | Implementation |
|---|---|
| Initial state | UI event receiver is subscribed before workers start; periodic snapshots repair missed and stale updates |
| Battery | GetSystemPowerStatus plus WinRT PowerManager fallback; percentage, actual charging, plugged-in/idle, full, remaining time, battery saver, absent versus unknown |
| Battery health | Aggregate WinRT battery report; full-charge/design capacity, if provided by hardware |
| Audio | Core Audio default render endpoint; actual volume, mute, device name; endpoint re-resolved on change/refresh; in-app sound panel listing outputs; Windows Sound settings for output switching |
| Wi-Fi | WLAN current connection SSID/signal and Network List Manager connectivity; native WLAN scans and connection/disconnection; saved profiles, open/WPA2/WPA3 personal profile creation and explicit profile removal; WinRT radio toggle if allowed |
| Bluetooth | WinRT radio state, paired and discoverable classic/LE devices and connection status; pairing/removal via Windows DeviceInformation; user-triggered radio toggle |
| Brightness | Windows WMI monitor brightness provider via a hidden, non-elevated Windows PowerShell worker; writes coalesced and only on slider interaction |
| Accessibility, airplane mode, night light | In-app detail pages with available actions and explicit links to protected Windows controls; these are not simulated on/off toggles |
| Live captions | Native Windows 11 Win+Ctrl+L shortcut |
| Windows Settings | Official ms-settings URIs |
| Launcher | Merged Shell AppsFolder and Start Menu shortcuts, app/file search and inline pin/unpin; shell launches without opening native Start |
| Windows key | Replacement-only WH_KEYBOARD_LL with short-lived Windows-key tap/chord state, standalone tap consumption, dedicated message thread and best-effort SendInput chord replay |
| Appearance | Restrained light/dark palettes, Segoe UI where available, real app icons, fixed native canvas, stable flyout anchors, animated magnification, click-through regions and draggable clamped position; rendered opacity without full-canvas DWM blur |
| Taskbar state | ABM_GETSTATE/ABM_SETSTATE, per-window visibility recovery journal, verified Explorer primary and secondary taskbar cloak attempt / visibility fallback, WinEvent and periodic rechecks, watchdog and a separate AppBar work-area host |
| Preferences | Validated, atomic per-user TOML; backward-compatible migration from v1 and v2 |
| Startup | Per-user HKCU Run registration |
| Updates | Stable GitHub release checks, manual Updates tab, on-demand download progress and SHA-256 verification, setup-mediated installation and cooperative taskbar recovery |
| Installer | Branded per-user Inno Setup wizard, Start menu shortcuts and registered uninstaller with optional preference removal |

**Hardware and policy limitations:** Display brightness is available only when Windows exposes a compatible WMI provider, usually a built-in panel; external monitors may require their own controls. Newer Windows builds may restrict WLAN connection details based on location policy. Wi-Fi location consent may be required, and enterprise authentication and other unsupported security configurations must use Windows Settings. New Wi-Fi passwords are not stored in CleanDock settings; Windows manages the saved WLAN profile. Bluetooth access, discovery, pairing and radio controls may be denied by hardware/policy. Pairing can require a Windows confirmation, while reconnecting/disconnecting an already-paired device is managed by Windows or its device driver. CleanDock provides explicit Windows Settings fallbacks instead of pretending a change succeeded. Default sound output selection, protected native widgets, the real notification area and OS-owned toggles remain Windows surfaces. No undocumented tray injection or private taskbar pin formats are used.

## Permissions

CleanDock is not required to run elevated. The installer and startup registration are per-user. The app reads system state and uses documented user-mode APIs. Windows radio access is requested from a user action, not continuously. The mouse hook exists only while a control panel is open and is removed on dismissal; it is used only for click-away detection. The separate Windows-key hook is limited to Replacement mode with the remapping setting enabled. It tracks whether a Windows key is held and momentarily handles the chord key to replay it; it does not log, persist, or transmit typed text or passwords. If you choose **Run as administrator** from a specific app's menu, Windows UAC authorizes that app separately; CleanDock itself does not acquire administrator rights. No service, driver, persistent elevated task or security-setting bypass is installed.

Preferences and the taskbar recovery file live in `%APPDATA%\CleanDock`. The pinned-app settings from v0.1 are migrated in place.

## Validation and developer workflow

- Windows MSVC target type-check completed successfully in the build workspace, including test targets.
- Forty-three portable model, migration, geometry, visibility-journal identity and gating, Windows-key classifier, search ranking, release parsing/checksum and headless egui button/render tests were executed using the actual source modules on the build host.
- The Windows CI workflow runs format, check and test commands for future changes. A Windows runtime/hardware and signed installer were not available in the build workspace; use [WINDOWS-TEST-CHECKLIST.md](WINDOWS-TEST-CHECKLIST.md) before shipping.
- Local builds default to the verified original GitHub origin. Use `.\build.ps1 -Repo owner/repository` for a different repository; release CI embeds its actual repository.
- The original release helper remains available via `cargo run --bin release` in your Git project. Review and commit your changes before pushing a release tag.

### Key modules

- `src/app.rs`: dock model, responsive geometry, actions and app integration.
- `src/controls.rs`: Control center, custom launcher, in-app Wi-Fi/Bluetooth and other detail pages, preferences, real action dispatch and headless UI tests.
- `src/geometry.rs`: fixed viewport design and popup positioning regression tests.
- `src/platform/win_key.rs`, `src/win_key_state.rs`: scoped Windows-key hook, best-effort shortcut replay and portable tap classifier tests.
- `src/settings.rs`: preferences, defaults, migration and atomic persistence.
- `src/platform/taskbar.rs`, `appbar.rs`: reversible Windows replacement mode and work-area reservation.
- `src/platform/taskbar_visibility.rs`, `src/taskbar_visibility_state.rs`: optional edge-reveal suppression, verified Explorer window identity, atomic visibility journal and crash recovery.
- `src/file_search.rs`, `src/platform/file_search.rs`: bounded asynchronous local filename/path search and ranking.
- `src/updater.rs`, `src/update_state.rs`, `src/bin/downloader.rs`: release feed, verified setup download, update state and standalone online installer.
- `src/platform/maintenance.rs`, `installer/cleandock.iss`: cooperative shutdown, safe taskbar recovery, setup and uninstall.
- `src/platform/launcher.rs`, `wifi.rs`, `bluetooth.rs`, `power.rs`, `battery.rs`, `audio.rs`, `net.rs`, `radios.rs`, `brightness.rs`: system control backends.

### Windows-key compatibility

The remap uses documented [low-level keyboard hooks](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc) and [SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput). Windows input-integrity and foreground-focus policies, secure desktops, remote sessions, third-party remappers and OEM keyboard firmware may affect the result. Test the real key and launcher search focus on Windows; if automatic foreground focus is declined, click the launcher search field. There is no registry scancode remap or system-wide policy change.

### Edge-suppression compatibility

The guard attempts [DWM window cloaking](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) and uses [AppBar state](https://learn.microsoft.com/en-us/windows/win32/shell/abm-setstate), [ShowWindowAsync](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindowasync), and the existing [WinEvent monitor](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook). It recognizes Explorer taskbar window classes, which are implementation details rather than a guaranteed shell replacement contract. It does not intercept mouse movement, block clicks at the screen edge, modify private taskbar registry data, or terminate Explorer. Test on the target Windows build and all configured displays before shipping.