## New features
- Added optional Low-resource mode in Desktop & Dock → Motion & Performance. Reduce animations, live previews, acrylic and idle background work without changing saved appearance choices.
- Added startup measurements and configurable session diagnostic logging in General → Startup & Maintenance. The Help & Support diagnostics report includes startup timing, build profile and CI commit revision.
- Added compatibility warnings for recognized taskbar customization applications in Windows window snapshots. The dock Notifications panel and Taskbar Integration settings show the warning without closing or modifying other apps.

## Performance and reliability
- Suspend dock animation updates while hidden and reduce idle polling for application windows, audio, wireless radios and battery status.
- Bound application icon caches, retry missing icons and continue using built-in placeholders when extraction fails.
- Refresh monitor selection, system controls, window snapshots and missing icons after a long frame gap, including typical sleep/wake events.
- Re-arm taskbar replacement after Explorer restarts without overwriting the original recovery journal.
- Extend automatic taskbar restoration retry time after an unexpected exit.

## Fixes
- Corrected the bundled Start menu icon filename to use CleanDock-MenuLogo.ico.
- Switch the built-in Settings icon between white artwork in dark mode and dark artwork in light mode across the dock, launcher, welcome screen and icon preview.
- Require valid embedded settings artwork and all six theme-specific icons when packaging a release, including when general tests are skipped.
- Display build provenance in About to help distinguish a locally compiled application from the installed release.
- Preserve existing user settings when upgrading.

## Known limitations
- Taskbar customization detection is best effort and may not identify background-only programs or injected shell extensions.
- Sleep/wake recovery uses elapsed-time detection. Live Windows testing is needed for resume, Explorer restarts and taskbar restoration.