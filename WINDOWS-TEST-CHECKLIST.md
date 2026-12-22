## Adaptive rendering and dock workflows

- [ ] In Motion & Performance (Animations & Performance), test Match display refresh rate and the manual cap with 24/60/120/144/165/240 Hz modes. Compare actual frame times and the detected display mode; change the refresh rate while DesktopUI is running. Try 60 + 144 Hz monitors, disconnect one, and confirm the shared scheduled ceiling updates to the slowest active display, with a conservative 30 FPS fallback when unavailable. Test VSync with variable refresh rate.
- [ ] Compare idle and active CPU/GPU, memory, frame times and wakeups before/after with one, two and three docks. Test rapid app/notification updates, hidden docks, long idle, low-resource, battery saver, reduced motion and fullscreen gaming.
- [ ] Test all magnification curves, shadows, moving glass highlight, indicator fade, attention badges and smart separators in both themes and on all edges. Reset each preference and use Settings search.
- [ ] Verify pinned and running ordering, restart with remember-order on/off, and minimized-window limits. Use Downloads and nested stacks, sort modes, grid/list/fan at small screen sizes and missing files. Drop a regular file with copying enabled; confirm source remains, same-name files are not overwritten, directories/reparse points/oversize files are rejected, and failed copies report a clear error. Close or switch folder stacks while a request is in flight.
- [ ] Test restore/minimize grouped windows, save a normal window placement, choose restore manually and opt in to restoring newly detected windows. Verify initial startup never moves already-open windows, verify unavailable display fallback, move and tile on mixed-DPI monitors, and test closed, maximized, minimized, elevated and other-desktop windows.
- [ ] Test previous/next virtual desktop actions and launcher filters/grouping. With a disposable local executable, enable and disable per-app sign-in shortcuts; verify only the matching DesktopUI shortcut is managed, no arguments are used, and unrelated startup items remain untouched. Verify actual sign-in and removal behavior.
- [ ] Import older preferences; compare pins, custom shortcuts, taskbar mode and monitor profiles. Verify safe mode and rollback. Run cargo fmt --all, cargo check --locked --all-targets --target x86_64-pc-windows-msvc, cargo test --locked --target x86_64-pc-windows-msvc and test the installed build before publishing.

## Glass and desktop experience

- [ ] Compare Clear glass, Soft glass, Solid, classic and retro styles at 100–200% DPI; test edge strength, optical depth, accent tint, transparency, custom tint, native acrylic unavailable, overlaying windows, taskbar restore, and sleep/wake. Verify there are no persistent blank surfaces or blocked clicks; inspect fallback readability over contrasting wallpapers.
- [ ] Save a custom appearance, modify settings, restore the preset, restart and verify appearance persists without changing pinned apps or taskbar mode. Import an older settings profile, test reset controls and search for the new settings.
- [ ] Test gap 0, 6 and 36 points on each edge and multiple mixed-DPI displays. Change per-display icon size, opacity, glass and gaps; assign pins to each slot, disconnect/reconnect and verify the main dock fallback. Verify reserved work area after editing margins.
- [ ] Test click rules, scroll-to-cycle, middle and Shift click, grouped-window previews, minimizing app windows/other apps, temporary pins, permanent pins, undo, per-app separators and file-drag focus. Confirm ordinary clicks and overflow scrolling work when optional features are disabled.
- [ ] Check aliases, DesktopUI and Windows settings search results, recent and frequently used ordering, task view/Show desktop, focus profiles and all motion controls. Verify low-resource and reduced-motion settings take precedence over animation options.
- [ ] Measure idle and interaction CPU/GPU usage, frame times, and memory before/after with one, two and three docks. Test fullscreen, hidden dock, sustained window changes and notifications. Do not claim measured improvements without results.
- [ ] Run cargo fmt --all, cargo check --locked --all-targets --target x86_64-pc-windows-msvc, and cargo test --locked --target x86_64-pc-windows-msvc; package and test the installed version before releasing.

## Dock experience and customization

- [ ] On Windows 11, verify all new controls in both themes and Settings layouts, save/restart and individual resets. Load a pre-update profile and confirm existing pins, shortcuts, mode and display positions survive.
- [ ] Hover at different magnification strengths/radii; open and close apps rapidly; check expansion, icon movement, focus indicators, launch bounce and reflections on all four edges. Test reduced-motion, low-resource, battery saver and gaming settings.
- [ ] With work saved, minimize, restore, and switch windows; ensure the translucent animation never steals input or focus and disappears on hide, exit or sleep. Verify no external window or Windows animation preference is modified.
- [ ] Try glass, tint, transparency and shadow settings; verify fallback with native composition unavailable, DPI changes and multiple displays. Confirm no persistent blank windows, blocked input outside the dock, or taskbar changes.
- [ ] Drag the primary divider in and out; verify bounds, persistence and reserved space after release. Drag pinned items outward across the configured threshold and reorder them; confirm disabled removal preserves pins and no files are deleted.
- [ ] Test grid/list/fan stacks and the animation toggle, recent-app limit, right-click recent documents (including apps with no history), and Show desktop. Test multiple windows per app and stale window handles. Confirm no executable shortcuts appear in recent destinations.
- [ ] Test intelligent hiding with foreground and background overlap, reveal sensitivity, full-screen quiet mode, and cursor-only visibility across up to three mixed-DPI monitors. Open panels, drag, disconnect/reconnect monitors, resume sleep and restart Explorer. Verify the original taskbar restores normally.
- [ ] Run cargo fmt --all, cargo check --locked --all-targets, cargo test --locked --target x86_64-pc-windows-msvc, then build/package and test an installed copy. Do not publish until the Windows tests pass.

## Release polish and App Updates

