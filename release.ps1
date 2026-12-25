param(
    [Parameter(Position=0)][string]$Version = 'patch',
    [switch]$DryRun,
    [switch]$RunTests,
    [switch]$Fast,
    [switch]$Local,
    [switch]$Full
)
$ErrorActionPreference = 'Stop'
$timer = [Diagnostics.Stopwatch]::StartNew()
if (@($Fast, $Local, $Full).Where({ $_ }).Count -gt 1) { throw "Choose one release mode." }
Set-Location $PSScriptRoot

function Invoke-GitChecked {
    & git @args
    if ($LASTEXITCODE -ne 0) { throw "git failed: $args" }
}
function Invoke-CargoChecked {
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo failed: $args" }
}

# ── Preflight ────────────────────────────────────────────────────────────────
foreach ($tool in 'git', 'cargo') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool was not found on PATH." }
}
$officialRepo = 'DesktopUI-Team/DesktopUI'
$officialRemotePattern = '^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)DesktopUI-Team/DesktopUI(?:\.git)?/?$'
if (-not $Local) {
$fetchUrls = @(Invoke-GitChecked remote get-url --all origin)
$pushUrls = @(Invoke-GitChecked remote get-url --push --all origin)
if ($fetchUrls.Count -ne 1 -or $pushUrls.Count -ne 1 -or
    $fetchUrls[0] -notmatch $officialRemotePattern -or $pushUrls[0] -notmatch $officialRemotePattern) {
    throw "Origin does not point to $officialRepo for both fetch and push. Run: git remote set-url origin https://github.com/$officialRepo.git (also correct any separate push URL), then retry."
}
$branch = Invoke-GitChecked branch --show-current
if ($branch -ne 'main') { throw 'Run releases from main.' }
Invoke-GitChecked fetch origin main --tags
Invoke-GitChecked merge-base --is-ancestor origin/main HEAD
}

# Fail early on stray files, before anything is modified. The release helper and
# .gitignore are staged by this script, so they are allowed to be untracked.
$helpers = @('release.ps1', 'update.ps1', '.gitignore')
$stray = @(Invoke-GitChecked ls-files --others --exclude-standard | Where-Object { $helpers -notcontains $_ })
if ($stray.Count -gt 0) {
    throw "Untracked files remain:`n  $($stray -join "`n  ")`nStage intended source files or ignore them, then retry."
}

