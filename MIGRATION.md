# DesktopUI rebrand: applying the combined update

This archive contains **only changed or renamed source files**, compared with the supplied project snapshot. It includes the Issues/repository/control-center update as well as the DesktopUI rebrand. It is not a full repository or a built Windows installer.

1. Quit the dock, restore the Windows taskbar and commit or back up your current source.
2. Extract this ZIP directly into the existing repository root (the directory containing `Cargo.toml`), accept replacements, and preserve the existing `.git` directory. You do not need to extract the previous update separately.
3. ZIP extraction cannot remove obsolete filenames. Preview and then run the included source cleanup script:

   ```powershell
   .\scripts\Remove-LegacyPaths.ps1 -WhatIf
   .\scripts\Remove-LegacyPaths.ps1
   ```

   This removes only the old installer script and two previously branded icon filenames after checking that their replacements exist. It does not remove installed software, settings, Git history or other artwork.
4. Replace the supplied placeholder artwork in `icons/DesktopUI.ico` and `icons/DesktopUI-Startmenu.ico` when the new image is ready. Use `config/artwork.ini` for additional theme artwork.
5. Point the checkout at the new repository and verify both URLs:

   ```powershell
   git remote set-url origin https://github.com/DesktopUI-Team/DesktopUI.git
   git remote set-url --push origin https://github.com/DesktopUI-Team/DesktopUI.git
   git remote -v
   cargo fmt --all
   cargo check --locked --all-targets --target x86_64-pc-windows-msvc
   cargo test --locked --target x86_64-pc-windows-msvc
   .\build.ps1 -Package
   ```

6. Complete the Windows checklist, including upgrade from the old app and uninstall, before committing and running `.\release.ps1 patch`. The ZIP leaves the Cargo version unchanged. The release command increments it.

## Existing installations

- Fresh installs and settings use DesktopUI paths. Upgrades keep the same Inno Setup application ID and the existing installation directory. An existing `%APPDATA%\CleanDock` profile is reused deliberately to preserve settings, backups and taskbar recovery records. Do not delete or rename this folder while the app is running.
- The former app's mutex and maintenance-event identities remain stable for safe shutdown and taskbar recovery during the first upgrade.
- Enabled old scheduled startup tasks are migrated to DesktopUI. Disabled tasks are not re-enabled. Registry-only startup entries without a verified enabled task are retired; users can turn on DesktopUI's startup preference explicitly.
- Earlier installations may not recognize the renamed installer filename. Download and run the DesktopUI setup manually for the first upgrade; subsequent DesktopUI releases use the new asset names.
- The old website address is intentionally retained until the maintainer supplies a new URL. The website itself is not contained in this source archive.
- Signing and Store certification remain separate steps. If you have a signing certificate configured, the renamed environment variable is `DESKTOPUI_SIGNING_THUMBPRINT`. The update repository override is `DESKTOPUI_UPDATE_REPO`.