- [ ] Open App Updates → Check for Updates in light/dark and classic/modern Settings at 100%, 150% and 200% DPI. Confirm status labels, values, the full-width check action, toggles, keyboard focus, retry, advanced preferences and release notes remain readable/clickable without clipping.
- [ ] On a clean profile verify Last Checked is initially empty; complete a background check (success/failure), restart and check persistence. No Settings saved notification should appear solely because a background check completed. Verify explicit settings changes still save, and channel changes clear stale status.
- [ ] On a test release, simulate a failed API request, then click Retry. Simulate a failed download, then Retry. Confirm cancellation, backup failure, bad checksum and wrong release channel never launch setup; retry uses the existing verified pipeline.
- [ ] Compare connected display labels, resolutions and DPI values with Windows display settings. Click Identify displays; check the numbers correspond to DesktopUI's display list, overlays dismiss automatically, and the Settings window retains focus. Reconnect a differently ordered display with remembered positions enabled, and verify the placement persists by identity where the driver supplies one.
- [ ] Swap, rearrange and disconnect displays without changing the monitor count where possible. Change mixed DPI and dock corner roundness while secondary docks and panels are open. Check geometry, hit regions, panel anchors, stale-preview dismissal and preferred-display reconnect. Repeat with remember positions disabled.
- [ ] With grouped windows open, close one externally between hover/press and release, then open another. Confirm stale activate/minimize/close requests refresh rather than acting on a different owner. A document-title change may require selecting again after refresh; ordinary close requests allow save prompts.
- [ ] Launch an app scan via the launcher refresh button: spinner only while loading, static glyph in reduced-motion/low-resource mode, no duplicate requests. Enter/exit fullscreen on each display; verify previews, icons and controls recover without sustained high CPU/GPU.
- [ ] On a disposable Windows test desktop with saved work, test normal quit, dock crash, watchdog exit, Explorer restart, sleep/resume, and update/rollback while using Replacement. Verify all original taskbar preferences and visible shell windows restore; incomplete recovery should retain journals, avoid unsafe takeover and report errors.
- [ ] Run cargo fmt --all, cargo check --locked --all-targets, cargo test --locked, and .\build.ps1 -Package before publishing. Test the installed build and verify the updater from the previous public release. Compare idle/active CPU, GPU and memory for 1/2/3 docks using Task Manager; record observations rather than assuming a performance gain.

# Windows runtime checklist

These checks require a genuine Windows 11 desktop and connected hardware. Run the build and test commands for the current source revision; do not mark them passed until tested.

## Settings redesign
- [ ] In both light and dark themes, open every Settings subpage at compact and full window widths; verify text wraps, focus is visible, scrollbars work and no controls overlap at 100–200% DPI.
- [ ] Select Floating and Replacement using the illustrated cards and keyboard. Verify the appropriate native taskbar behavior, per-setting reset, and edge-reveal toggle. Confirm the Restore taskbar action still restores Windows.
- [ ] Follow the Display & Position link and Launcher-to-Shortcuts link. Confirm that navigation, Back, search, and centralized page labels remain correct.
- [ ] Toggle launch at sign-in and welcome-screen preferences; open the welcome screen, expand diagnostics and backup actions, verify the Ctrl+Alt+Shift+D recovery shortcut and refresh/quit behavior.
- [ ] Test every selector, slider, toggle and reset, including Classic Settings layout, live previews, notification access, shortcuts and update channels; restart DesktopUI to confirm preference persistence.
- [ ] Check Software Updates and About in both themes, including update checks, release notes, legal links and the What's New window. Verify actual download/installer actions with a release test.

## Build and launch
- [ ] Run `cargo fmt --all -- --check`.
- [ ] Run `cargo check --locked --all-targets --target x86_64-pc-windows-msvc`.
- [ ] Run `cargo test --locked --target x86_64-pc-windows-msvc`.
- [ ] Build and start release DesktopUI as a normal user. Verify there is no console and no UAC prompt.
- [ ] Ensure pinned icons appear at first launch; start/close/minimize apps; test app cycling, pin/unpin, drag/drop and right-click.
- [ ] Check flyout click-away behavior, Escape in preferences, and no blocked desktop clicks outside the visible dock and flyouts.
- [ ] Check light and dark themes, all three preference tabs, persisted values, several DPI scales and monitor selection. Scroll through an overflow of app icons.
- [ ] Keep Appearance open and drag icon size, hover zoom, and opacity continuously in both directions; check the preferences panel and mouse target remain stationary, the shelf stays anchored at its saved position, and work-area reservation updates after the drag settles. Repeat at 100%, 125%, 150%, and 200% DPI.
- [ ] Click the four-dot dock button in Floating and Replacement modes; verify the custom launcher appears without revealing native Start/taskbar. Search for a Win32 app and a packaged app, launch each, and check pinned-app launches. Test keyboard entry, Enter, Escape, refresh and click-away.

- [ ] Check the redesigned launcher in both themes, at 100–200% DPI and on a smaller display: pinned icons appear before recents, long names truncate without overlap, filters and the scrollable app list still work, and the footer stays visible. Change/disable the launcher shortcut and confirm the hint follows the binding.
- [ ] Open the power menu and hover each row without activating it. Test arrow keys, Tab, Escape, clicking the power button again, clicking outside the menu and repeating the open/close cycle; covered launcher rows must not launch or pin anything. Test explicit Lock first and other power operations only on a test machine with saved work. Check the native fallback on a very short flyout.

- [ ] Search for files and folders in Desktop, Documents and Downloads; test an exact local path, multiword name, no results, rapid typing and switching tabs. Open a result and its Location. Verify the launcher is responsive during indexing.
- [ ] Pin/unpin an app directly from search; verify the icon updates immediately, launches correctly and survives restart. Try both Win32 and packaged apps.
- [ ] Drag the dock by its top grip or empty space to each corner and edge. Check it cannot leave the selected monitor, its flyouts flip/clamp, other windows are clickable, and position persists after restarting. Test Reset dock position.

