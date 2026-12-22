# Performance, System Safety & Software Updates

## Performance and resource usage

### Icons and caching
- Added persistent local icon caching for supported executable and artwork files, with source metadata and integrity checks.
- Loaded dock icons are revalidated automatically, and unchanged textures are not uploaded again.
- Bounded queued icon requests and resized oversized Shell icons to reduce texture memory.
- Managed cache entries expire after seven days, with pruning at startup, during use and at idle maintenance.
- Added texture memory budgeting.

### Background work and responsiveness
- Power status refreshes through Windows notifications, with periodic fallback checks. Idle polling is reduced while Battery Saver is enabled.
- Remote sessions, memory pressure and Battery Saver influence rendering, background polling and cache budgets.
- Added five-minute inactivity sampling and secondary-display suspension. Pointer and foreground activity wake displays, and the main dock and desktop recovery remain available.
- The window-detection worker reuses its virtual-desktop interface, with periodic renewal.
- Isolated icon extraction and app catalogue enumeration in reusable read-only helper processes, with request deadlines, cooldowns and idle disposal.
- Added bounded device command queues and Core Audio change notifications with fallback polling.
- Queued volume adjustments are merged without reordering mute actions, and slider changes avoid repeated audio-device enumeration.
- Media session monitoring starts as needed, polls more slowly in low-resource mode and retries disconnected workers with backoff.
- Added short-lived native positioning caches, secondary layout reuse and deferred Bluetooth initialization.
- Duplicate app catalogue results and repeated diagnostic notices are suppressed.

### Rendering and UI
- Minimized Settings content is no longer rendered, and display metadata is reused until the monitor snapshot changes.
- OpenGL rendering stays hardware-preferred with compositor synchronization, without unnecessary multisample, depth or stencil buffers.
- Reuses successful native glass theme and region configuration.
- Avoids extra TopBar refresh scheduling when no TopBar displays are configured.
- Animation timing adapts to display refresh and power state.
- Cached launcher ranking and virtualized app, pinned and file result rows.
- Added a UI event processing time budget, and the bus wake tap coalesces repaint requests.

### Profiles and preference saving
- Added adaptive, balanced, high-quality, lightweight and battery-saver performance profiles, plus per-app options to reduce motion and disable window previews.
- Rapid pin, unpin and related preference changes are batched through the save debounce, avoiding duplicate writes.
- Ordinary debounced writes use a coalescing background writer. Safety-critical layout commits and normal shutdown use a bounded flush.

### Measurement
- A local, on-demand performance dashboard shows process CPU, resident memory, UI update rate, background bus event rate, bus-triggered repaint frequency, and Windows handle, GDI and USER object counts.
- The dashboard tracks observed peaks and trend warnings. Sustained memory growth is flagged as a profiling clue, not proof of a leak.
- Local startup tracing records desktop recovery, configuration loading, worker dispatch and dock model initialization.
- Added a local release benchmark script for CPU, private memory, working set, threads and handles, with optional baseline comparison.

## Launcher and search
- App searches no longer trigger personal-folder indexing. Select **Files** to run an explicit filename search (at least two characters).
- Launcher and file-search requests are bounded and coalesced, keeping the newest request when the queue is full.
- File search delivers incremental matches, cancels outdated or dismissed requests, and reuses partial results while refreshing.
- File search uses a smaller scan budget (smaller again for low-resource indexing) and avoids network and removable drives, reparse points, and offline or cloud placeholders.
- Revoking file search access clears the in-memory index.
- App catalogue enumeration has a cooperative deadline and entry cap. An overdue request stops the loading spinner instead of starting competing workers.
- Launcher search text has a length limit. Opening the launcher clears stale drag capture, and dismissing it releases focus and cancels search work.
- Native hit-region failures close the launcher instead of leaving an outdated interactive region.

## System safety, privacy and recovery

### Confirmations and permissions
- Confirmation is required before:
  - entering taskbar replacement mode, enabling additional desktop integration, registering global shortcuts or enabling automatic window placement
  - modifying CleanDock or application sign-in startup registration
  - changing Wi-Fi, Bluetooth, Airplane Mode or Night Light, including connecting, disconnecting, forgetting networks, and pairing or removing devices
  - requesting Windows notification access or launching a verified CleanDock update installation
- Audio and display brightness adjustments require session-only approval, with a brief retry delay after a declined prompt.
- Native Windows confirmation dialogs default to **No**, and declining prevents the change.
- Taskbar restoration, disabling protected integrations and existing recovery mechanisms need no new confirmation.
- Fresh profiles opt in to TopBar, global shortcuts, notification badges and window placement.
- Startup migration and upgrades do not re-enable externally disabled or removed startup tasks.

