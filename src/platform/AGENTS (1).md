# AGENTS.md — `src/platform/` (Windows integration layer)

Scope: every file in this directory. The root `AGENTS.md` still applies; this adds rules for code that
talks to Windows directly. `mod.rs` describes the layer as "documented, supported Win32 functionality".

## Rules

- Windows-only (`#![cfg(target_os = "windows")]` in `mod.rs`). Do not add cross-platform fallbacks that
  pretend to work elsewhere.
- Prefer **documented** Win32/WinRT APIs. Look the function up on <https://learn.microsoft.com/windows/win32/>
  (or the WinRT docs) before using it, and confirm the matching feature flag is enabled in the `windows`
  dependency list in `Cargo.toml`. Do not guess function signatures, flag names or struct layouts.
  Do not use undocumented APIs or private window messages without the maintainer's explicit approval.
- A new `windows` crate API usually needs a new feature in `Cargo.toml`. Add only the feature you need.
- Every `unsafe` block: keep it minimal, explain the soundness reason in a comment, validate pointers
  and handles, and release/close what you acquire (handles, COM objects, hooks, DC/bitmaps).
- Never block the render thread. These modules run as workers (`spawn(tx)`) that publish
  `bus::Event`s; keep it that way. Bound loops, scans and timeouts.
- Everything that changes global desktop state must be **reversible and recorded before it is changed**:
  `taskbar.rs`, `appbar.rs`, `taskbar_visibility.rs`, `win_key.rs`, `autostart.rs`, `maintenance.rs`.
  Restore paths must run on normal exit, on panic, via the watchdog and via `--restore-taskbar`.
- Hooks (`win_key.rs`): only react to Windows-key events; never record or forward general keyboard
  input. Keep pure tap/chord logic in `src/win_key_state.rs` so it stays testable.
- No credentials in files or logs (Wi-Fi: pass the password to Windows, do not persist it).
- Window previews use DWM thumbnails (`preview.rs`). Do not switch to continuous screen capture.
- Search (`launcher.rs`, `file_search.rs`): names and paths only, bounded, skip hidden/system files and
  reparse points, never read file contents.
- Close requests to other apps must be normal window-close messages. Never force-terminate a user's
  process from a preview or dock action.
- Do not shell out to PowerShell/`cmd` for something a documented API provides. If you must run an
  external tool, avoid string-built command lines from untrusted input (window titles, file names,
  SSIDs, device names).
  Known exception: `devices/brightness.rs` (WMI brightness fallback) and the device summary in
  `src/controls.rs` run `powershell.exe` from the fixed System32 path with fixed scripts and a bounded
  timeout, and no untrusted input. They should move to in-process WMI (COM) when someone can test it on
  Windows; do not add new PowerShell calls.
- Errors: return `anyhow::Result` or publish an `Event::Notice` for user-relevant failures; log with
  `tracing`. Do not `unwrap()` on values that depend on the OS, hardware, drivers, permissions or
  localized Windows builds (brightness, radios, battery, media sessions and notification access are
  all optional on real machines).

## Testing

You cannot validate most of this on Linux/macOS. State that plainly. Pure logic gets unit tests; shell
integration gets the relevant items in `WINDOWS-TEST-CHECKLIST.md` (taskbar integration, startup,
Windows key, previews, power/audio/network). Never mark those items done unless you ran them on Windows 11.
