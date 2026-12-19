param([Parameter(Position=0)][string]$Version = 'patch')
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
function Invoke-GitChecked {
    & git @args
    if ($LASTEXITCODE -ne 0) { throw "git failed: $args" }
}
$branch = Invoke-GitChecked branch --show-current
if ($branch -ne 'main') { throw 'Run releases from main.' }
Invoke-GitChecked fetch origin main --tags
Invoke-GitChecked merge-base --is-ancestor origin/main HEAD
$pattern = '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"'
$manifest = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'Cargo.toml'))
$m = [regex]::Match($manifest, $pattern)
if (-not $m.Success) { throw 'Stable Cargo version not found.' }
$base = [version]$m.Groups[1].Value
foreach ($tag in (Invoke-GitChecked tag --list 'v*')) {
    if ($tag -match '^v(\d+\.\d+\.\d+)$') {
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
Write-Host "Preparing CleanDock $tag" -ForegroundColor Cyan
$path = Join-Path $PSScriptRoot 'Cargo.toml'
$updated = ([regex]::new($pattern)).Replace($manifest, "version = `"$next`"", 1)
[IO.File]::WriteAllText($path, $updated, [Text.UTF8Encoding]::new($false))
# Refresh only the local package version in the lockfile using Cargo.
& cargo metadata --format-version 1 --no-deps | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed.' }
& cargo check --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Cargo check failed. No release pushed.' }
& cargo fmt --all
if ($LASTEXITCODE -ne 0) { throw 'Formatting failed.' }
# Stage tracked changes and the release helper; new source files must be staged by the developer.
Invoke-GitChecked add -u
Invoke-GitChecked add -- release.ps1 .gitignore
Invoke-GitChecked status --short
$untracked = @(Invoke-GitChecked ls-files --others --exclude-standard)
if ($untracked.Count -gt 0) { throw 'Untracked files remain. Stage intended source files or ignore them, then retry with the desired version.' }
Invoke-GitChecked commit -m "Release $tag"
Invoke-GitChecked tag -a $tag -m "CleanDock $tag"
Invoke-GitChecked push --atomic origin 'HEAD:refs/heads/main' "refs/tags/$tag"
Write-Host "Pushed $tag. GitHub Actions will build and publish the release." -ForegroundColor Green
Write-Host 'https://github.com/Aidenthebest6789/CleanDock/actions'