## Power, audio, network
- [ ] Check a battery laptop while unplugged, charging, plugged but not charging, battery saver active and at full charge. Compare percentage with Windows.
- [ ] Test a desktop without a battery and unsupported battery-health hardware. Verify absence is distinguished from unknown data.
- [ ] Use Windows volume controls, DesktopUI sliders and mute, then connect/disconnect an audio output. Compare native output name/volume with DesktopUI.
- [ ] Open Wi-Fi details directly in DesktopUI. Compare scanned networks, signal and security against Windows, refresh, connect to a saved network, test open/WPA2/WPA3 personal networks and a wrong password, disconnect and explicitly forget a test network. Confirm Windows stores credentials, not DesktopUI; test denied location access and unsupported enterprise networks.
- [ ] Open Bluetooth details directly in DesktopUI. Check paired versus nearby devices, scan, pair a test device, accept or decline the OS confirmation, and remove a test pairing. Verify connection state and radio toggles; ordinary paired reconnection is handled by Windows.
- [ ] Try the brightness slider on a supported laptop display; test native brightness change and unsupported external monitor.
- [ ] Click gear (DesktopUI preferences), footer (Windows Settings), Wi-Fi/Bluetooth/sound/display arrows, airplane mode, accessibility, night light and live captions. Verify arrows open internal panels and explicit Windows Settings links still work.

- [ ] With many Wi-Fi networks/Bluetooth devices and long names, scroll and click each action. Confirm the list never draws over the header/footer, buttons cannot be clicked outside the scroll area, and password/remove confirmation and scan status stay within the panel. Repeat in both themes, varying DPI and screen space.

## Taskbar integration
Save your previous Windows taskbar auto-hide preference before testing.
- [ ] Start in Floating mode: Windows taskbar stays as configured.
- [ ] Enable Replacement in DesktopUI settings: native auto-hide is enabled and the default **Prevent native taskbar edge reveal** checkbox is selected.
- [ ] Move the mouse slowly and quickly to every part of the bottom edge, including corners and beyond the dock. Repeat on each enabled secondary display, with different DPI scales, maximized and fullscreen apps. Check native taskbar does not appear, and clicks at the edge outside the custom dock remain usable.
- [ ] Uncheck Prevent native taskbar edge reveal while staying in Replacement. Check normal native auto-hide returns. Re-enable and check both taskbar windows are suppressed again.
- [ ] Restart Explorer in Replacement while edge suppression is enabled. Check new primary/secondary taskbar windows are recognized if native auto-hide remains enabled; otherwise DesktopUI should safely return to Floating. Hotplug a monitor and verify its taskbar is handled.
- [ ] Check the default reservation is off and a maximized window extends to the bottom edge without a full-width wallpaper strip. Compare native work-area bounds with reserve space on and off. Opening a flyout or changing translucency must not affect the visibility guard.
- [ ] Enable edge suppression, quit normally, then repeat with forced termination of only the primary process. Check every taskbar reappears (or auto-hides if that was its original state). Verify the separate watchdog restarts if terminated while DesktopUI is alive. If both processes were terminated, run the recovery command after closing DesktopUI.
- [ ] Check both recovery files exist while actual changes are owned: taskbar_original_state.txt and taskbar_hidden_windows.json. Confirm they are removed after successful restoration, not before. Repeat with native auto-hide originally enabled.
- [ ] Press Ctrl + K in Floating and Replacement from the desktop and an ordinary app. Verify only DesktopUI launcher appears, and a second press closes it. Search/type immediately and press Enter. Check focus returns to the prior app on dismissal.
- [ ] While holding Win, use E, R, D, Tab, Shift+S and Ctrl+Left/Right; verify native shortcut behavior and no DesktopUI launcher; this is a new chord replay path, so record any failures. Check Win+L separately on a test session and test again after unlocking. Repeat with modifier-first chords and both Windows keys held.
- [ ] Hold Win to trigger auto-repeat and release; verify no launcher opens. Rapidly tap twice; verify no stuck Windows modifier. Test enabling/disabling while a key is held.
- [ ] Turn off Keyboard Shortcuts in General; all four hotkeys are released. Re-enable and change individual modifiers/keys; verify the old combinations no longer trigger. Test duplicate and externally registered hotkeys. Confirm emergency restore remains independent.
- [ ] Test an elevated app and Windows secure desktop: if remapping is blocked by Windows policy, verify native input is not trapped. Test with any other keyboard remapper stopped, then enabled if used.
- [ ] Return to Floating, use Restore taskbar, turn Windows auto-hide off, quit, and separately force-close DesktopUI. In each case verify native Windows-key behavior returns.
- [ ] Enable/disable reserved strip and maximize a normal window; flyout must not alter the maximized work area.
- [ ] Change display and restart Explorer; verify safe recovery or re-registration.
- [ ] Turn Windows auto-hide off through Windows taskbar settings. DesktopUI should revert to Floating, without fighting the choice.
- [ ] Re-enter Replacement, quit normally, and confirm the previous native auto-hide state returns.
- [ ] Re-enter Replacement, force-close only the main DesktopUI process, and verify the separate watchdog restores the taskbar. If the watchdog was terminated too, run `desktopui.exe --restore-taskbar`.
- [ ] Restart with an existing recovery journal. Ensure it restores before re-enabling Replacement.
- [ ] Uninstall while replacement mode is active. Check the native taskbar and startup registration.

## Permissions / release
- [ ] Enable/disable Start with Windows, then sign out and in.
- [ ] Explicitly Run as administrator for one pinned app; cancel UAC and verify DesktopUI remains non-elevated.
- [ ] Build the Inno installer and check install/uninstall as a normal user.
- [ ] If publishing, verify the GitHub release ZIP/SHA-256 pairing, update flow and signing/SmartScreen behavior.

