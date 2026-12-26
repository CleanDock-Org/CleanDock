# AGENTS.md — DesktopUI

Instructions for AI coding agents (OpenAI Codex, Claude Code and any other tool that reads `AGENTS.md`).
Humans: this file is also a fast technical orientation to the repository.

Everything below was written from the repository's own files (`Cargo.toml`, `src/`, `README.md`,
`CHANGELOG.md`, `WINDOWS-TEST-CHECKLIST.md`, scripts and workflows). Where a fact could not be
confirmed from those files, it is deliberately left out or marked as unverified.

---

## 0. Ground rules (read first)

1. **Do not invent.** Do not make up APIs, crate features, Windows behaviour, settings, file paths,
   version numbers, URLs, benchmark numbers, test results or project history. If you are not sure,
   open the source file and read it, search the official documentation, or say you are unsure.
2. **Verify before you claim.** Cite `path:line` for statements about the code. Never write
   "this works" or "tests pass" unless you actually ran the command and saw it succeed.
3. **No copyrighted or third-party material.** Do not add, generate, trace or copy:
   - Microsoft, Windows, Apple, macOS or any other company's logos, icons, wallpapers, fonts that are
     not freely licensed, screenshots or trademarks;
   - code copied from other projects without a compatible, stated license;
   - stock images or artwork of unknown origin.
   DesktopUI is *described* as macOS-inspired in the README. That means general layout ideas
   (a dock, magnification, a control center). It does **not** mean using Apple assets, names or
   proprietary designs. The only image assets that belong in the repo are the project's own files
   under `Icons/` and `docs/`. Do not replace or "improve" them with new generated art.
4. **Smallest correct change.** Do not refactor, rename, reformat or reorganise code that the task
   does not require. Do not add dependencies unless the task needs them and you can justify them.
5. **Stay honest about limits.** This is a Windows-only app. If you are not on Windows 11 you cannot
   run it, and you must say that instead of implying it was tested (see section 6).
6. **Ask when blocked.** If the request is ambiguous or touches something listed in section 8
   ("Do not do this"), stop and ask the maintainer rather than guessing.

---

## 1. What DesktopUI is

DesktopUI is a customizable dock for **Windows 11** (build 22000 or later, 64-bit), meant to replace
the plain native Windows taskbar experience. It is written in **Rust** with **egui/eframe** for the UI
and the `windows` crate for native Win32/WinRT access.

Features that exist in the code or README (verify in source before relying on any of them):

- Pinned apps, running-window indicators, drag to reorder/pin/unpin, hover magnification.
- Live window previews using native DWM thumbnails (not continuous screen capture), with a per-window
  close button that sends a normal close request (never a forced kill).
- Searchable launcher for apps, Windows system items and files (names and paths only, never contents).
- Control center: Wi-Fi, Bluetooth, volume, brightness, battery, media (now playing), quick toggles.
- Two taskbar modes: **Floating** (use alongside the Windows taskbar) and **Replacement** (hide the
  native taskbar, reversibly).
- Start at sign-in and recover on unlock through a per-user Task Scheduler task.
- In-app updates from public GitHub releases, with verified downloads.
- Custom installers (offline setup, downloader, web installer) built from this repo.

Official website: <https://desktopui.1chenyip.dev>. Repository: `DesktopUI-Team/DesktopUI`.
Current crate version: see `Cargo.toml` (do not hard-code a version in new text).

---

## 2. License (read `LICENSE` itself; do not paraphrase from memory)

`LICENSE` is the custom **"DesktopUI Open Source Code License"** (Copyright (c) 2026 Aiden Sawyer and
DesktopUI contributors). It is **not** an OSI-approved license such as MIT or Apache-2.0. As written
in the file at the time this was authored:

- **Source code:** anyone may use, copy, modify and incorporate the source code, in whole or in part,
  for personal or commercial purposes, subject to the restrictions in the file.
- **Excluded assets:** all UI elements, visual designs, images, graphics, branding, trademarks, logos
  and other assets are **excluded** from the code license. No rights to copy, reuse, modify or
  distribute them are granted. This covers the icons, bitmaps and screenshots in `Icons/` and `docs/`.
- **Redistribution:** only the Owner and the named person listed in `LICENSE` may fork, duplicate or
  redistribute the project or its complete distribution. Nobody else may publish, mirror, sublicense,
  sell or redistribute a distribution containing the UI or assets.
- Third-party code keeps its own license.

Rules for AI agents:

