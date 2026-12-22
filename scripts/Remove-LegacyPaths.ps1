# Apply the combined DesktopUI rebrand ZIP before running this source-only helper.
[CmdletBinding(SupportsShouldProcess)]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $root 'Cargo.toml'
if (-not (Test-Path -LiteralPath $cargo -PathType Leaf) -or
    -not (Select-String -LiteralPath $cargo -Pattern '^name\s*=\s*"desktopui"\s*$' -Quiet)) {
    throw 'Run this script from the updated DesktopUI source repository.'
}
$pairs = @(
    ,@('installer\cleandock.iss', 'installer\desktopui.iss')
    ,@('icons\cleandock.ico', 'icons\desktopui.ico')
    ,@('icons\Cleandock-Startmenu.ico', 'icons\DesktopUI-Startmenu.ico')
)
foreach ($pair in $pairs) {
    $new = Join-Path $root $pair[1]
    if (-not (Test-Path -LiteralPath $new -PathType Leaf)) {
        throw "Missing replacement $($pair[1]); extract the combined ZIP first."
    }
    if (((Get-Item -LiteralPath $new).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Replacement is a link: $new"
    }
}
foreach ($pair in $pairs) {
    $old = Join-Path $root $pair[0]
    if (Test-Path -LiteralPath $old -PathType Leaf) {
        if (((Get-Item -LiteralPath $old).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw "Old file is a link: $old"
        }
        if ($PSCmdlet.ShouldProcess($old, 'Remove obsolete source file')) {
            Remove-Item -LiteralPath $old
        }
    }
}
Write-Host 'DesktopUI source path cleanup complete. Review git status before committing.'
