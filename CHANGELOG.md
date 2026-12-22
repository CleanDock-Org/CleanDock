# New Launcher, Software Updates & Release Improvements

## Redesigned application launcher
- Introduced a modern, fullscreen application launcher with a desktop-inspired layout.
- Added separate Apps and Files menus for easier navigation.
- Automatically discovers installed applications and displays their icons and names.
- Added dynamic pagination based on the number of available applications.
- Supports mouse wheel, touchpad and page indicator navigation.
- Added customizable application ordering through drag and drop.
- Added application folders for improved organization.
- Preserves customized launcher layouts between sessions.
- Added a blurred desktop wallpaper background.
- Added a redesigned power menu and dedicated close button.
- Improved opening and closing animations.
- Keeps the launcher open when applications are launched.
- Improved dock interaction while the launcher is open.
- Moved application launching and wallpaper processing to background workers to improve responsiveness.
- Added wallpaper preloading and caching to reduce opening delays.
- Fixed unintended launcher dismissal when closing the power menu.
- Prevented accidental interaction with underlying launcher controls while a modal menu is open.

## Software updates

### Automatic update improvements
- Automatic update checks run every three minutes.
- Introduced a lightweight update manifest (`updates.json`) to reduce reliance on the GitHub REST API.
- Stable update checks use the published manifest when available.
- Added automatic GitHub API fallback when the update manifest is unavailable.
- Improved GitHub rate-limit detection and automatic retry scheduling.
- Added persistent rate-limit cooldowns that survive application restarts.
- Added protection against excessive manual update requests.
- Retained ETag caching for GitHub API requests.
- Preserved stable and preview update channels.
- Preserved automatic downloads, update notifications and verified installer installation.
- Improved update availability when GitHub API request limits are reached.

### Release infrastructure
- Updated GitHub Actions to automatically generate and publish update metadata alongside release assets.
- Corrected repository references to `DesktopUI-Team/DesktopUI`.
- Fixed portable ZIP filename capitalization inconsistencies.
- Fixed portable executable filename validation.
- Improved consistency between generated release assets and package verification.
- Preserved checksum validation, duplicate asset detection and archive security checks.
- Improved reliability of permanent website download links through consistent release asset naming.

## Stability and reliability
- Improved launcher responsiveness when opening applications.
- Reduced unnecessary launcher rendering after animations finish.
- Improved background wallpaper processing and texture reuse.
- Fixed launcher modal interaction regression.
- Improved compatibility between DesktopUI's renamed assets and release infrastructure.
- Retained existing system safety, privacy and recovery protections.

---

### Known limitations
- Older CleanDock and OneUI installations may require a manual upgrade to DesktopUI due to renamed installer assets.
- Preview update checks and release rollback lookups still rely on the GitHub API and remain subject to its rate limits.
- Manifest-based update checks require a successfully published release containing `updates.json`.
- Windows runtime validation and release workflow testing are required to confirm the latest improvements.