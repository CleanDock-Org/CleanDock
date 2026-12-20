# Run only AFTER copying the new CleanDock folder contents over the repo.
[CmdletBinding(SupportsShouldProcess)]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not (Test-Path -LiteralPath (Join-Path $root 'Cargo.toml') -PathType Leaf)) {
    throw 'Run this script from the new CleanDock project.'
}
$pairs = @(
    ,@('src\file_search.rs', 'src\search_ranking.rs')
    ,@('src\platform\input\shortcuts.rs', 'src\platform\input\global_hotkeys.rs')
    ,@('installer\CheckForUpdsBlack.ico', 'Icons\CheckForUpdsBlack.ico')
    ,@('installer\CheckForUpdsIconWhite.ico', 'Icons\CheckForUpdsIconWhite.ico')
    ,@('installer\CleanDock-MenuLogo.ico', 'Icons\CleanDock-MenuLogo.ico')
    ,@('installer\CleanDockSettingsIcon-Dark.ico', 'Icons\CleanDockSettingsIcon-Dark.ico')
    ,@('installer\CleanDockSettingsIcon-White.ico', 'Icons\CleanDockSettingsIcon-White.ico')
    ,@('installer\DesktopDockDark.ico', 'Icons\DesktopDockDark.ico')
    ,@('installer\DesktopDockWhite.ico', 'Icons\DesktopDockWhite.ico')
    ,@('installer\SettingAbout-Icon.ico', 'Icons\SettingAbout-Icon.ico')
    ,@('installer\SettingsGeneral-Icon.ico', 'Icons\SettingsGeneral-Icon.ico')
    ,@('installer\SettingsSoftware-Icon.ico', 'Icons\SettingsSoftware-Icon.ico')
    ,@('installer\cleandock.ico', 'Icons\cleandock.ico')
    ,@('installer\verify-package.ps1', 'Updates\verify-package.ps1')
    ,@('installer\web-bootstrap.ps1', 'Updates\web-bootstrap.ps1')
    ,@('installer\web-bootstrap.rs', 'Updates\web-bootstrap.rs')
    ,@('installer\wizard-small.bmp', 'Icons\Installer\wizard-small.bmp')
    ,@('installer\wizzard.bmp', 'Icons\Installer\wizzard.bmp')
    ,@('src\bin\downloader.rs', 'Updates\downloader.rs')
    ,@('src\bin\web_installer.rs', 'Updates\web_installer.rs')
    ,@('src\changelog_ui.rs', 'Updates\changelog_ui.rs')
    ,@('src\platform\appbar.rs', 'src\platform\desktop\appbar.rs')
    ,@('src\platform\appearance.rs', 'src\platform\desktop\appearance.rs')
    ,@('src\platform\audio.rs', 'src\platform\devices\audio.rs')
    ,@('src\platform\autostart.rs', 'src\platform\system\autostart.rs')
    ,@('src\platform\battery.rs', 'src\platform\devices\battery.rs')
    ,@('src\platform\bluetooth.rs', 'src\platform\devices\bluetooth.rs')
    ,@('src\platform\brightness.rs', 'src\platform\devices\brightness.rs')
    ,@('src\platform\clickaway.rs', 'src\platform\desktop\clickaway.rs')
    ,@('src\platform\compatibility.rs', 'src\platform\desktop\compatibility.rs')
    ,@('src\platform\dock_extras.rs', 'src\platform\desktop\dock_extras.rs')
    ,@('src\platform\file_search.rs', 'src\platform\system\file_search.rs')
    ,@('src\platform\icons.rs', 'src\platform\system\icons.rs')
    ,@('src\platform\launcher.rs', 'src\platform\desktop\launcher.rs')
    ,@('src\platform\maintenance.rs', 'src\platform\system\maintenance.rs')
    ,@('src\platform\media.rs', 'src\platform\devices\media.rs')
    ,@('src\platform\menu.rs', 'src\platform\desktop\menu.rs')
    ,@('src\platform\monitors.rs', 'src\platform\desktop\monitors.rs')
    ,@('src\platform\native_quick.rs', 'src\platform\devices\native_quick.rs')
    ,@('src\platform\net.rs', 'src\platform\devices\net.rs')
    ,@('src\platform\notifications.rs', 'src\platform\system\notifications.rs')
    ,@('src\platform\power.rs', 'src\platform\devices\power.rs')
    ,@('src\platform\preview.rs', 'src\platform\desktop\preview.rs')
    ,@('src\platform\radios.rs', 'src\platform\devices\radios.rs')
    ,@('src\platform\shell.rs', 'src\platform\desktop\shell.rs')
    ,@('src\platform\taskbar.rs', 'src\platform\desktop\taskbar.rs')
    ,@('src\platform\taskbar_visibility.rs', 'src\platform\desktop\taskbar_visibility.rs')
    ,@('src\platform\theme.rs', 'src\platform\desktop\theme.rs')
    ,@('src\platform\widgets.rs', 'src\platform\desktop\widgets.rs')
    ,@('src\platform\wifi.rs', 'src\platform\devices\wifi.rs')
    ,@('src\platform\win_key.rs', 'src\platform\input\win_key.rs')
    ,@('src\platform\winwatch.rs', 'src\platform\desktop\winwatch.rs')
    ,@('src\update_state.rs', 'Updates\update_state.rs')
    ,@('src\updater.rs', 'Updates\updater.rs')
)
# All destinations must exist before any old paths are removed.
foreach ($pair in $pairs) {
    $new = Join-Path $root $pair[1]
    if (-not (Test-Path -LiteralPath $new -PathType Leaf)) {
        throw "Missing migrated file $($pair[1]); copy the complete archive first."
    }
}
foreach ($pair in $pairs) {
    $old = Join-Path $root $pair[0]
    if ((Test-Path -LiteralPath $old -PathType Leaf) -and $PSCmdlet.ShouldProcess($old, 'Remove obsolete migrated file')) {
        Remove-Item -LiteralPath $old -Force
    }
}
Write-Host 'Legacy path check complete. Review git status before committing.'