## Installer, downloader and updates (0.5.0)
- [ ] Install Inno Setup 6 and run `.\build.ps1 -Package` on Windows. Verify all four assets and exact SHA256SUMS.txt entries.
- [ ] Install as a standard user; verify branding, default installation directory, task choices, shortcut icons, Installed apps listing and launch-on-finish.
- [ ] Upgrade a 0.4.x running dock: if it cannot respond to maintenance, quit it manually, then retry.
- [ ] Upgrade a 0.5.x running Replacement-mode dock; verify cooperative close, saved preferences, Windows taskbar restoration and successful setup/relaunch. Cancel setup before installation and confirm files are unchanged.
- [ ] Publish a stable release in a test public repository; build with `-Repo owner/repository` using that repo. Verify a newer version is offered, an equal/older version is not, prerelease is ignored, release asset names match and the manual button works. Disable automatic checks and verify the choice persists.
- [ ] Launch the standalone downloader from a fresh Windows account. Confirm version and download size, download progress, verification and setup launch. Test offline, rate-limited, missing checksum, truncated and corrupted downloads; no invalid installer should run.
- [ ] Check uninstall in Replacement mode: full taskbar recovery before removal, startup registration and shortcuts removed; default keeps preferences, explicit removal deletes settings only. If recovery cannot complete, uninstaller must abort.
- [ ] Verify no forced process termination or elevation; verify code signing / SmartScreen behavior before distribution. Test public release CI publishing and upgrade from one actual tagged release to the next.

## GitHub cloud build and publish
- [ ] Push the source including the workflow and verification scripts; run the workflow manually with Publish unchecked and download its artifact. Confirm no release or tag was created.
- [ ] Test manual Publish on the default branch and automatic tag publication using a new test version. Ensure published assets match the validated build and updater can see the release only after the installer and checksums are available.
- [ ] Try an existing tag with different commit, existing published release or draft, incorrect version tag, missing installer/checksum, and non-Windows executable. Confirm publishing refuses to overwrite or publish invalid packages.
- [ ] Run DesktopUI-WebInstaller.exe on Windows (PowerShell 5.1 available); check visible dialog, public stable release lookup, progress/cancellation, missing release or checksum failure, and verified setup launch. This lightweight installer is independent of the full graphical downloader.

## 0.5.1 compact rendering and built-in settings
- [ ] At rest with no popup, compare CPU and GPU in Task Manager to 0.5.0 on the same machine; test hover, launch bounce and opening the Settings panel. Record hardware, resolution and DPI (no performance improvement is assumed until measured).
- [ ] Test 100%, 125%, 150%, 200% display scaling, mixed-DPI monitors, both floating and replacement modes. Move the dock to all four corners and resize icons from minimum to maximum with Settings open. Check for clipping, flicker, input offsets and the panel jumping.
- [ ] Hold the grip and move the dock across the monitor; drag pinned apps to reorder and remove. Release near each monitor edge. Verify no transparent surface traps subsequent input.
- [ ] Compare Compact rendering enabled/disabled; verify the fallback stays functional and persists after restart.
- [ ] Open and close the pinned gear, find DesktopUI Settings in launcher search, and press Enter. Verify the tile remains pinned after resetting appearance, moving the dock and upgrading from earlier preferences.
- [ ] Verify the Windows logo opens the custom launcher and Ctrl + K works in both modes; native Windows-key suppression follows Replacement mode.
- [ ] Test missing stable public release and inaccessible repository; verify the update screen gives an actionable message and does not falsely claim the app is up to date.
## Smart dock & desktop features (schema 5)
- Start with existing schema-4 config (including old edge reservation). Verify smart hide is default and the maximized app reaches the screen edge without a DesktopUI-sized band.
- On all four dock edges and on displays with differing DPI, maximize an app, move the cursor to the dock footprint at the edge, wait for reveal, then leave. Confirm the empty dock region does not intercept clicks. A fullscreen app should hide the dock; opening the custom launcher explicitly should reveal it.
- Enable full-edge reservation separately, then move through the four edges and two monitors. Verify the previous edge is released. Disable reservation: all DesktopUI-reserved space must disappear immediately.
- Drag a folder onto the dock and open both stack layouts. Open a subfolder, then return to its parent. Test unavailable folders and an empty folder. File dragging must not silently move or delete files.
- Enable recent apps and minimized windows; verify unique entries, activation, and disabling the features removes the extra entries. Test multiple-window picker and double-click minimize.
- Open Recycle Bin. Cancel the Windows empty-bin confirmation; only confirm if using disposable test files.
- Type `2*(3+4)` and `1 in to cm` in launcher. Check copy, quick commands and recent shortcuts.
- Generate actual Windows notification toasts and app attention requests. Verify count vs ! indicators, red badge animation, click count, clear, per-app mute, quiet mode and in-session history.
- Toggle all appearance features, reduced motion and battery saver. Test dock on legacy and glass styles.
- Export and import settings; verify replacement mode is not enabled by the import. Switch monitors and verify remembered positions.
- Test Ctrl+Alt+Shift+D (if available) in replacement mode; native taskbar and work area should restore immediately. Exit and launch with `cargo run -- --safe-mode`; changes in that session should not persist.
- Exit and restart Explorer, then verify replacement mode recovery and startup. Recheck with default taskbar configured in auto-hide.