- **Never** add SPDX identifiers (`MIT`, `Apache-2.0`, `GPL`, …), a `license =` field in `Cargo.toml`,
  per-file license headers, or text calling DesktopUI "MIT", "public domain" or "free to fork". If a tool
  wants a license field, ask the maintainer.
- **Never** edit `LICENSE`, `Privacy-Policy.md` or `TermsofService.md` unless the maintainer explicitly
  asks. Re-read `LICENSE` before answering any licensing question; it may have changed.
- **Never** copy, trace, regenerate, restyle or redistribute the project's UI designs, icons, images or
  branding outside this repository, and never publish mirrors or forks on the maintainer's behalf.
  When you reuse code in another project, copy code only, not assets.
- **Never** bring in code from other projects unless its license is clearly compatible and the
  maintainer approves; name the source. Prefer original code.
- Do not invent contributor agreements, CLA text or contribution terms that do not exist in the repo.
- Do not describe the license as more or less permissive than the file says. If unsure, quote the file.

---

## 3. Repository map

| Path | Purpose |
| --- | --- |
| `src/main.rs` | Startup, CLI flags, worker thread spawning, panic hook, shutdown restore |
| `src/app.rs` | Dock rendering, layout, actions, update timer, settings window integration |
| `src/controls.rs`, `src/ui/` | Shared controls, launcher, control center, General and Desktop settings pages |
| `Icons/` | All supplied icons and installer graphics |
| `Updates/` | Update state, network verification, update UI and online installers |
| `src/shortcuts.rs`, `src/platform/input/global_hotkeys.rs` | Settings data and registered global hotkeys |
| `src/settings.rs` | Settings struct, defaults, validation, migration, atomic persistence |
| `src/bus.rs` | Central event bus (`Event`, cached latest state, filtered subscriptions) |
| `src/types.rs` | Shared state types used across the bus |
| `src/geometry.rs`, `src/dock_features.rs` | Pure layout geometry and dock behaviour helpers (no global window changes) |
| `src/win_key_state.rs`, `src/taskbar_visibility_state.rs`, `Updates/update_state.rs` | Pure state machines, easy to unit test |
| `Updates/updater.rs` | Stable release check, verified download |
| `src/search_ranking.rs`, `Updates/changelog_ui.rs` | Search ranking; changelog view (embeds `CHANGELOG.md`) |
| `src/platform/` | **All** Windows-specific code (desktop, devices, system, input) (Win32, WinRT, shell, DWM, registry, tasks). See `src/platform/AGENTS.md` |
| `src/bin/setup.rs`, `Updates/downloader.rs`, `Updates/web_installer.rs`, `src/bin/release.rs` | Installer and release helper executables |
| `installer/` | Inno Setup script (`DesktopUI.iss`); icons/bitmaps in `Icons/`, verification in `Updates/` |
| `build.rs` | Embeds installer icons into the build and the Windows exe icon |
| `build.ps1`, `release.ps1` | Local build/package and automated release scripts (PowerShell) |
| `.github/workflows/check.yml` | CI: fmt check, `cargo check`, `cargo test` on `windows-latest` |
| `.github/workflows/release.yml` | Builds installers and publishes GitHub releases on `v*` tags |
| `CHANGELOG.md` | Release notes. **Compiled into the app** and used as the GitHub release body |
| `WINDOWS-TEST-CHECKLIST.md` | Manual Windows 11 test plan |
| `docs/` | README preview screenshots (project's own) |
| `build-errors.txt` | Old captured compiler output (UTF-16). **Stale; not a current error list.** Do not trust or edit it |

### Architecture in one paragraph

`main.rs` builds a tokio runtime, a `Bus` and loads `Settings`, then spawns one background worker per
subsystem (`platform::power`, `net`, `audio`, `wifi`, `bluetooth`, `winwatch`, `win_key`, `launcher`,
`file_search`, `icons`, `theme`, `taskbar_visibility`, …). Workers publish `Event`s on the bus. The
egui app (`app::DockApp`) drains events each frame and renders. UI-to-worker requests go through
channels passed into `DockApp::new`. On exit (and in the panic hook) `shutdown()` stops the Windows-key
hook, unregisters the AppBar and restores the native taskbar.

### CLI flags handled in `main.rs`

`--watch-taskbar <pid>`, `--enable-startup`, `--disable-startup`, `--prepare-maintenance`,
`--restore-taskbar`, `--wait-for-instance`, `--startup`, `--safe-mode`. Read `main.rs` before
changing any of them: the installer, updater and Task Scheduler task depend on their behaviour.

---

## 4. Build, check and test

The crate is **Windows-only**: `main.rs` has `compile_error!` for non-Windows targets and
`src/platform/mod.rs` is `#![cfg(target_os = "windows")]`.

Commands (these are the same ones CI runs in `.github/workflows/check.yml`):

```powershell
cargo fmt --all
cargo fmt --all -- --check
cargo check --locked --all-targets --target x86_64-pc-windows-msvc
cargo test  --locked --target x86_64-pc-windows-msvc
cargo run                      # debug run (console visible); release builds hide the console
.\build.ps1 -Package           # installers + portable zip + SHA256SUMS into dist\ (needs Inno Setup 6)
```

Prerequisites (from README): stable Rust MSVC toolchain, Visual Studio Build Tools with
"Desktop development with C++" and the Windows SDK, Git, and Inno Setup 6 for packaging.

If you are in a Linux/macOS sandbox (for example a cloud agent), you generally **cannot** build or run
this project. Do not claim a successful build. You may still do careful static review and
run `cargo fmt` if a toolchain is present, and you must say clearly what you could not verify.

Before finishing any code change, run (or ask the maintainer to run) the three CI commands above.

---

## 5. Coding conventions (observed in the repo)

- Rust 2021 edition. Format with `rustfmt` defaults; CI fails on unformatted code.
- Use `anyhow::Result` for fallible application code and `tracing` (`tracing::warn!`, `error!`, `info!`)
  for logging. Do not use `println!` for diagnostics in the GUI app.
- **Never silently swallow failures that matter.** Existing code logs (`tracing::warn!`) or surfaces an
  `Event::Notice` to the user. Follow that pattern.
- Keep `unsafe` blocks small, commented with what invariant makes them sound, and confined to
  `src/platform/`. Pair every acquired Win32 handle/COM object with release/close.
- Do not block the UI/render thread. Anything slow (file system, WMI, Wi-Fi scan, Bluetooth, shell
  icon extraction, update checks) runs on a worker and reports through the bus or a channel.
- Keep pure logic (geometry, state machines, ranking, version/checksum logic) free of Win32 calls so it
  is unit-testable. Add a `#[cfg(test)]` test next to the code for every bug you fix when feasible.
- Adding a variant to `bus::Event` requires classifying it in `Event::kind()` (it is an exhaustive
  match on purpose, so new state events cannot skip the cache).
- Settings changes: see section 7.
- Comments explain *why*, not *what*. Match the surrounding style rather than imposing a new one.
- UI strings are plain English in the code. Keep wording consistent with existing labels
  (for example "Replacement mode", "Floating mode").

---

## 6. Testing and honesty about verification

- Automated tests cover settings migration, search ranking, geometry, Windows-key state, preview hit
  targets, update integrity and several UI/system-state regressions.
- Passing `cargo test` does **not** prove hardware or Windows-shell compatibility. Things like
  Explorer replacement, taskbar suppression, Windows-key hook, DPI, multi-monitor, Wi-Fi, Bluetooth,
  brightness, media sessions, startup and installers need a real Windows 11 machine.
- `WINDOWS-TEST-CHECKLIST.md` is the manual plan. **Do not tick a checklist item you did not
  personally perform on Windows.** Report untested items as untested.
- When you fix a bug, state: what you changed, which command you ran, and its real output summary.

---

## 7. Settings, persistence and the changelog

- Settings live in `%APPDATA%\DesktopUI\settings.toml`. The same folder holds taskbar recovery
  journals (`taskbar_original_state.txt`, `taskbar_hidden_windows.json`) and a startup-task marker.
- `src/settings.rs` is forward compatible (`#[serde(default)]`, unknown keys ignored), self-healing
  (bad values reset individually) and saves atomically. Keep it that way:
  - New field → give it a default, a validated range if numeric, and keep UI sliders using the shared
    range constants (`ICON_SIZE`, `OPACITY`, …) so UI and validation cannot disagree.
  - If a change needs migration, bump `SCHEMA_VERSION` and add a migration plus a test. Never reuse or
    reinterpret an existing key silently.
- `CHANGELOG.md` is embedded with `include_str!` (`Updates/changelog_ui.rs`) **and** used as the GitHub
  release description. For a release, README says to replace its contents with that version's
  notes. Write only changes that really exist in the code. Do not invent features.
- Do not hand-edit the version in `Cargo.toml` or `Cargo.lock` for a release; `release.ps1` does it.

---

## 8. Do not do this

- Do **not** run `release.ps1` or `cargo run --bin release` (it does `git add .`, commits, tags and pushes), create or push version tags, publish GitHub releases or trigger the
  release workflow. Releases are the maintainer's decision.
- Do **not** weaken the taskbar safety net. DesktopUI must never leave a user's Windows taskbar hidden:
  keep restore-on-quit, restore-on-panic, the watchdog (`--watch-taskbar`), the recovery journals and
  `--restore-taskbar` working. Do not delete recovery files before restoration succeeds.
- Do **not** replace the Windows shell, kill or restart `explorer.exe` as a feature, install drivers or
  services, require administrator rights, or use undocumented/permanent taskbar changes. The README
  states the app does none of these; keep that true.
- Do **not** log or record typed text. The Windows-key hook only handles Windows-key events; registered shortcuts use Windows hotkey messages. Never add
  a general keyboard logger.
- Do **not** store Wi-Fi passwords or other credentials. Passwords entered for Wi-Fi are passed to Windows
  and not saved by DesktopUI.
- Do **not** add telemetry, analytics, crash uploaders, ads or new network destinations. The only
  documented network use is the GitHub public release feed / downloads (and the installer
  downloading from GitHub), and `src/site_icons.rs` getting a supported streaming site's icon over
  HTTPS from the addresses and hosts listed there, only when that site is playing in a browser. Never use
  a third-party icon service, follow redirects or send what is playing. See `Privacy Policy.md`. If a
  change would alter data handling, flag it so the maintainer can update the privacy policy.
- Do **not** loosen update verification in `Updates/updater.rs` / `Updates/update_state.rs` (exact installer
  filename, declared size, SHA-256, GitHub asset digest, restricted GitHub HTTPS endpoints, stable
  non-draft non-prerelease releases only). Keep release asset names exactly as the scripts and updater
  expect them; the README documents the names.
- Do **not** commit secrets, `.env` files, certificates, signing keys, build outputs (`target/`,
  `dist/`) or machine-specific paths. `.gitignore` already excludes `/target/`, `/dist/`, `*.pdb`, `.env*`.
- Do **not** claim the installers are code-signed. The README states they are unsigned unless a
  separate signing workflow is configured.
- Do **not** edit `Cargo.lock` by hand. Let Cargo update it, and only when dependencies truly change.
- Do **not** rewrite git history, force-push, or push to `main` unless explicitly told to.

---

## 9. Safe areas vs. careful areas

**Usually low risk:** pure helpers (`geometry.rs`, `dock_features.rs`, `*_state.rs`, `search_ranking.rs`),
UI layout and wording in `controls.rs`, docs, tests.

**Careful, explain your reasoning and test on Windows:** anything in `src/platform/` (see its own
`AGENTS.md`), `main.rs` startup/shutdown order, `settings.rs` persistence, `updater.rs`,
`src/bin/*`, `installer/`, `build.ps1`, `release.ps1`, `.github/workflows/`.

Large files (`controls.rs` ≈ 6k lines, `app.rs` ≈ 4.8k lines): search first (`grep`/`rg`), read the
relevant region, and make focused edits. Do not paste or regenerate whole files.

---

## 10. Documentation sources to consult when unsure

When uncertain about a Windows or Rust API, check the official documentation instead of guessing:

- Windows API (Win32): <https://learn.microsoft.com/windows/win32/>
- `windows` crate (Rust for Windows): <https://github.com/microsoft/windows-rs> and <https://docs.rs/windows>
- egui / eframe: <https://docs.rs/egui>, <https://docs.rs/eframe> (the project pins `eframe = "0.29"`;
  check the 0.29 docs, not the latest, because APIs change between versions)
- Rust: <https://doc.rust-lang.org/> · Cargo: <https://doc.rust-lang.org/cargo/>
- Inno Setup: <https://jrsoftware.org/ishelp/>

Always check the version pinned in `Cargo.toml`/`Cargo.lock` before applying advice from the internet.

---

## 11. Known documentation drift

Docs can lag behind the code. When they disagree, **the source code wins**; then fix the doc if asked.
Example found while writing this file: the README describes Settings tabs as System / Appearance /
Updates, while `SettingsTab` in `src/controls.rs` currently lists System, Appearance, Updates and About,
and `CHANGELOG.md` uses other section names. Do not "correct" such things from memory; read the code.

---

## 12. When you finish a task

Report, in plain language:

1. What you changed and why (files and functions).
2. Exactly which verification commands you ran and their outcome. Say "not run" if not run.
3. Anything that needs manual Windows testing (point to the matching `WINDOWS-TEST-CHECKLIST.md` items).
4. Any assumption you had to make, and any doc/privacy/changelog update the maintainer should consider.
