# A Smoother Launcher, Better Updates & Release Fixes

## New application launcher
- A fullscreen, desktop-style launcher with a blurred wallpaper background.
- Finds your installed apps automatically, with their icons and names.
- Organize apps with drag and drop and folders. Your layout is saved between sessions.
- Search, page dots, mouse wheel and touchpad navigation.
- A redesigned power menu and a dedicated close button.
- Stays open when you launch an app.

## Arrange apps your way
- Drag icons between pages. Hold an icon over a page arrow to turn the page.
- Drop onto an empty spot to move an icon there, including a new page at the end.
- Drop onto an icon on another page to swap the two.
- Empty spots are saved as part of your layout.

## Smoother and more responsive
- Quicker opening animation, with icons rising into place.
- Pages now slide instead of jumping.
- Icons on neighboring pages load ahead of time.
- Faster hover response and easier scrolling between pages.
- The dock keeps magnifying and animating while the launcher is open.

## Fixes
- Fixed a Windows title bar appearing over DesktopUI when another window took focus.
- Fixed Settings, welcome and "What's new" windows not staying open alongside the launcher.
- Made the power menu readable with a solid background and black text.
- Made the page arrows easier to see.
- Adjusted the launcher window size to address it disappearing while Snipping Tool is open (not yet confirmed).

## Software updates
- Automatic update checks every three minutes.
- A lightweight update manifest (`updates.json`) reduces reliance on the GitHub API, with the API as a fallback.
- Better rate-limit handling, including retry scheduling and cooldowns that survive restarts.
- Limits on excessive manual update requests.
- Stable and preview channels, automatic downloads and verified installation are unchanged.

## Release process
- GitHub Actions now generates and publishes update metadata with each release.
- Corrected repository references to `DesktopUI-Team/DesktopUI`.
- Fixed portable ZIP and executable filename checks.
- More consistent asset names, so permanent download links are more reliable.

---

## Known limitations
- The launcher may still disappear while Snipping Tool is open.
- Window previews don't appear from the dock while the launcher is open.
- After saving a layout with empty spots, older versions may not be able to read your settings. Back them up before downgrading.
- Older CleanDock and OneUI installations may need a manual upgrade.
- Preview update checks and rollback lookups still use the GitHub API and its rate limits.
- Manifest-based update checks need a published release that includes `updates.json`.