## Redesigned settings, notifications and recovery
- [ ] Open all Settings categories and subpages at minimum and normal window sizes in both themes; search for notification, auto-hide, low-resource and update channel; verify existing preferences do not change merely by opening pages.
- [ ] Verify notification cards, empty/quiet states, dismiss and Clear all, Update now and cancellation, scroll/footer access, and Windows notification center shortcut at different DPI scales.
- [ ] Verify low-resource/reduced motion and classic layout retain their saved values after changing theme and restarting.
- [ ] With user-approved taskbar customization software running in the background, check the compatibility warning after a worker scan; exit that program normally and check whether the warning clears.
- [ ] Only in a disposable Windows test environment, run a trusted copy of a known customizer under a renamed filename; verify a matching installation directory or version-resource identity produces an advisory warning. Use an unrelated renamed executable and an ordinary Explorer extension to verify they do not produce a known-product warning.
- [ ] When the shell is restarting or a process cannot be inspected, verify General's Taskbar Integration and the diagnostics report show limited coverage rather than a clean verdict. Verify no filenames, paths, user identifiers or metadata are printed in diagnostics. Confirm no forced shell actions or preference changes occur.
- [ ] Confirm that process/module version-resource inspection runs off the window watcher and that the dock still responds while a scan is active. Check normal warning refresh and dismissal, including after suspend/resume.
- [ ] Verify the polished grouped Settings pages, long renamed labels and all existing buttons in both appearance modes, at narrow widths and multiple DPI settings; confirm only explicit interactions save preferences.
- [ ] Sleep briefly and resume in Floating and Replacement mode; check monitor/work-area refresh, power state, dock visibility, and the diagnostic entry for Windows resume.
- [ ] With replacement enabled, verify recovery after Explorer recreates its taskbar, then quit normally and confirm original Windows taskbar preferences are restored.


## Additional polish
- [ ] Open Personalization, Dock & Icons and Display & Position. Change theme, tint, opacity, glass style, roundness, icon size, spacing, magnification and each screen edge. Check the illustrative preview and actual dock respond, including at minimum sizes.
- [ ] Change several independent settings, then reset only one switch or slider. Verify unrelated values remain unchanged after restart. Reset animation level and visibility and confirm both constituent flags match their defaults.
- [ ] Resize Settings between 480 and 920 logical pixels; test 100%, 125%, 150% and 200% DPI. Confirm navigation/search, subpage back buttons and focus remain usable in both modern and classic layouts.
- [ ] Use Tab and Shift+Tab to navigate Settings, Space/Enter to toggle or activate controls, and keyboard-only Reset. Verify focus indicators, screen reader announcements and legibility in dark and light themes.
- [ ] With session history enabled, generate multiple attention requests for one app and separate requests from another. Confirm each app gets one expandable activity group, including after clearing an active badge. Clear all should remove local history only.
- [ ] In a disposable test TEMP location, test the stale-download cleanup with an abandoned setup.part older than 24 hours, a recent download, a live owner PID, an active installer PID marker, a legacy unmarked executable, a directory junction and an unexpected file. Only confirmed obsolete recognized files should be removed.
- [ ] Simulate offline/update API failures and bad checksums; confirm specific recovery suggestions appear, and that no unverified installer launches.


## Final release readiness
- [ ] Fresh profile: install with the official setup and confirm Welcome appears, not What's New. Upgrade from the previous version with saved preferences: verify What's New appears once, uses bundled notes offline, respects both themes, and can be reopened from About. Close and reopen, then upgrade again; verify dismissal is version-specific.
- [ ] In a disposable Windows test account, simulate two incomplete startup attempts before the first completed dock frame, with native taskbar recovery armed. Confirm the third startup uses protected Floating mode, without overwriting the original profile. Quit normally and restart; confirm normal preferences are restored. Test a new app version, a corrupt runtime-health.toml (must not lock a healthy profile) and manual --safe-mode.
- [ ] Test a locked/unreadable settings file, unknown newer settings schema, invalid individual value and older schema. Verify original bytes or snapshots survive startup, adjustment attempts and normal exit. Test restoring update backup and version migration without changing pins.
- [ ] During Replacement with edge suppression disabled, terminate only the watchdog; check it is re-armed. Restore Floating during an Explorer restart and verify pending journals are retried without re-enabling replacement. Restart Explorer on a disposable test desktop while terminating only the dock, then verify recovery. Confirm Windows-key remapping is disabled while replacement recovery is pending.
- [ ] Start two copies (debug/release or installed/portable) in the same Windows session. Only one should manage the taskbar. While setup is installing, try opening the dock from Start; verify it waits/exits without racing setup. Test build.ps1 -Run with DesktopUI already running; it must shut down cooperatively or fail.
- [ ] Test valid upgrade, cancellation before installing, and a controlled installation failure after maintenance on a disposable test VM. Verify a failed setup returns nonzero, saved preferences remain intact, the prior executable is only relaunched after matching its saved SHA-256, and an unrecoverable mismatch never launches. Retry the installer and confirm successful install/relaunch.
- [ ] Corrupt or omit a required ICO in a disposable source copy; strict packaging must fail. Test a development build with missing optional artwork; check fallback icons and diagnostics status. Verify setup's installed and temporary maintenance hashes and release package SHA256SUMS.
- [ ] Export and copy diagnostics under About → Help & Support. Confirm no user paths, usernames, notification bodies, device names or raw errors are shared; verify no automatic upload and test disabled logging.
## Organized build and shortcut regression checklist
- [ ] Run cargo fmt --all, cargo check --locked --all-targets --target x86_64-pc-windows-msvc, cargo test --locked --target x86_64-pc-windows-msvc, then build.ps1 -Package. Verify both online installers and all themed icons from Icons/.
- [ ] Open two instances of the same desktop app. Verify a blue count of 2 and selection of either window; close one and check the count disappears. Check notification badges do not overlap the group count, including small icons and vertical docks.
- [ ] Play music, press Ctrl + Space twice, then Ctrl + N and Ctrl + S. Check playback, next and previous on the current media session. Hold each key to verify no auto-repeat action. Close the player and check that a shortcut does not target another app unexpectedly.
- [ ] Change each shortcut, disable one, and restart DesktopUI. Confirm exact persistence. Test duplicates, registration conflicts, safe mode, and native Windows key chords.
- [ ] Enable Launch when I sign in. Confirm the task has LogonTrigger and SessionUnlock, interactive token, least privilege, no delay, and IgnoreNew. Sign out/in; lock/unlock while running; quit then lock/unlock to exercise recovery; disable startup and verify it no longer relaunches. Test on battery and after installing an update.
- [ ] Verify both installation frontends reject bad SHA-256, wrong size, duplicate/missing assets, untrusted redirects and drafts. Cancel a download; ensure setup never opens.


