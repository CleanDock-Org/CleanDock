## Adaptive Dock Experience & Advanced Protection

This update combines smoother dock animations, display-aware performance, expanded customization, desktop productivity features, and stronger protection for Windows, personal files, settings and saved layouts.

## Performance and responsiveness

- Added adaptive animation scheduling based on the refresh rate reported by your monitor or laptop display.
- Choose automatic refresh-rate matching or a lower animation frame-rate limit. Scheduled animation rates are capped at the detected refresh rate; when multiple docks share the rendering loop, the slowest selected display sets the ceiling.
- Display detected refresh rates in Desktop & Dock → Position & Display. Unknown refresh rates use a conservative 30 FPS fallback.
- Enabled VSync and added adaptive idle rendering to reduce unnecessary rendering when the dock is inactive.
- Reduced redundant background wakeups, monitor geometry checks and notification indicator repaint requests.
- Bounded background event processing and retained existing performance optimizations for hidden docks, gaming, reduced motion and low-resource mode.

## Appearance and animations

- Added Natural, Soft and Focused magnification styles.
- Added configurable icon shadows and smoother running-app indicator transitions.
- Added pointer-responsive glass edge lighting and notification badge entrance effects.
- Added optional adaptive effects that reduce the animation budget when fewer resources are preferred.
- Improved customization of minimized-window tiles, including their count and appearance.
- Added smart separators and optional persistent ordering of running applications.

## Dock contents and folder stacks

- Added a dedicated, optional Downloads stack.
- Added folder sorting by name, modification date, creation date or file type.
- Added customizable folder grid columns and cached file icons.
- Added optional file drops into compatible folder stacks. Copies retain the original file, never replace an existing destination, and are limited to regular files up to 512 MB in permitted personal directories.
- Improved local file-path validation when opening dropped files with compatible applications.

## Window management and launcher

- Added grouped window restore and minimize actions.
- Added the ability to save and restore normal application window positions.
- Added optional per-app restoration of saved window positions for newly detected windows; existing windows are left alone on initial startup.
- Added actions to move a window to the next monitor or tile it to either half of its screen.
- Added native Windows virtual desktop navigation from the dock menu.
- Added optional per-app launch at sign-in using the current user's Startup folder, without replacing existing shortcuts.
- Added launcher grouping by application source and per-app exclusions from launcher search.
- Added customization, individual resets and searchable navigation for the new options within existing Settings sections.

## System and file protection

- Added an always-on protected storage layer for preferences, exports, startup definitions, recovery journals and installer staging.
- Added guarded file operations that reject unsafe paths, directory redirection, reparse points, alternate data streams, protected files with multiple hard links, reserved device names and non-local drives.
- Added bounded file reads, exclusive temporary file creation, flushed writes and guarded atomic replacement of validated CleanDock-owned files.
- Restricted folder-stack copying to permitted personal directories within the current Windows profile, outside AppData.
- Added local executable validation for elevated app launches.
- Removed direct Recycle Bin emptying from CleanDock. The Recycle Bin can still be opened in Explorer.
- Added confirmation before shutdown, restart and sign-out.

## Settings, layout security and recovery

- Added Protection & recovery in General → Startup & Maintenance.
- Added an optional dock arrangement lock to prevent accidental changes to pinned apps, dock positioning, resizing and ordering through dock interactions.
- Added two local recovery snapshots with SHA-256 integrity checks.
- Preserve previous healthy preferences before replacing saved settings; preserve corrupt settings separately before automatic recovery.
- Automatically restore a valid recovery snapshot when saved preferences are corrupt and start in Floating mode with sensitive actions disabled.
- Added a confirmed Restore last healthy layout action.
- Preserve previous exported profiles and block settings saves when external changes to the active profile are detected.
- Prevent profile imports and restores from silently enabling sensitive permissions. Preserve existing taskbar integration, update channel, emergency restore and global shortcut preferences.
- Surface unsuccessful preference saves and provide recovery guidance.

## Windows integration and startup reliability

- Require verification of the Explorer taskbar identity before changing its native AppBar state.
- Added guarded, size-limited taskbar recovery journals and retain recovery records when restoration is incomplete.
- Skip automatic startup migration in safe mode.
- Stage and validate per-app startup shortcuts before creating the final shortcut, without replacing existing files.
- Preserve existing cooperative shutdown, native taskbar restoration and watchdog safeguards.

## Software update and installer security

- Reverify downloaded installers against their expected SHA-256 hash and size immediately before launch.
- Verify the extracted setup engine against the embedded payload before execution.
- Added guarded installer staging and ownership-marker checks for Rust update cleanup.
- Remove only recognized staging files and retain unexpected or unmarked folders; PowerShell download cleanup no longer recursively removes directories.
- Validate dedicated per-user installation destinations and existing installer-owned files before replacement.
- Back up saved preferences after maintenance and before installation.
- Preserve settings, saved layouts, exported profiles and recovery history when uninstalling CleanDock.
- Retain the existing release-selection and checksum verification pipeline. No new dependencies were introduced.

