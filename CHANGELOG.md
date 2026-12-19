## Update notifications and appearance
- Added theme-specific artwork support for Check for Updates and Desktop & Dock, with built-in fallbacks.
- Refined light and dark colors across the dock, settings and Control Center.
- Extended optional native acrylic to the CleanDock notification panel on supported systems.
- Added an available-update dock indicator and an Update now action in Notifications, with download progress and cancellation.
- Added a separate update notification preference; quiet mode suppresses the dock indicator.

## Improvements
- Added Original, Square, Rounded Square, and Circular application icon styles.
- Added Classic Shelf, Modern, Retro, and Glass dock styles.
- Added optional Liquid Glass highlights for the Modern dock style, classic reflections, adaptive glass tint, and custom colors.
- Added customizable running-app indicators, launch animations, animation speed, reduced motion, and battery-saver behavior.
- Integrated media playback into the dock with album artwork, song information, and playback controls.
- Improved the Wi-Fi signal icon, Start menu logo, date and time display, and 12-hour and 24-hour clock formats.
- Refined live window previews and added an optional window picker for applications with multiple windows.
- Added recent applications, separate minimized windows, folder stacks, spring-loaded folders, Recycle Bin, and configurable section separators.
- Added Windows Widgets and Task View shortcuts.
- Added a pinned-app launcher grid, calculator, unit conversions, quick system commands, and recent documents.

## Dock Positioning & Window Detection
- Added top, bottom, left, and right dock position presets with horizontal and vertical layouts.
- Improved Windows work-area integration so maximized applications can respect the reserved dock edge.
- Updated work-area handling when moving the dock between edges or monitors, releasing the previous reservation before applying the new one.
- Added multi-monitor selection and optional per-display position profiles.
- Added intelligent auto-hiding when applications overlap the dock, with improved detection of foreground and other visible application windows.
- Improved hover-to-reveal behavior so moving the cursor over the dock's original footprint or its screen edge reveals the dock again.
- Added prominent auto-hide controls in General and Desktop & Dock, allowing overlap detection to be disabled.
- Retained independent fullscreen hiding and configurable hide and reveal delays.
- Limited background window scans and preserved non-interactive hidden regions to reduce unnecessary work and avoid blocking desktop input.
- Kept full-edge space reservation and smart hiding as separate, mutually exclusive layout options.

## Control Center
- Redesigned the Control Center with a more compact, macOS-inspired layout, clearer icons, refined spacing, and improved light and dark themes.
- Retained Wi-Fi, Bluetooth, Airplane Mode, Night Light, Display, and Sound controls.
- Added one-click Airplane Mode and Night Light requests through Windows UI Automation, without opening the Windows Settings app automatically.
- Added switch-state verification, pending indicators, and success or failure feedback.
- Added optional native Windows acrylic blur for the Control Center on compatible Windows 11 systems, with a tinted fallback.
- Improved brightness and volume sliders and retained DDC/CI brightness support for compatible external monitors.
- Added integrated media controls to the Control Center when the dock media strip is disabled or unavailable.

## System Settings
- Refined the Settings interface with macOS-inspired navigation, searchable categories, and clearer controls.
- Reordered the Settings sidebar to General, Desktop & Dock, Software Updates, and About.
- Added bold section titles, short descriptions, searchable description text, improved sidebar spacing, and scrolling for smaller windows.
- Updated the Settings application icon and retained dedicated installer-provided icons for all four sections.
- Expanded the About page with PC hardware specifications and Windows system information.
- Added improved on/off switches, temporary status notifications, and style-specific appearance settings.
- Added configurable dock positioning, notification preferences, animation controls, and Control Center acrylic blur.
- Added settings profile import and export.
- Added independent reset options for General, Desktop & Dock, and Software Updates preferences instead of resetting the entire app.
- Preserved pinned applications, taskbar mode, and important startup preferences during scoped resets; dock position can be reset separately.
- Added manual settings backups and an option to restore the latest pre-update preferences backup.
- Improved light and dark mode compatibility.

## Diagnostics & Support
- Added a diagnostics section in About with hardware and Windows information, monitor count, safe-mode status, and feature compatibility indicators.
- Added runtime compatibility indicators for native acrylic, display brightness, Airplane Mode, Night Light, and notification access requirements.
- Added a bounded, session-only log of recent errors and a reviewable, copyable diagnostic report.
- Added a Report a Problem link to the project's GitHub Issues page.
- Diagnostics are kept local and are never uploaded automatically.

## Notifications
- Added red application notification badges and notification counts for supported Windows notifications.
- Added configurable red flashing and bouncing attention indicators with adjustable duration.
- Added a custom CleanDock notification center and optional session notification history.
- Added per-application muting and quiet notification mode.
- Added local badge acknowledgement when the corresponding application receives focus, without deleting its Windows notifications.
- Improved notification permission handling and retained attention indicators when notification counts are unavailable.