## Centralized Settings metadata and artwork

- [ ] In a test branch, rename the label in one `GENERAL` catalog row and reorder it. Rebuild; verify the menu label, opened page heading, search result and contextual link reflect the new name.
- [ ] Search for existing aliases (keyboard shortcuts, auto-hide, update channel) and newly renamed labels. Verify the intended subpage opens in both Settings layouts and at narrow width.
- [ ] Rename the Update-check section; verify its themed icon is still present in light and dark mode.
- [ ] Rename one optional source artwork file, update only its mapping in `config/artwork.ini`, and verify `cargo run` and `.\build.ps1 -Package` use it. Missing optional artwork should fall back in development and fail packaging.
- [ ] In a test branch, map the application icon to a differently named file and verify packaged setup, installed shortcut and application artwork. Keep the installed filename stable.
- [ ] Change a preference, wait for auto-save, quit and reopen. Verify it persists; repeated unchanged saves must not affect preferences or recovery.
- [ ] Run CI formatting, checks and tests. Verify the normal release commands still work on a real Windows installation before publishing.
## Multi-display, tray and application-rule regression checklist

- [ ] Under Desktop & Dock → Position & Display, choose One, Two, Three with one, two and three connected monitors. Verify one dock per available selected display, no duplicate native windows, shared pins, and monitor-specific running groups.
- [ ] Test different edges, alignments and scales, negative monitor origins, primary-display change, display order change, unplug/replug, sleep/resume and Explorer restart. Extra docks must close on disconnect and safe mode; verify no extra work-area reservation or taskbar preference changes.
- [ ] Toggle per-display window groups; drag a normal app window between displays, then minimize/restore it. Verify apps on displays without a configured dock remain reachable from the main dock.
- [ ] Test the current-virtual-desktop preference and switching desktops with ordinary desktop and packaged apps. Verify unavailable desktop status is handled conservatively.
- [ ] Open the launcher, file search, Control Center and system tray on each display; verify local clicks and Escape/dismissal, recent limits, default search filters, audio/media controls, single shared settings window and notification grouping.
- [ ] Set a local custom ICO and PNG for an app. Check both themes, missing/corrupt/oversized images, original icon reset, shared app rule changes and indicator colors. Verify no unexpected Shell launch or remote icon request.
- [ ] Add/remove an app rule, hide/unhide an app, toggle its tray shortcut and separator, and ensure pins survive restart.
- [ ] Enable file drops for a compatible local desktop executable with no launch arguments. Drop a disposable file whose path has spaces and Unicode on each dock; ensure it opens only in the target app. Confirm disabled/incompatible drops do not execute anything, and a drop on empty dock space still pins normally.
- [ ] Open 2, 3, and 12 windows of an app. On each display and DPI, verify grouped previews, separate thumbnail/title clicks, minimize and close buttons, pagination, minimized/off-desktop fallback and the native picker with live previews disabled. Save work before closing test windows.
- [ ] Test configurable preview hover delay, the auto-hide policy, fullscreen gaming optimization and recovery after leaving fullscreen. Compare Task Manager CPU/GPU and memory with one, two and three docks; verify no duplicate service workers, no constant window movement, and no persistent preview windows.
- [ ] Run the existing taskbar integration and update/installer checklists before releasing. Confirm all Rust checks and tests pass on Windows.
- [ ] App Updates: verify Last checked starts empty on a clean profile, records completed successful and failed checks, persists across restart, resets on channel change, and is not overwritten by download progress. Check the version, manual button, notification and automatic check switches, available-release install and changelog navigation.

## Theme-specific General and configurable artwork

- [ ] Supply deliberately different General light/dark ICOs in config/artwork.ini. Switch light/dark/system themes in both Settings layouts while the app runs; check the sidebar and General landing page show the correct artwork without stale cached textures.
- [ ] Leave multiple source paths unconfigured in a disposable checkout. Run cargo check --locked --all-targets and cargo run; check warnings identify every missing mapping, UI fallbacks work and a missing application icon uses the default Windows icon.
- [ ] In VS Code, run the DesktopUI: Check artwork task. Verify Problems entries point to the exact config/artwork.ini lines; fix the mappings and rerun to check warnings clear.
- [ ] Rename each source ICO in a disposable checkout and update only its right-hand path in config/artwork.ini. Rebuild without changing stable identifiers. Confirm the new ICOs load.
- [ ] With any placeholder remaining, packaging must fail. Fill every mapping with valid ICOs and run the Windows build/tests and .\build.ps1 -Package. Verify the resulting executable, setup engine and installed shortcuts have the chosen application icon and the installed icon stays named desktopui.ico.
## TopBar and Control Center (unverified)

- [ ] Upgrade from a saved top-mounted dock: TopBar is enabled, dock moves to bottom; disable TopBar and select Top again.
- [ ] Enable two/three monitors, including a display left of or above the primary with mixed DPI. Verify every enabled TopBar aligns with the actual physical monitor bounds after hot-plug, sleep/wake, and resolution/scale changes.
- [ ] Test every TopBar item in both themes: File opens File Explorer; media targets the displayed session; Wi-Fi opens network controls; battery percent toggle, ARC on battery-free hardware, search, Control Center, date and time.
- [ ] Verify lower dock no longer shows duplicate clock/system controls, notification and system tray still function, media fallback works, and no empty Control Center modules remain when optional controls are disabled.
- [ ] Verify TopBar hides in exclusive/borderless full-screen apps by default, returns on exit, closes in safe mode and does not prevent native taskbar restoration.
- [ ] Verify saved separator marks, automatic layout, custom-only layout, first-app separator, default reset, and layout lock on all configured docks.
- [ ] Read release notes at 100%, 150%, and 200% scaling in both themes; check wrap, keyboard focus, filters, installed/available/history views and copy Markdown.
- [ ] Package the installer with strict artwork validation; test light/dark About and App Updates icons after installation as well as cargo run.

