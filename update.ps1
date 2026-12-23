param(
    [Parameter(Position=0,Mandatory=$true)][ValidateSet('full','patch')][string]$Mode,
    [Parameter(Position=1,Mandatory=$true)][ValidateSet('release')][string]$Action,
    [switch]$Fast,
    [switch]$Local,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
if (($Fast -and $Local) -or ($Mode -eq 'full' -and ($Fast -or $Local))) {
    throw 'Use full release, patch -Fast release, or patch -Local release.'
}
if ($Mode -eq 'patch' -and -not ($Fast -or $Local)) { throw 'Choose -Fast or -Local.' }
& (Join-Path $PSScriptRoot 'release.ps1') patch -Full:($Mode -eq 'full') -Fast:$Fast -Local:$Local -DryRun:$DryRun