# ── Work out the next version ────────────────────────────────────────────────
$manifestPath = Join-Path $PSScriptRoot 'Cargo.toml'
$lockPath = Join-Path $PSScriptRoot 'Cargo.lock'
$pattern = '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"'
$manifest = [IO.File]::ReadAllText($manifestPath)
$m = [regex]::Match($manifest, $pattern)
if (-not $m.Success) { throw 'Stable Cargo version not found.' }
$base = [version]$m.Groups[1].Value
foreach ($existing in (Invoke-GitChecked tag --list 'v*')) {
    if ($existing -match '^v(\d+\.\d+\.\d+)$') {
        $candidate = [version]$Matches[1]
        if ($candidate -gt $base) { $base = $candidate }
    }
}
switch ($Version) {
    'patch' { $next = "$($base.Major).$($base.Minor).$($base.Build + 1)" }
    'minor' { $next = "$($base.Major).$($base.Minor + 1).0" }
    'major' { $next = "$($base.Major + 1).0.0" }
    default {
        if ($Version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') { throw 'Use patch, minor, major or x.y.z.' }
        $next = $Version
    }
}
if ([version]$next -le $base) { throw "Version must be greater than $base." }
$tag = "v$next"

if ($DryRun) {
    Write-Host "Dry run: would release DesktopUI $tag (current highest version is $base). Nothing was changed." -ForegroundColor Yellow
    exit 0
}

Write-Host "Preparing DesktopUI $tag" -ForegroundColor Cyan

# Remember the originals so a failed run can be rolled back cleanly. Without this,
# a failed run leaves Cargo.toml bumped, and the next run would skip a version.
$originalManifest = [IO.File]::ReadAllBytes($manifestPath)
$originalLock = if (Test-Path $lockPath) { [IO.File]::ReadAllBytes($lockPath) } else { $null }
$tagged = $false
$committed = $false

try {
    $updated = ([regex]::new($pattern)).Replace($manifest, "version = `"$next`"", 1)
    [IO.File]::WriteAllText($manifestPath, $updated, [Text.UTF8Encoding]::new($false))
    $verify = [regex]::Match([IO.File]::ReadAllText($manifestPath), $pattern)
    if (-not $verify.Success -or $verify.Groups[1].Value -ne $next) { throw 'Cargo.toml version update did not apply.' }

    # Change only the root package lock entry; do not resolve dependencies again.
    $lockText = [IO.File]::ReadAllText($lockPath)
    $lockPattern = '(?m)(^name = "DesktopUI"\r?\nversion = ")' + [regex]::Escape($m.Groups[1].Value) + '(")'
    $lockRegex = [regex]::new($lockPattern)
    if ($lockRegex.Matches($lockText).Count -ne 1) { throw 'Expected exactly one DesktopUI lockfile entry.' }
    $lockText = $lockRegex.Replace($lockText, ('${1}' + $next + '${2}'), 1)
    [IO.File]::WriteAllText($lockPath, $lockText, [Text.UTF8Encoding]::new($false))
    Invoke-CargoChecked fmt --all -- --check
    if ($Full -or $Local) {
        & (Join-Path $PSScriptRoot 'build.ps1') -Package
        & (Join-Path $PSScriptRoot 'Updates/verify-package.ps1') -Directory dist -Version $next
    } elseif (-not $Fast) {
        Invoke-CargoChecked check --locked --target x86_64-pc-windows-msvc
        if ($RunTests) { Invoke-CargoChecked test --locked --target x86_64-pc-windows-msvc }
    }
    if ($Local) {
        [IO.File]::WriteAllBytes($manifestPath, $originalManifest)
        [IO.File]::WriteAllBytes($lockPath, $originalLock)
        Write-Host "Verified local packages for $tag in dist. Source version restored; nothing published." -ForegroundColor Green
        Write-Host ("Elapsed: {0:mm\:ss}" -f $timer.Elapsed)
        return
    }

    # Stage tracked changes and the release helper; new source files must be staged by the developer.
    Invoke-GitChecked add -u
    $toAdd = @($helpers | Where-Object { Test-Path (Join-Path $PSScriptRoot $_) })
    if ($toAdd.Count -gt 0) { Invoke-GitChecked add -- @toAdd }
    Invoke-GitChecked status --short
    $untracked = @(Invoke-GitChecked ls-files --others --exclude-standard)
    if ($untracked.Count -gt 0) { throw 'Untracked files remain. Stage intended source files or ignore them, then retry with the desired version.' }

    Invoke-GitChecked commit -m "Release $tag"
    $committed = $true
    Invoke-GitChecked tag -a $tag -m "DesktopUI $tag"
    $tagged = $true
    Invoke-GitChecked push --atomic origin 'HEAD:refs/heads/main' "refs/tags/$tag"
}
catch {
    $reason = $_.Exception.Message
    $ErrorActionPreference = 'Continue'
    Write-Host "Release failed: $reason" -ForegroundColor Red
    if ($tagged)    { & git tag -d $tag | Out-Null }
    if ($committed) { & git reset --soft 'HEAD~1' | Out-Null }
    [IO.File]::WriteAllBytes($manifestPath, $originalManifest)
    if ($null -ne $originalLock) { [IO.File]::WriteAllBytes($lockPath, $originalLock) }
    if (-not $Local) { & git reset -q HEAD -- Cargo.toml Cargo.lock 2>$null | Out-Null }
    Write-Host "Rolled back the version bump. Nothing was pushed." -ForegroundColor Yellow
    exit 1
}

Write-Host "Pushed DesktopUI $tag. GitHub Actions will build and publish the release." -ForegroundColor Green
Write-Host 'https://github.com/DesktopUI-Team/DesktopUI/actions'
Write-Host ("Elapsed: {0:mm\:ss}" -f $timer.Elapsed)