- [ ] Desktop-only TopBar: verify desktop at sign-in, File Explorer, maximized and small apps, Alt+Tab, Win+D, native Start, Settings, launcher and Control Center focus, secondary displays, low resource mode, and disabling the new preference. Verify bars disappear on app focus and return on actual desktop focus.

- [ ] Verify TopBar is transparent in both themes on light and dark wallpapers, with no full-width strip or bottom line. Click/drag desktop items in the empty middle; verify all visible buttons still respond at mixed DPI. Verify the bottom notification bell and badges open the notification center.
## Performance update — manual validation

- [ ] Start twice with a typical pinned-app layout; record cold/warm startup time and idle process CPU, RAM and GPU usage.
- [ ] Verify icons appear asynchronously; replace a custom artwork file, wait five minutes or restart, and verify the new artwork appears. Delete/corrupt an icon-cache file and verify fallback extraction. Confirm packaged app icons still appear.
- [ ] Verify only the dedicated local DesktopUI icon cache is cleaned; protected preferences and taskbar recovery files remain untouched. With a populated cache, confirm expired and excess owned entries are pruned.
- [ ] Type rapidly in the main and secondary launchers while a file scan is busy. Verify the newest query is displayed and explicit refresh works.
- [ ] Minimize and restore Settings; switch every Settings page, change display DPI, and confirm display metadata remains accurate.
- [ ] Rapidly move the volume slider and toggle mute; verify the final volume and mute state match Windows.
- [ ] Switch Battery Saver and AC power; confirm battery status and animation speed update. Check controls remain responsive.
- [ ] Disable and re-enable the TopBar, move the dock, toggle glass, switch themes and attach/detach a monitor. Check acrylic clipping, z-order and fullscreen behavior.
- [ ] Rapidly pin/unpin apps, exit normally before the save debounce elapses, and then reopen. Verify the final layout persisted. Repeat taskbar restoration and Explorer restart tests above.
- [ ] Check GPU driver compatibility, software/fallback behavior, and high-DPI icon quality.

## Combined update — confirmation and update interface

- [ ] Decline each new desktop-integration prompt; verify the associated preference and Windows state remain unchanged. Approve and test separately; verify Floating mode/emergency restoration still works without another warning.
- [ ] Decline and approve audio/brightness actions; verify an approval lasts only until DesktopUI restarts and a declined slider action does not keep opening dialogs.
- [ ] Test the main dock and secondary/TopBar connectivity controls. Decline Wi-Fi/Bluetooth state changes, network connection/forget/disconnect and device pairing/unpairing before verifying approved actions.
- [ ] Decline and approve both DesktopUI and individual app startup registration, notification permission requests and update installation; verify declined actions are not dispatched.
- [ ] Open Software Updates in light and dark themes and at the minimum window size. Verify status cards, check, update, retry and cancel actions, and stable/preview preferences.
- [ ] Open What's New from Check for Updates and About. Verify only the installed version's bundled highlights appear, with no full release notes/history button or automatic history request.
- [ ] Check the automatic post-update What's New screen and the embedded fallback. Confirm the current release notes and acknowledgement appear correctly.

## Public-readiness update: additional Windows verification (not yet executed)

- [ ] Run `cargo fmt --all`, `cargo check --locked --all-targets --target x86_64-pc-windows-msvc`, and `cargo test --locked --target x86_64-pc-windows-msvc`.
- [ ] With Floating and Replacement modes, open the launcher, type quickly, paste a long query, alternate All/Apps/Files, switch to another window, press Escape, and reopen. Verify Windows keyboard, pointer, taskbar and other apps remain responsive.
- [ ] Search files while a personal folder is redirected, offline, or contains a junction. Verify nonlocal/reparse paths are skipped; close the launcher during a scan and verify it promptly stops between filesystem calls.
- [ ] Force-stop DesktopUI in Task Manager while replacement is active; verify the watchdog restores the native taskbar and next launch enters safe recovery. Quit normally, then restart and confirm recovery clears. Test Explorer restart and sleep/wake with a second display connected.
- [ ] Verify opt-in permissions, removal of startup registration, task disabled in Task Scheduler, and silent/interactive upgrade with startup disabled.
- [ ] Verify configuration backups, import/export, manual recovery, previous release lookup and explicit downgrade approval in a disposable VM. Check old-version settings compatibility; do not run downgrade against production preferences first.
- [ ] Click Airplane mode and Night light on multiple supported Windows builds. Airplane mode must never synthesize Win+A or open Windows UI automatically; only a verified existing native switch may be toggled. If unavailable, confirm status stays unknown and the separate settings arrow opens the Airplane mode page only when clicked. Verify Night light retains its existing guarded behavior.
- [ ] Navigate every settings tab with keyboard and Narrator, at 100%, 150% and 200% display scaling. Search specific switches and verify navigation and scroll position; test light, dark and high contrast.
- [ ] In both Settings layouts, verify the Issues tab replaces Bug Reports and Suggestions. Open the GitHub issues link and confirm it points to DesktopUI-Team/DesktopUI/issues. No message should be submitted automatically.
- [ ] Profile a release build (`cargo build --locked --release --target x86_64-pc-windows-msvc`) using Task Manager/Performance Monitor or Windows Performance Recorder. Compare idle, launcher typing, fullscreen gaming, settings navigation and resume; watch private bytes/working set and thread CPU over an extended session. Record actual measurements; a working-set rise alone is not a leak.