### Privacy & Safety settings
- New Privacy & Safety page with a shield icon, covering system integration controls, session permission reset, recovery tools, application exclusions, local diagnostics and configuration management.
- Includes controls for filename search, local activity cleanup, recent applications, notification history, compatibility status and known issues.
- Added integration pause and resume. Pausing revokes session consent, and resuming requires approval.
- Shows local storage and worker status and estimated icon texture usage.
- Offers disk icon cache cleanup and confirmation-based repair suggestions for missing pinned executables.

### Recovery
- Unclean shutdowns are recorded beyond the startup health window and trigger safe recovery on next launch. Existing taskbar restoration and watchdog mechanisms remain.
- Added an independent five-minute responsiveness monitor that recovers on a missed check, with an optional exit after repeated misses.
- Added a notification-area recovery menu to open Privacy & Safety, pause integrations, restore the Windows desktop or exit CleanDock.
- Emergency restoration disables TopBar, dock work-area reservation, taskbar suppression and Windows-key interception before restoring the native taskbar. Its registration status is visible, and the emergency shortcut is requested in Replacement mode.
- Session-only presentation mode hides TopBar, dock media and notification badges, suppresses previews and reduces motion while keeping navigation available.

## Settings, configuration and feedback
- Search results for individual settings open the right page and scroll to the control or section. The new controls are included in settings search and performance category resets.
- Reset dock visuals, accessibility and motion, or performance independently without removing pins.
- Review up to twelve recent preference edits from this session, undo the latest eligible one, or clear the history. Undo preserves unrelated settings and does not grant protected permissions.
- Selected desktop-layout changes have a 20-second keep/revert preview. The committed profile is saved before the trial, and closing Settings or letting the timer expire reverts it.
- Settings schema 7 adds Windows-aware animation preferences and a personal filename-search permission. Existing profiles use the backed-up migration path.
- Animation follows the Windows client-area preference by default, with an option to always reduce motion.
- Added a high-contrast Settings option.
- Keyboard shortcut settings show whether each shortcut registered with Windows. New and default bindings are opt-in and use Ctrl + Alt; existing explicit bindings are preserved.
- Manual backups no longer overwrite update snapshots. Recovery generations, profile transfers and sanitized diagnostics are available from Privacy & Safety.
- Added guided welcome setup and a support page with troubleshooting, documentation and feedback links.
- Added Bug Reports and Suggestions with required fields, preview, explicit consent and asynchronous submission. Webhook endpoints are placeholders, so submission stays disabled until configured.

## Windows integrations
- Explorer and resume events refresh display layout, controls and native widget state. Fullscreen gaming mode reduces periodic display rescans.
- Airplane Mode and Night Light retry initialization with the newer Windows UI Automation implementation. If the verified bridge is unavailable, the matching Windows Settings page can be opened instead.

## Software updates
- Redesigned Check for Updates with separate update-status, What's New and preference cards.
- Added a **What's New** button for the installed version's offline highlights.
- Removed the **Full release notes** button and the historical release browser from the shipping update UI.
- Improved theme-aware update actions, keeping version, channel, last-check information, progress, retry and cancellation.
- Preserved automatic checks, notifications, stable and preview channels, installer verification and preference backups.
- Earlier stable standalone releases can be looked up and installed through the verified installer pipeline, after confirmation. Packaged builds do not use the standalone updater.

---

No installer or updater distribution changes are included in this update. Native integration and performance changes require validation on Windows, and no benchmark results are claimed.

# DesktopUI rebrand, Issues & Control Center

## DesktopUI rebrand
- Renamed the app, Settings, dock, native integrations, installers, update assets, build and release tooling, documentation, and legal documents to DesktopUI.
- Renamed the primary artwork paths and updated the artwork manifest; existing artwork remains until replacement images are supplied.
- Preserved the application install identity and taskbar recovery compatibility, reused existing user profiles, and added migration for previously enabled startup tasks.
- Updated source migration instructions and added cleanup for replaced legacy filenames.

## Issues and privacy
- Replaced the Bug Reports and Suggestions tabs with one Issues page in both Settings layouts.
- Added the official DesktopUI GitHub issue tracker link, reporting guidance, and searchable issue reporting shortcuts.
- Removed Discord webhook submission, report forms, and the feedback networking module.

## GitHub migration
- Updated default update feeds, web installer, build scripts, release output, documentation and issue templates to DesktopUI-Team/DesktopUI.
- The release script validates both Git origin URLs before performing release operations, helping prevent accidental publication to the old repository.

## Control Center & artwork
- Airplane mode no longer opens Windows Quick Settings automatically; only a verified existing native switch can be toggled. A separate settings arrow provides manual access when direct control is unavailable.
- Fixed the missing About artwork mapping by reusing the supplied About icon in both themes until a dedicated dark-mode ICO is available.
- Replaced the old feedback artwork mappings with light/dark Issues icon placeholders and a built-in fallback.