## Dock experience and customization

- Refined cursor-based icon magnification with adjustable influence radius, smoother dock expansion and contraction, optional active-app motion, focus indicators, and sustained launch feedback. Horizontal icon reflections are now available across dock styles.
- Added adjustable dock shadows, optional native frosted-glass backing with transparency control and a translucent fallback, and improved separators between pinned and running apps.
- Drag the primary dock separator to resize it; drag a pinned app away from the dock to unpin it, with adjustable distance and visible feedback. Unpinning does not delete files or uninstall apps.
- Added animated grid, list and fan folder stacks, a configurable recent-app limit, and a Show desktop action in the dock menu.
- Added on-demand recent application documents through the public Windows Jump List interface. Only supported local document/media paths are shown; no arbitrary shell task/shortcut execution or private Jump List parsing. Windows may not expose an app identity or history; files open in their registered default application.
- Added configurable edge reveal sensitivity, foreground-only intelligent hiding on the primary dock, cursor-display-only visibility and optional quiet notifications during fullscreen. Cursor-display-only mode does not reserve work area on inactive displays.
- Added a lightweight, non-interactive minimize-to-icon silhouette animation for primary dock clicks. It does not capture window contents, move other windows, or change Windows system animations.
- Secondary docks share magnification, animated width, glass, indicators, separators, fullscreen quiet mode and display visibility preferences; recent-document and folder-stack actions use the shared primary panel. Drag resizing/unpinning, outer shadows and minimize motion are primary-dock interactions.
- Added regressions for geometry, document filtering and preference migration/normalization. Existing updater, installer and taskbar restoration paths are unchanged. Windows compilation, actual graphics/blur behavior, multi-display interaction, and release tests still require verification.

## Release polish and App Updates redesign

- Reworked Check for Updates into a single, compact theme-aware card: status values aligned on the right, full-width check action, green preference switches, and simple navigation to advanced preferences and release notes. Update progress, failures and retry controls appear only when needed.
- Retry failed checks or downloads through the existing release-selection, settings-backup and verified installer pipeline. Persist completed check times without showing a misleading Settings saved alert for background checks.
- Show connected display names, resolutions and scaling in Position & Display; add a manual refresh and temporary display-identification overlays. Remember additional dock placement using the Windows monitor interface identity when available, with a GDI display-name fallback.
- Detect display changes through a native notification and periodic fallback. Rebuild secondary dock state on topology/DPI changes, dismiss stale previews and reposition secondary panels. Keep the main dock as the only work-area and taskbar recovery owner.
- Revalidate the top-level HWND owner and title before activating, minimizing or closing a captured window. Refresh stale previews rather than knowingly acting on an outdated window. Handle reuse detection is best effort; a recycled handle with the same owner and title is not distinguishable by these checks.
- Throttle fullscreen-bound queries, share the foreground query between secondary docks, refresh controls and icons when leaving gaming optimization, and update native hit regions when dock roundness changes. Animate the launcher refresh icon only while loading and motion is enabled.
- Validate taskbar state before journaling, retry incomplete restoration on startup/exit/panic and report watchdog/rollback failures without discarding recovery journals. Existing installer preparation and rollback safeguards remain in place.
- Added monitor-placement persistence and window-identity regression cases and expanded the manual Windows checklist. No new dependencies, version changes or release publishing.
- Known limitations: monitor names and physical identities depend on Windows/driver information; additional docks remain overlays, and preview revalidation may require a second click if an application's title changes. Mixed-DPI, Explorer, sleep/wake, installer, and three-monitor resource usage need live Windows validation.

## Multi-monitor docks, window previews and customization

- Refined the launcher refresh button with a proper circular arrow, rounded hit target, and theme-aware hover feedback. Existing refresh behavior is unchanged.

- Added optional individual docks on up to three connected displays. Additional docks have independent edge, alignment, scroll position, visibility, grouped window previews, launcher and control panels; pinned applications and appearance are shared. Running window groups can follow their own display.
- Added a dedicated system tray flyout with battery, network, audio, Bluetooth, notification center, Windows Quick Settings and opt-in app shortcuts. It does not intercept or enumerate Explorer's private third-party notification icons.
- Added per-application visibility, separator, tray shortcut, file-drop and custom artwork rules. Custom ICO/PNG files are read by the existing icon worker with bounded decoding and original-icon fallback. File opening is opt-in for compatible local desktop executables without custom launch arguments.
- Added custom running indicator colors, current virtual desktop filtering, default launcher search filter, recent document limit, fullscreen performance optimization and window preview hover timing.
- Refined grouped native live window previews, with individually targeted activate, minimize and close controls, pagination and a native window chooser when previews are disabled. Shared the window model and icon cache across displays instead of starting duplicate background workers.
- The main dock alone owns Windows work-area reservation and taskbar recovery. Additional docks are overlay windows; native Snap Groups and third-party notification-area icon mirroring are not implemented. Display identity, mixed DPI, hot-plug, virtual desktop detection and Explorer/resume behavior require real Windows validation.
- Updated App Updates with the installed version, persisted last completed check (including failed checks), selected release channel, explicit Check for Updates button, automatic checking and notification preferences, and direct release-note links. Existing download verification and installer behavior are unchanged.
- Added preference normalization/round-trip, display-selection and preview hit-test regression cases. No new dependencies or version bump.

