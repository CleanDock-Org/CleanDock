# CleanDock

A floating macOS-style dock for Windows 10/11 in Rust, built only on documented Win32 APIs.

## Build / run
    rustup target add x86_64-pc-windows-msvc   # on Windows just: cargo run --release
    cargo run --release

## How it works (the way RocketDock / Nexus-style docks do it)
| Feature | Mechanism |
|---|---|
| Always-on-top, no focus steal, no taskbar button | `WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE`, topmost, transparent eframe window |
| Blur | `DwmEnableBlurBehindWindow` limited to the rounded panel region |
| Click-through outside the dock | `SetWindowRgn` shrinks to the panel when idle |
| Running apps | `SetWinEventHook` (foreground/create/destroy/show/hide/cloak/name) -> debounce -> `EnumWindows` using Alt-Tab rules, DWM cloak check, UWP frame -> real process resolution |
| Icons | `IShellItemImageFactory` 128px with alpha |
| Pinned apps | CleanDock's own list in `%APPDATA%\CleanDock\settings.toml` (this is what real docks do). Drag exe/lnk onto the dock to pin; drag a pinned icon off the dock to unpin; drag within to reorder |
| Activate / minimize / close | `SetForegroundWindow`, `ShowWindow`, `WM_CLOSE` |
| Context menus | native `TrackPopupMenu`; Properties via `ShellExecuteEx("properties")`; Show in folder via Explorer `/select` |
| Battery | `GetSystemPowerStatus` + `RegisterPowerSettingNotification` |
| Volume | Core Audio `IAudioEndpointVolume` + change callback |
| Wi-Fi / internet | `WlanRegisterNotification` + Network List Manager |
| Bluetooth toggle | WinRT `Windows.Devices.Radios` |
| Light/dark theme | `RegNotifyChangeKeyValue` (read-only) |
| Replacement mode | `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)`; original state saved to disk, restored on exit, on panic and on next launch after a crash |
| Quick Settings dismissal | click outside the dock window is caught by a low-level mouse hook that is inert unless the flyout is open |
| Default audio device changes | `IMMNotificationClient` re-attaches the volume callback to the new endpoint |
| Battery health | battery class driver via SetupAPI + `IOCTL_BATTERY_QUERY_INFORMATION` (full vs design capacity) |
| Reserved screen space | AppBar API (`ABM_NEW/QUERYPOS/SETPOS`) in replacement mode; removed on exit/panic/mode switch |
| Start with Windows | `HKCU\...\Run`, toggled from the dock's right-click menu (or the installer task) |
| Updates | GitHub Releases, semver, SHA-256 verified, rename-swap of the running exe |

## Deliberately NOT done (not possible with supported APIs)
- Hosting the real notification-area/system-tray icons or re-rendering toasts.
- Writing Windows' own taskbar pins; adding a page to the Settings app.
- Output-device *switching* (needs undocumented IPolicyConfig) — button opens Sound settings.
- Jump lists (the data lives in undocumented AutomaticDestinations files).

## Known gaps / next steps
- Multi-battery machines: health reads the first battery only.
- Quick Settings uses Windows' own pages for output-device switching, airplane mode and hotspot.
- Code signing (unsigned installers/exes trigger SmartScreen warnings).
- The installer script and CI step are written for Inno Setup 6 but weren't run here (no Windows runner).

## Release
1. Bump `version` in Cargo.toml and set `REPO` in `src/updater.rs`.
2. `cargo run --bin release`
3. CI publishes `cleandock-vX.Y.Z-x86_64-pc-windows-msvc.zip` (for the updater), `CleanDock-Setup-X.Y.Z.exe` (per-user installer, optional autostart, restores the taskbar on uninstall) and `SHA256SUMS.txt`.

Local installer build (on Windows, Inno Setup 6): `cargo build --release` then `iscc /DAppVersion=0.1.0 installer\cleandock.iss`.
