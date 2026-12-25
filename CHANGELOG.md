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

## Real site logos in the media player
- Videos from YouTube, Netflix, Twitch and other supported sites now show the site's own logo.
- Music keeps its album cover. The site's logo appears when a track has no cover.
- Logos are downloaded from the sites themselves, then saved on your PC for about 30 days.
- If a logo can't be downloaded, the browser's icon is shown instead.
- See the updated Privacy Policy for what a site can see when its logo is downloaded.

## Redesigned installer
- Modernized the offline and online installer interfaces.
- Replaced the generic installer logo with the official DesktopUI icon.
- Added consistent DesktopUI branding throughout the installer.
- Improved typography, spacing, buttons and content panels.
- Added light and dark theme styling.
- Improved installation progress, completion and error screens.
- Automatically detects existing installations and displays an Update DesktopUI button when appropriate.
- Preserved existing installation security and verification checks.

## Fixes
- Fixed a Windows title bar appearing over DesktopUI when another window took focus.
- Fixed Settings, welcome and "What's New" windows not staying open alongside the launcher.
- Made the power menu readable with a solid background and black text.
- Made the page arrows easier to see.
- Adjusted the launcher window size to address it disappearing while Snipping Tool is open (not yet confirmed).

## Software updates
- Automatic update checks every three minutes.
- A lightweight update manifest (`updates.json`) reduces reliance on the GitHub API, with the API as a fallback.
- Better rate-limit handling, including retry scheduling and cooldowns that survive restarts.
- Added a 30-second cooldown between manual update checks.
- Attempting to check again during the cooldown displays an error explaining why and how long to wait.
- Improved release metadata refreshes to prevent outdated update information.
- Addressed an issue where the latest update would not be detected until rolling back to an older version.
- Automatic checks continue even when an earlier update is already available.
- Improved detection of newly published releases.
- Reduced unnecessary GitHub API requests without increasing the automatic update interval.
- Stable and preview channels, automatic downloads and verified installation are unchanged.

## Release process
- Introduced a new, faster release system.
- Improved Rust compilation through Thin LTO and parallel code generation.
- Improved build caching and portable ZIP compression.
- Reduced redundant compilation and dependency resolution.
- Added release execution timing.
- GitHub Actions now generates and publishes update metadata with each release.
- Corrected repository references to `DesktopUI-Team/DesktopUI`.
- Fixed portable ZIP and executable filename checks.
- More consistent asset names, so permanent download links are more reliable.
- Preserved regression testing, checksum verification and package security checks.

### New release commands
- `.\update.ps1 full release` — Complete local testing, packaging, verification and publication.
- `.\update.ps1 patch -Fast release` — Faster publishing for everyday updates, with GitHub Actions handling compilation and verification.
- `.\update.ps1 patch -Local release` — Builds and verifies release packages locally without publishing.

---

## Known limitations
- The launcher may still disappear while Snipping Tool is open.
- Window previews don't appear from the dock while the launcher is open.
- After saving a layout with empty spots, older versions may not be able to read your settings. Back them up before downgrading.
- Older CleanDock and OneUI installations may need a manual upgrade.
- Preview update checks and rollback lookups still use the GitHub API and its rate limits.
- GitHub-imposed rate limits may require waiting longer than the standard 30-second manual update cooldown.
- Manifest-based update checks need a published release that includes `updates.json`.
- The latest installer and update detection improvements require further Windows runtime validation.
- Actual release build-time improvements have not yet been benchmarked.