## Release-readiness follow-up (not yet run)
- [ ] Load a v6 profile with customized shortcuts and verify a pre-migration backup and preserved pins/appearance; test newer-schema read-only handling.
- [ ] Set two conflicting DesktopUI shortcuts and a shortcut already registered by another program; verify feedback and registration state.
- [ ] Change monitor/edge, enable TopBar and enable Replacement from Floating; verify Keep, Revert, close Settings, timeout, and force-quit before confirmation. Verify the last committed profile survives.
- [ ] In Replacement, press Ctrl+Alt+Shift+D; verify taskbar, Windows key, TopBar reservation and dock work area recover, including Explorer restart. Test shortcut conflict and button fallback.
- [ ] Enable/disable presentation and Windows animation preferences while running; verify no loss of launcher navigation, no stuck windows, and normal display state on exit.
- [ ] Search personal folders quickly, cancel by typing, change search filter, clear local activity, revoke file search and re-enable; verify no stale results or UI freezes.
- [ ] Test one long-running shell enumeration or slow local drive. Confirm the UI times out without launching duplicate workers; verify completion or restart recovery.
- [ ] Confirm compatibility statuses and resource counts on low-memory, battery saver and Remote Desktop sessions.
- [ ] Reset and undo categories; verify unrelated settings, pins, permissions and backups survive.
- [ ] Run release benchmarking in Floating mode for the same duration/workload before and after; compare CPU, private bytes, working set, thread count and handle growth. Check GDI/USER growth in the dashboard and Windows tools.

## Performance and reliability update
- Run formatting, Windows-target cargo check and all tests before packaging. Build release mode and compare CPU, working set, GPU use, handle/GDI counts and startup time against the previous build; do not infer gains from implementation alone.
- Leave applications on two or more displays for at least two five-minute samples. Verify an inactive secondary dock is retired, TopBar effects are suspended, and the active display/main dock remain available. Move the pointer to the sleeping monitor; test keyboard-only use, fullscreen, pointer stationary with active foreground, docking/undocking, RDP, Windows sleep/wake and display reconnect. A transition may take until the next scheduled sample.
- Leave DesktopUI idle without typing, then confirm the health monitor does not flag a freeze. Hold a confirmation/menu longer than five minutes and confirm no false recovery. Test a deliberately stalled *test build* with exit recovery disabled, then opt in under controlled conditions; ensure the taskbar journal restores the original preferences.
- Test the notification-area menu, Explorer restart/re-registration, and recovery shortcut. Pause and resume integrations, revoke session permissions, cancel the confirmation, force-close while paused, and restart. Never kill Explorer or another user app from DesktopUI.
- Test large launcher catalogues, long searches, pinned grids, grouped results, Enter, keyboard focus, fast typing and Files filter; verify no global desktop stutter and scroll reaches all results.
- Test Shell helper timeout, restart, parent exit, and fallback results. Confirm helpers don't acquire the main instance mutex, change system state, or survive their parent.
- Stress audio/brightness sliders and radio controls; queue saturation must not block the UI or report changes as applied when rejected. Verify endpoint changes, audio callback delivery and fallback on unsupported systems.
- Stress preference edits and shutdown; verify latest changes persist, preview rollback retains the previous committed layout, and disk failures show errors.
- Test icon cleanup using a disposable profile; verify only owned cache files are targeted, visible icons rebuild, and other data and backups remain intact. Review proposed pin repair paths; decline or approve and test changes across restart.

## Startup, confirmation, issues and write protection

- [ ] Restart Windows and sign out/in after a healthy session in both Floating and Replacement modes. Confirm no read-only banner, native taskbar restoration, and full dock startup after Explorer; repeat after force-closing the dock.
- [ ] Delay or restart Explorer during sign-in. Confirm the replacement guard remains disarmed until recovery succeeds, then activates without altering the original recovery journal. Check the emergency restore shortcut during recovery.
- [ ] Test custom confirmation in light, dark, high contrast and mixed-DPI displays. Test keyboard navigation, Escape, close, Cancel and Continue. No modification should occur on dismissal or dialog creation failure.
- [ ] Rapidly edit settings and log write attempts for at least 60 minutes in a test build. Verify coalescing, the 5-second normal spacing, 12/minute and 120/hour preference attempt caps, and the final shutdown reserve. Confirm latest edits persist; verify taskbar restoration remains available at the limit.
- [ ] Load more than 16 uncached icons in 5 minutes and verify visible icons still arrive from memory after the disk budget is exhausted. Check actual disk I/O and cache size using Windows tools.
- [ ] Search Settings for Report a bug and Feature requests; select the result and confirm the corresponding Issues section is visible. No webhook submission controls should remain.
- [ ] Leave the new Issues icon placeholders unfilled and run packaging. Verify the clipboard fallback in both Settings layouts; supply each Light/Dark ICO and confirm it loads. Verify About uses the provided artwork in both themes.
- [ ] Run the release script in a disposable checkout with the old origin and confirm it refuses before fetch or version changes. Configure DesktopUI-Team/DesktopUI as both fetch and push origin, then validate the release and update-feed URLs without publishing a release.

## DesktopUI rebrand upgrade checks
- [ ] Fresh install: confirm DesktopUI is shown in Start, Apps & features, installer, taskbar, Settings, and all generated filenames.
- [ ] Upgrade a running previous build in Replacement mode; verify cooperative shutdown, taskbar recovery, preserved settings, pinned apps, and single-instance ownership.
- [ ] Upgrade with an enabled startup task, then with a disabled/deleted task; verify there is no duplicate task and the disabled preference is respected.
- [ ] Verify manual first upgrade and subsequent DesktopUI automatic update use the correct repository and new installer filename.
- [ ] Uninstall after upgrade with Keep preferences selected and confirm the Windows taskbar is restored.