# CleanDock 0.4.0

A user-space Windows 11 dock in Rust, with a distinct, macOS-inspired floating application shelf and a custom control center. It can coexist with Explorer's taskbar or use a reversible replacement mode.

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

For a per-user installer, install Inno Setup 6 and run the following from the project root after building:

```powershell
iscc /DAppVersion=0.4.0 "/DSourceExe=..\target\x86_64-pc-windows-msvc\release\cleandock.exe" installer\cleandock.iss
```

## Controls

- Click the dock’s four-dot button to open CleanDock’s searchable app and file launcher. Choose All, Apps or Files, search by name or path and press Enter, or click a result. Apps are imported from the installed Windows AppsFolder and Start Menu shortcuts; Pin/Unpin adds or removes them directly from the dock. Use Location to reveal files in Explorer. This button no longer invokes the Windows Start menu. In Replacement mode, a solo left or right Windows-key press/release also opens or closes the launcher. In Floating mode the Windows key behaves normally. Windows-key combinations are replayed to Windows on a best-effort basis.
- Click a pinned/running application to launch, activate, minimize or cycle its windows. Middle-click launches another instance.
- Right-click an application for windows, pin/unpin, properties, show in folder, close window or **Run as administrator**.
- Hold the small grip at the top center or empty dock glass and drag to move the entire dock; the position is clamped to the selected monitor, remembered, and resettable in Appearance. Flyouts follow the dock and flip to fit the screen.
- Drag an executable or shortcut onto the shelf to pin. Reorder pinned apps by dragging; drag off the shelf to unpin. Scroll over the shelf when there are more icons than can fit.
- Click the system status cluster for CleanDock Control center. The gear opens **CleanDock settings**; the footer button opens the actual **Windows Settings** app.
- Right-click empty dock space for CleanDock settings, Windows taskbar settings, native Windows Search, Task View, Notifications and Quick Settings.
- The appearance tab controls theme, icon size, magnification, opacity, animations, running apps, tooltips, clock and display. Icon size and zoom update the rendered dock without resizing the native window. The settings panel stays anchored; work-area changes are applied once edits settle.
- In Control center, click the Wi-Fi or Bluetooth arrow for a built-in device/network panel; the main tile toggles the radio when its state is known. The back button returns to Control center. Wi-Fi supports nearby networks, saved profiles, connection/disconnection and forgetting. Bluetooth supports finding, pairing and removing devices. Sound and display arrows open in-app controls. Device lists and search results scroll inside fixed headers and footers, and long device names are fitted instead of overflowing.
- File search indexes the current user’s Desktop, Documents, Downloads, Pictures, Music and Videos on demand, matching names and paths rather than file contents. It skips hidden/system entries and nested reparse points, limits a scan to about six seconds and 60,000 entries, caches results in memory briefly, and supports exact absolute local paths. This is not a full-drive or Windows Search content index. The native Start menu’s private pin layout is not imported; CleanDock retains its own dock pins.

The following previews were rendered directly from the control center, launcher, connectivity panels and preferences UI source using **example data**, not readings from a connected Windows machine.

![Control center preview](docs/control-center-preview.png)
![App settings preview](docs/preferences-preview.png)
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
| Updates | Optional GitHub releases updater; release CI embeds its own repository; unconfigured local builds make no updater network request |

**Hardware and policy limitations:** Display brightness is available only when Windows exposes a compatible WMI provider, usually a built-in panel; external monitors may require their own controls. Newer Windows builds may restrict WLAN connection details based on location policy. Wi-Fi location consent may be required, and enterprise authentication and other unsupported security configurations must use Windows Settings. New Wi-Fi passwords are not stored in CleanDock settings; Windows manages the saved WLAN profile. Bluetooth access, discovery, pairing and radio controls may be denied by hardware/policy. Pairing can require a Windows confirmation, while reconnecting/disconnecting an already-paired device is managed by Windows or its device driver. CleanDock provides explicit Windows Settings fallbacks instead of pretending a change succeeded. Default sound output selection, protected native widgets, the real notification area and OS-owned toggles remain Windows surfaces. No undocumented tray injection or private taskbar pin formats are used.

## Permissions

CleanDock is not required to run elevated. The installer and startup registration are per-user. The app reads system state and uses documented user-mode APIs. Windows radio access is requested from a user action, not continuously. The mouse hook exists only while a control panel is open and is removed on dismissal; it is used only for click-away detection. The separate Windows-key hook is limited to Replacement mode with the remapping setting enabled. It tracks whether a Windows key is held and momentarily handles the chord key to replay it; it does not log, persist, or transmit typed text or passwords. If you choose **Run as administrator** from a specific app's menu, Windows UAC authorizes that app separately; CleanDock itself does not acquire administrator rights. No service, driver, persistent elevated task or security-setting bypass is installed.

Preferences and the taskbar recovery file live in `%APPDATA%\CleanDock`. The pinned-app settings from v0.1 are migrated in place.

## Validation and developer workflow

- Windows MSVC target type-check completed successfully in the build workspace, including test targets.
- Thirty-six portable model, migration, geometry, visibility-journal identity and gating, Windows-key classifier, search ranking, and headless egui button/render tests were executed using the actual source modules on the build host.
- The Windows CI workflow runs format, check and test commands for future changes. A Windows runtime/hardware and signed installer were not available in the build workspace; use [WINDOWS-TEST-CHECKLIST.md](WINDOWS-TEST-CHECKLIST.md) before shipping.
- Local release builds do not use a dummy updater repository. To configure your own updater, build with `$env:CLEANDOCK_UPDATE_REPO = "owner/repository"` or use the included GitHub release workflow.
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
- `src/platform/launcher.rs`, `wifi.rs`, `bluetooth.rs`, `power.rs`, `battery.rs`, `audio.rs`, `net.rs`, `radios.rs`, `brightness.rs`: system control backends.

### Windows-key compatibility

The remap uses documented [low-level keyboard hooks](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc) and [SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput). Windows input-integrity and foreground-focus policies, secure desktops, remote sessions, third-party remappers and OEM keyboard firmware may affect the result. Test the real key and launcher search focus on Windows; if automatic foreground focus is declined, click the launcher search field. There is no registry scancode remap or system-wide policy change.

### Edge-suppression compatibility

The guard attempts [DWM window cloaking](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) and uses [AppBar state](https://learn.microsoft.com/en-us/windows/win32/shell/abm-setstate), [ShowWindowAsync](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindowasync), and the existing [WinEvent monitor](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook). It recognizes Explorer taskbar window classes, which are implementation details rather than a guaranteed shell replacement contract. It does not intercept mouse movement, block clicks at the screen edge, modify private taskbar registry data, or terminate Explorer. Test on the target Windows build and all configured displays before shipping.