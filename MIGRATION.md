# CleanDock source reorganization

This is a complete source snapshot based on the supplied version, not a prebuilt Windows executable. Your existing Git repository and settings are not included in this ZIP.

## Apply it to your existing repository

1. Close CleanDock, and make a backup or commit the current source. Ensure any other local changes are preserved.
2. Extract the ZIP to a temporary directory. Copy the contents of its CleanDock folder (including .github) into the root of your existing CleanDock repository and accept file replacement. **Keep your existing .git directory.**
3. In PowerShell in that repository, preview the old moved files:

   ```powershell
   .\scripts\Remove-LegacyPaths.ps1 -WhatIf
   ```

   If those are exactly the old copies you expect, run it again without -WhatIf. The script removes only explicitly listed obsolete paths after checking that every replacement exists; it does not touch .git, user settings, or custom assets outside that list.
4. Format and test before committing or publishing:

   ```powershell
   cargo fmt --all
   cargo check --locked --all-targets --target x86_64-pc-windows-msvc
   cargo test --locked --target x86_64-pc-windows-msvc
   cargo run
   .\build.ps1 -Package
   ```

5. Run the manual Windows checklist. Only after verifying the build and behavior, use the normal release workflow. The archive does not bump the Cargo version.

## New source layout

| Folder | Purpose |
|---|---|
| Icons/ | All original .ico files; Installer/ subfolder holds original installer bitmap artwork |
| Updates/ | Updater, state, release notes and update Settings UI, downloaders, PowerShell web bootstrap and package verification |
| src/ui/ | General, Desktop & Dock, shortcut preferences |
| src/platform/desktop/ | Taskbar, window tracking, launcher, previews, appearance and monitor integration |
| src/platform/devices/ | Audio, media, connectivity, power and quick settings |
| src/platform/input/ | Windows-key suppression and global hotkey registration |
| src/platform/system/ | Startup, maintenance, icons, file search, notifications |
| installer/ | Inno Setup installer script |
| scripts/ | Explicit source migration helper |

## Distinct module names

The platform-independent search ranking helper is now `src/search_ranking.rs`; the Windows indexer remains at `src/platform/system/file_search.rs`. The Windows global hotkey registration module is now `src/platform/input/global_hotkeys.rs`; shortcut preferences remain at `src/shortcuts.rs`. The migration helper removes both obsolete names after their replacements are present.

## Shortcut behavior

General → Keyboard Shortcuts supports global Ctrl + K (launcher), Ctrl + Space (play/pause), Ctrl + N (next), and Ctrl + S (previous). Each can be changed or disabled, or disable all global shortcuts. Windows reserves some hotkeys and common combinations can override app commands; choose different modifiers if needed. Emergency restore is unchanged. Safe mode disables global hotkeys.

## Startup and groups

The per-user task launches at interactive sign-in and can relaunch on session unlock if startup is enabled. It ignores duplicate tasks and CleanDock retains single-instance protection. Disable startup to prevent automatic relaunch after intentionally quitting. No process is installed on the protected Windows login desktop. Group counts apply to multiple visible or minimized windows tracked under the same executable. Native cross-app Snap Groups are not claimed.

## Validation

The source archive was checked for moved path consistency, asset preservation and package integrity. Rust/PowerShell and live Windows behavior were not executed in the editing environment; the checklist above is required before release. No dependencies or Cargo.lock changes were made.
