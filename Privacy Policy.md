# DesktopUI Privacy Policy

**Effective date: December 25, 2026**

This Privacy Policy explains how the DesktopUI maintainer and the DesktopUI software handle information. It applies to the DesktopUI Windows app, official installers and update service. DesktopUI is maintained by [Aiden Sawyer](https://github.com/Aidenthebest6789) and [DesktopUI-Team](https://github.com/DesktopUI-Team).

This Policy should be read together with the [DesktopUI Terms of Service](Terms%20of%20Service.md). If either document is updated, the newest published version is the version that applies.

## 1. Information processed on your device

DesktopUI does not require a DesktopUI account. The current official application does not include advertising trackers, usage analytics or automatic crash-report uploads.

To provide its features, DesktopUI processes the following information locally:

- **Preferences and pinned applications:** Dock settings, layout, app names, paths and launch arguments are saved to your Windows user profile.
- **Launcher and file search:** Installed and running application information, search queries, filenames and paths are used to find and launch items. File search does not index or upload file contents.
- **Window previews and media:** Running window titles, previews, and available media titles, artists, playback status and artwork are used to display information and control playback.
- **System controls:** Windows provides network and nearby-device information, audio, display, battery and other system status needed to operate the dock.
- **Wi-Fi passwords:** A password entered into DesktopUI is handled temporarily in memory and passed to Windows to connect or create a network profile. DesktopUI does not store it in its preferences or send it to the maintainer. Windows manages saved network credentials.
- **Keyboard shortcuts:** DesktopUI handles relevant Windows-key events to support its launcher. It does not record general keyboard input.

These features operate on your computer. DesktopUI does not routinely upload preferences, searches, file information, window previews, media status or system status to the maintainer.

## 2. Internet connections and third parties

The official installer and update service contact GitHub's public release service to retrieve release information, changelogs and installation files. Automatic update checks are enabled by default and can be disabled in DesktopUI's Updates settings.

GitHub receives normal connection information, including your IP address, requested URL and application user-agent, which may include the DesktopUI version. GitHub processes that information under its own [Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

When media from a supported streaming site, such as YouTube, Netflix or Spotify, plays in a supported browser, DesktopUI may download that site's icon to show in the media player. The icon comes directly from the site or its own content delivery servers, not from a separate icon service. For some sites, DesktopUI also reads the start of the site's public home page to find the current icon. The site or its hosting provider receives normal connection information, including your IP address, the requested URL and the application name "DesktopUI". DesktopUI does not send the title of what is playing, the address of the page you are viewing or your account information, and it does not use your browser's cookies. Icons are saved on your computer and are normally requested again only after about 30 days. If a download fails, DesktopUI tries again later. There is currently no separate setting to turn this off, but icons are not downloaded in safe mode. Each site handles this information under its own privacy policy.

Windows, installed applications and external services may process information separately when you use their features. Those services are governed by their own privacy practices. DesktopUI's use of third-party code and services does not give the maintainer control over their independent handling of information.

## 3. Support, information sharing and retention

If you voluntarily contact DesktopUI support, the maintainer may receive your username or contact details, messages, screenshots, error logs and other information you choose to share. This information is used to respond to requests and improve or troubleshoot the software.

Information posted in public GitHub issues or public Discord channels may be visible to others. Do not include passwords, network credentials or other sensitive personal information in public reports.

GitHub and Discord operate under their own privacy policies: [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) and [Discord](https://discord.com/privacy). Support information may be processed where those services or the maintainer operate.

The maintainer does not sell personal information or use it for targeted advertising. Support information is retained only for as long as reasonably necessary for troubleshooting, support, security or legal obligations. Public posts and platform records may remain available under the relevant service's retention rules. Information may be disclosed when required by law.

## 4. Local storage and your choices

DesktopUI stores preferences, including pinned apps, at:

`%APPDATA%\DesktopUI\settings.toml`

Existing CleanDock profiles may continue to be used in their original directory to preserve preferences and recovery records.

Downloaded site icons are stored at `%LOCALAPPDATA%\DesktopUI\site-icons`. You can delete that folder at any time, and DesktopUI will download an icon again when it is next needed.

DesktopUI may also create local settings backups, taskbar recovery records and temporary installer files. Preferences remain on your computer until removed or reset and may be preserved when you upgrade or uninstall.

You can disable automatic update checks, change dock preferences and choose Floating rather than Replacement mode in Settings. To remove saved data, quit and uninstall DesktopUI, allow it to restore the Windows taskbar, and select the option to remove saved preferences. After the taskbar is restored and the app is uninstalled, you can remove any remaining DesktopUI settings or backups. Do not delete recovery records while DesktopUI is actively replacing the taskbar. Saved Wi-Fi profiles are managed separately in Windows.

## 5. Privacy requests and policy changes

Depending on applicable law, you may have rights to access, correct, delete or obtain personal information the maintainer holds about you, object to or restrict its use, and complain to the relevant privacy regulator.

To make a privacy request, send a direct message to the DesktopUI maintainer through the official DesktopUI Discord server. If you cannot reach the maintainer there, request a private contact method through [GitHub Issues](https://github.com/DesktopUI-Team/DesktopUI/issues). Do not post personal information in a public issue or channel. For information held independently by GitHub or Discord, use their privacy request procedures.

This Policy will be updated if DesktopUI's data practices change. The latest version and effective date will be published in the official repository. Where legally required, additional notice or consent will be provided before new data processing begins.

The DesktopUI Privacy Policy is available on our [official website](https://desktopui.1chenyip.dev/Privacy-Policy) and can also be accessed directly in this repository.