## Known issues and limitations

- Animation scheduling is display-aware, but native input and panel events may trigger additional renders. Actual FPS, mixed-refresh-rate displays, VSync behavior and CPU/GPU improvements require Windows testing.
- Glass lighting uses CleanDock's original material, not live desktop pixel refraction.
- Window placement and virtual desktop navigation are best effort. Elevated or non-resizable windows may reject arrangement requests. Native Windows Snap Group integration and file-content thumbnails are not included.
- File protection is designed to reduce accidental damage and unsafe filesystem operations. It is not an antivirus, application sandbox or guarantee against same-account malware, administrators or concurrent malicious changes.
- Settings and recovery snapshots are local, readable files protected by ordinary Windows permissions. Checksums detect corruption but do not encrypt or authenticate user profiles. The update checksum chain is not an independently signed update chain.
- Network storage, redirected profiles, nonstandard installation directories and certain filesystem configurations may be refused for safety. Older unmarked installer downloads may require manual cleanup.
- Added regression tests for animation budgets, magnification, window placement validation, hard links, bounded reads, non-overwriting writes, external settings edits, recovery integrity and import permissions.
- Windows compilation, mixed-display behavior, resource usage, filesystem protection, Explorer restart/resume recovery, installation and update behavior remain to be verified on Windows 11. Complete the updated WINDOWS-TEST-CHECKLIST.md before publishing.

## Theme-specific General artwork and icon configuration

- Added separate light-mode and dark-mode General icons with independent texture caching in both Settings layouts, including the sidebar and General landing page.
- Centralized built-in ICO source paths in config/artwork.ini. Developers can rename artwork by changing its configured path without editing Rust rendering code, Cargo icon embedding or release packaging references.
- Added clear development build warnings for missing or invalid artwork, with existing drawn fallback icons and the default Windows executable icon when artwork is not yet configured.
- Both General variants and the other built-in ICO mappings are validated for release packaging; unresolved placeholders block packaging. The installed shortcut icon retains its stable internal filename.
- Added a VS Code artwork-check task with clickable diagnostics linked to the exact editable mapping lines.
- Added theme-selection regression coverage and updated the Windows artwork test checklist. Windows compilation, theme switching and installer packaging still need verification.

## TopBar, Control Center and appearance

- Added a default-enabled CleanDock TopBar that fits the exact physical upper edge of configured monitors, including mixed DPI and negative display coordinates. It provides File Explorer, media playback, Wi-Fi/internet, battery, launcher search, Control Center, date and time.
- Dock placement at the top is available again when TopBar is disabled in Desktop & Dock → Dock & Icons → TopBar. Existing top-mounted docks move to the bottom while TopBar is enabled.
- Added per-item TopBar visibility, battery percentage, selected-display coverage and fullscreen preferences. Devices reporting no battery display ARC inside the battery outline.
- Moved clock, date and quick system status to TopBar when enabled; dock notifications and the dedicated tray remain available. Media retains its dock placement preference and falls back to Control Center when not shown in the dock.
- Added a Control Center settings category with configurable airplane mode, night light, display, sound, media and frosted glass. Wi-Fi and Bluetooth remain available by default.
- Added transparent native-panel glass where supported, with a readable tinted fallback; the TopBar itself uses a restrained theme-aware surface.
- Added separator controls in Appearance: automatic groups, custom-only marks before pinned applications, and restoring the default separator layout.
- Completed the centralized artwork manifest with the renamed ICO files, including separate dark- and light-mode About and App Updates artwork.
- Simplified the release-notes reader and post-update highlights with larger text, more spacing, restrained colors, readable section headings and compact filters while retaining search, copying, version history and section expansion.

## TopBar compatibility notes

- TopBar is an overlay; it does not register a second system AppBar or alter the Windows taskbar recovery journals. Maximized windows may sit behind it. Fullscreen applications hide TopBar by default, and safe mode disables it.
- Live Windows testing is required for mixed-DPI positioning, taskbar replacement/recovery, fullscreen transitions, media sessions, battery detection, and frosted glass across displays before publishing.


## Desktop-only TopBar visibility

- TopBar now defaults to showing only when the Windows desktop is active. It hides whenever another application receives focus, including ordinary non-maximized windows, and returns when the desktop is active again.
- TopBar-owned panels remain usable while open. The setting can be disabled to restore the always-visible behavior and optional fullscreen visibility.
- All configured TopBars follow the active Windows foreground window; the lower dock keeps its existing independent visibility options.
- Desktop detection is read-only and requires live Windows testing on Explorer restart, sign-in, Show Desktop, and multiple monitors.


## Transparent TopBar and notification icon polish

- Removed the TopBar background and bottom border in both themes, leaving labels and status icons over the desktop wallpaper. Added subtle contrasting glyph shadows for readability.
- Restricted TopBar hit regions to the displayed items so the empty middle does not block desktop clicks.
- Replaced the lower dock notification symbol with the same outlined bell used by the notification center, retaining the update and unread notification badges.