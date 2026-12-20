## Project organization, shortcuts and performance

- Distinguished search ranking from Windows file indexing (`src/search_ranking.rs`) and global hotkey registration from shortcut preferences (`src/platform/input/global_hotkeys.rs`). Updated module references and the migration helper.

- Reorganized artwork under Icons/, update source and verification tools under Updates/, Windows modules into desktop/devices/input/system folders, and Settings pages into src/ui/. Existing release commands and package asset names are unchanged.
- Added General → Keyboard Shortcuts with configurable global launcher and media bindings, individual disable/reset options and duplicate checks. Defaults: Ctrl + K (launcher), Ctrl + Space (play/pause), Ctrl + N (next), Ctrl + S (previous). Removed the Ctrl + Windows launcher action.
- Added distinct multi-window count badges on grouped application icons, with existing preview selection preserved. Grouping is by executable, not native Windows Snap Groups.
- Reduced unnecessary work by deferring the launcher catalog scan until needed, reusing one notification badge map per frame, skipping identical window snapshots, using one-pass application grouping, and avoiding unnecessarily fast animation repaint requests.
- Launch at interactive sign-in without a fixed wait for Explorer. Added per-user session-unlock recovery, updated startup task migration, and moved startup registration off the render thread.
- Unified the online installer with the updater's verified GitHub download path, removed duplicate network/verification logic, reject ambiguous release assets, restrict startup task deletion to the current user, create startup task XML without overwriting existing files, and use a valid application-range ID for emergency taskbar restore.
- Preserved taskbar recovery, safe mode, preferences and existing artwork; no administrator service or secure-desktop modifications.

### Testing still required

- Windows builds, signing/packaging, actual media sessions, system-wide hotkey registration, Explorer recovery, sign-in/unlock and performance need verification on Windows 11. Global shortcuts may conflict with normal application shortcuts.

## Release readiness and recovery
- Added automatic safe mode after two consecutive incomplete startups for the same version. Safe mode disables replacement, motion and automatic updates and protects the original profile from changes. A successful exit or sustained UI session clears the startup failure counter.
- Added a theme-aware What's New window after an upgrade, sourced from bundled release notes. A new version is acknowledged only when dismissed; it can also be reopened from About → Application Information.
- Hardened update and setup recovery: back up exact saved preferences, verify the extracted maintenance binary and installed executable, propagate cancellation and failures, and retain a checked copy of the previous application for rollback when normal installer restoration is incomplete.
- Strengthened single-instance startup protection and added an installer mutex check. Rebuilds request cooperative shutdown instead of forcibly killing CleanDock.
- Preserve pre-migration preference snapshots and protect unreadable, newer-schema or unsuccessfully backed-up profiles from being rewritten, including on exit.
- Improve native taskbar recovery: retry restoration without discarding journals, keep the watchdog active while using native auto-hide even with edge suppression off, and do not intercept the Windows key while replacement is pending.
- Added a local, privacy-preserving diagnostics export and strengthened embedded icon structure and decode validation, with existing fallback artwork when assets are unavailable.
- Fixed the graphical setup previously reporting success even when installation was cancelled or failed.

## Additional polish
- Added live, local dock appearance previews for Personalization, Dock & Icons, and Display & Position, with theme, style, tint, opacity, rounding, icon shape, sizing, spacing, magnification and screen-edge feedback.
- Added individual preference reset controls using validated defaults. Related visibility and motion choices reset together; unrelated settings and pins are preserved.
- Adapted the Settings navigation for smaller logical window widths and high-DPI displays. Improved switch contrast, accessible reset labels, and keyboard activation of custom settings controls.
- Grouped session notification activity by application identity in expandable cards, without collecting notification message contents.
- Clean up abandoned update downloads on startup and before another installation, using exact file names, age checks, process ownership and installer markers. Uncertain, active, and legacy unmarked installer executables are retained.
- Added suggested troubleshooting steps to update failures and other Settings/Control Center errors.

## Design and usability
- Added a persistent, theme-aware BETA badge in the top-right corner of the Settings window.
- Redesigned the Notification Center with adaptive height, app artwork, update and compatibility cards, readable light and dark surfaces, a compact empty state and separate footer actions.
- Refined the integrated Settings window and embedded preferences with consistent navigation, rounded cards, responsive switch rows, and search shortcuts to relevant subpages.
- Consolidated competing dock visibility toggles and animation levels into single choices. Moved fine-tuning, diagnostics and backup options into expandable sections, and grouped update settings and About information.
- Preserved existing settings values, theme-specific artwork, the classic Settings layout option, update verification and the local notification controls.
- Refined dock edge lighting, status capsule, app indicators, Settings hover treatment and shared flyout surfaces without changing native hit geometry.

## Reliability improvements
- Detect known background taskbar customization processes in the current Windows session and recognizable modules loaded into the Explorer taskbar host. The scan runs on the existing background window worker and only publishes recognized product names.
- Handle native Windows sleep/resume broadcasts, wake the power worker and refresh monitor, work-area, window, icon and system state. Retain the long-frame-gap fallback for missed broadcasts.
- Latch Explorer restart broadcasts independently of the notification queue, preserving the existing recovery journal and reversible taskbar replacement safeguards.

## Known limitations
- Compatibility detection does not guarantee identification of unknown, renamed or inaccessible shell customizations.
- Windows hardware and shell recovery behavior must still be verified on Windows 11, including sleep/wake, Explorer restarts and original taskbar restoration.