## Launcher redesign

- Redesigned the launcher with rounded search and filter controls, a shortcut hint that follows the current binding, a responsive pinned-app grid, and recent document rows with file/folder artwork.
- Moved pinned apps above recent documents without removing the installed-app list, search results, pin/unpin, calculator, quick commands, refresh, or Settings links.
- Added a matching in-panel power menu with keyboard navigation and click-away dismissal. Power operations still require explicit selection and use the existing graceful Windows action/error handling. The native menu remains available when there is too little room.
- Read only cached shortcut header attributes on the existing recent-item worker to identify recent folders; never resolve or open the shortcut target for its icon. Unknown item types stay generic.
- Added launcher menu and recent-item regression tests; Windows compilation and visual/runtime checks are still required.

## Settings polish and compatibility improvements

- Refined the existing Settings interface with neutral light/dark surfaces, more compact grouping, restrained accents, consistent action controls and simpler navigation rows. Preserved the current tab names, section ordering, all existing choices, live previews, artwork and classic layout.
- Expanded read-only taskbar customization detection to include recognizable installation path components and executable/DLL version-resource identities (original filename, product name and internal name), even when a file has been renamed.
- Inspect the taskbar host's executable path, distinguish incomplete scans from scans with no recognized conflicts, and report unidentified modules outside the Windows directory as a diagnostic clue only. These observations never change the selected taskbar mode or treat arbitrary modules as malicious.
- Moved compatibility inspection onto a separate, bounded, low-frequency worker with a local expiring identity cache. Only recognized product labels and aggregate coverage status are published; no paths or version metadata are exported or uploaded.
- Fixed the Windows window-event message loop treating a GetMessageW error as a valid message. Periodic polling remains available if the hook loop exits.
- Added identity-matching and partial-report regression tests; further Windows build and runtime validation is required.

## Settings design improvements

- Redesigned Taskbar Integration with selectable illustrated Floating and Replacement cards, a dedicated behavior group and a direct link to Display & Position.
- Redesigned Startup & Maintenance with icon-led toggle rows, visual emergency-restore keycaps, expandable diagnostics and distinct recovery and quit actions.
- Modernized all Settings sections with shared dark and light palettes, clearer page headings, consistent cards, controls, and individual resets. Added selectable theme/motion and display/update-channel controls, standalone live previews, and contextual shortcut navigation.
- Kept the existing classic layout option, beta label, preferences, automatic saving, release verification and taskbar safety behavior. No external artwork, dependencies, or version changes.
- Added regression coverage for subpage rendering and direct navigation. Windows build, UI and installer verification are still required.

## Configuration and maintainability

- Centralized Settings tab and subpage labels, ordering, search aliases and navigation identities in `src/ui/settings_catalog.rs`. Both Settings layouts derive section headings, menu rows and search destinations from the catalog; the update-check artwork no longer depends on the displayed label.
- Shared the subpage navigation and transitions across General, Desktop & Dock, Software Updates and About. Renamed labels are reflected in contextual navigation instructions, and longer sidebar labels are fitted within their available space.
- Added `config/artwork.ini` to map stable embedded icon names to source files for both Cargo and installer packaging, with rebuild tracking and strict release validation.
- Added `config/repository.txt` as the default for active Cargo-built update clients while preserving existing packaging and CI overrides. In-app source/release links follow the selected repository.
- Ordinary identical preference saves now skip a redundant atomic write; explicit backups, profile exports and taskbar recovery writes are unchanged. Added navigation identity, search and save regression tests.
- No settings schema changes or new dependencies. Existing release commands, update verification and taskbar recovery remain intact. Windows compilation, installer packaging and UI behavior require verification.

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

## Known issues and limitations
- Compatibility identification is advisory. Renamed tools with recognizable paths or embedded version resources can now be detected; tools with stripped or altered identities, inaccessible processes, or arbitrary shell modifications can still be missed. A limited or stale scan is shown explicitly rather than treated as proof of no conflicts. Ordinary third-party Explorer modules do not establish a conflict.
- Compatibility scans run periodically; results can take approximately 30 seconds or longer to refresh, and file identities can remain cached for up to three minutes. Remote, reparse-point and oversized or inaccessible version resources are not inspected.
- Configurable global shortcuts can overlap common application shortcuts. Windows may reject a shortcut already registered by another program; use General's shortcut settings to change or disable conflicting bindings.
- Grouped app icons group windows belonging to the same application/executable, not native Windows Snap Groups.
- Device information is a local snapshot collected on first access, so changing hardware or available disk space may not be reflected until CleanDock restarts.
- Hardware-specific controls, DPI layouts, sleep/wake, Explorer restarts, original taskbar restoration and installer upgrades need real Windows 11 verification. These are unverified scenarios, not confirmed regressions.