## Taskbar Replacement & Startup
- Strengthened out-of-process Explorer monitoring, native taskbar visibility checks, and Explorer restart recovery in replacement mode.
- Changed the custom Start menu shortcut to Ctrl + Windows.
- Improved automatic sign-in startup using a least-privilege Windows logon task that checks for Explorer readiness instead of relying on a fixed startup delay.
- Added a dedicated welcome screen for manual application launches, explaining Floating and Replacement modes and providing quick access to Settings.
- Added a preference to disable the welcome screen and an option to reopen it manually.
- Kept the welcome screen out of automatic sign-in startup, safe mode, and update handoff so the dock can appear without an extra startup dialog.
- Improved work-area cleanup and taskbar restoration when changing modes or exiting CleanDock.
- Added a configurable emergency restore shortcut and safe mode.
- Preserved reversible Windows integration without Explorer DLL injection or replacing the Windows shell.

## Software Updates
- Redesigned the Software Updates interface with a macOS-inspired appearance.
- Added clearer installed-version and available-update information.
- Improved update status messages and download progress presentation.
- Added Stable and opt-in Preview/Beta update channels, with Stable remaining the default.
- Added validated prerelease detection, installer asset matching, and version comparison for the preview channel.
- Added an explicit preview-package build and verification option without changing the stable release publishing workflow.
- Added automatic, atomic preferences backups before in-app update downloads begin. A failed backup prevents the update from proceeding.
- Added a reset option for update preferences and retained automatic GitHub release checks and SHA-256 installer verification.

## Changelog & Release History
- Rebuilt the in-app changelog as a modern release-notes browser with individual section cards and native category icons.
- Added separate Installed, Available Update, and History views.
- Added searchable release notes and filters for Features, Improvements, Fixes, Known Issues, and Other.
- Added collapsible sections, expand/collapse-all controls, matching-entry counts, and filter clearing.
- Added safe Markdown formatting for headings, lists, emphasis, inline code, fenced code blocks, and quotes.
- Added a Copy Markdown action with feedback.
- Added on-demand GitHub release history and publication dates, with bundled notes available offline and no extra automatic history requests.
- Improved typography, scrolling, spacing, and automatic light and dark mode styling.
- Restricted remotely supplied release notes to inert display text: no HTML execution, automatic external links, image loading, or installer actions.

## Fixes & Stability
- Improved dock positioning, work-area reservation, popup placement, and fullscreen behavior.
- Fixed a source compatibility issue that prevented builds when the updated Settings interface referenced missing welcome-screen and beta-update preferences.
- Restored the application command handlers for opening the welcome screen, creating settings backups, and restoring pre-update backups.
- Fixed a test helper visibility issue in the Control Center panel-boundary regression tests, preserving the existing test coverage.
- Synchronized the Settings, application, updater, startup, smart-hide, and packaging changes to prevent mismatches between the updated source files.
- Addressed 31 floating-point compiler warnings by explicitly typing drawing widths.
- Addressed unused-code and Windows toggle naming warnings from the latest compiler report.
- Removed obsolete private drawing helpers and consolidated notification animation timing without changing its configured duration.
- Kept native quick-control operations limited to verified Windows switches, with no blind coordinate clicking, private registry modifications, or additional administrator permissions.
- Added regression tests for smart-hide footprint reveals, settings resets, preview release validation, changelog search and category filters, version parsing, and safe Markdown rendering.
- Added optional Authenticode signing support using an existing code-signing certificate for the CleanDock executable, downloaders, and embedded installer engine, before release checksums are generated.

## Known Issues
- Airplane Mode and Night Light use Windows Quick Settings through accessibility APIs. The native flyout may briefly appear, and unavailable or unsupported switches may fail safely.
- Native Control Center acrylic requires a compatible Windows build and compositor configuration. The dock's Liquid Glass highlights remain simulated.
- Notification counts depend on Windows permissions and application compatibility. Attention-only signals cannot reliably provide exact counts, and CleanDock does not monitor application notification sounds.
- Windows work-area reservation applies to a full screen edge rather than only the dock's occupied width. Smart hiding is available as an alternative.
- Multi-monitor support allows selecting and remembering a dock location per display; it does not create simultaneous docks on every monitor.
- The welcome screen is shown on manual launches when enabled; it does not interrupt automatic Windows sign-in startup.
- Published release dates and remote history require corresponding public GitHub release metadata. Embedded changelogs remain available offline.
- The preview channel is opt-in and requires appropriately tagged public prereleases with matching Windows installer assets and SHA-256 checksums. Stable publishing remains unchanged.
- Code signing requires a valid developer-owned certificate. The outer graphical setup wrapper remains unsigned to preserve its embedded payload format.
- Windows compilation (cargo check) succeeded on CleanDock v0.5.17 after applying the coordinated source fixes. The full Windows test suite, installer verification, and live compatibility testing must still be completed before publishing.