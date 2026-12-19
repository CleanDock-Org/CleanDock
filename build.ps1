param(
    [switch]$Run,
    [switch]$Package,
    [string]$Repo = $env:CLEANDOCK_UPDATE_REPO
)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$target = "x86_64-pc-windows-msvc"

# In a Git checkout, infer the public release source from origin if not supplied.
if (-not $Repo -and (Get-Command git -ErrorAction SilentlyContinue)) {
    $origin = git remote get-url origin 2>$null
    if ($LASTEXITCODE -eq 0 -and $origin -match '^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+?)(?:\.git)?/?$') {
        $Repo = $Matches[1]
    }
}
if (-not $Repo) { $Repo = "Aidenthebest6789/CleanDock" }
if ($Repo -and $Repo -notmatch '^[A-Za-z0-9_-][A-Za-z0-9_.-]*/[A-Za-z0-9_-][A-Za-z0-9_.-]*$') {
    throw "Use -Repo owner/repository (without a URL)."
}
if ($Repo) {
    $env:CLEANDOCK_UPDATE_REPO = $Repo
    Write-Host "GitHub releases: https://github.com/$Repo/releases"
} else {
    Remove-Item Env:CLEANDOCK_UPDATE_REPO -ErrorAction SilentlyContinue
    Write-Warning "No GitHub repository configured."
}
if ($Package -and -not $Repo) {
    throw "Specify -Repo owner/repository or run from your GitHub checkout to build the online downloader."
}

rustup target add $target
if ($LASTEXITCODE -ne 0) { throw "Rust target installation failed" }
cargo test --locked --target $target
if ($LASTEXITCODE -ne 0) { throw "Tests failed" }
cargo build --locked --release --bin cleandock --target $target
if ($LASTEXITCODE -ne 0) { throw "Build failed" }
$exe = Join-Path $PSScriptRoot "target\$target\release\cleandock.exe"
Write-Host "Built $exe"

if ($Package) {
    cargo build --locked --release --bin downloader --target $target
    if ($LASTEXITCODE -ne 0) { throw "Downloader build failed" }
    cargo build --locked --release --bin web_installer --target $target
    if ($LASTEXITCODE -ne 0) { throw "Web installer build failed" }
    $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Packaging expects a stable x.y.z Cargo version." }
    $iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
    if (-not $iscc) { $iscc = Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe" }
    if (-not (Test-Path $iscc)) { throw "Install Inno Setup 6 (jrsoftware.org) then rerun with -Package." }
    $dist = New-Item -ItemType Directory -Path (Join-Path $PSScriptRoot "dist") -Force
    $setup = Join-Path $dist.FullName "CleanDock-Setup-$version.exe"
    $downloader = Join-Path $dist.FullName "CleanDock-Downloader.exe"
    $web_installer = Join-Path $dist.FullName "CleanDock-Web-Installer.exe"
    $portable = Join-Path $dist.FullName "cleandock-v$version-$target.zip"
    & $iscc "/DAppVersion=$version" "/DSourceExe=$exe" "/DRepo=$Repo" "installer\cleandock.iss"
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $setup)) { throw "Installer compilation failed" }
    cargo build --locked --release --bin setup --target $target
    if ($LASTEXITCODE -ne 0) { throw "Custom setup build failed" }
    $engine = [IO.File]::ReadAllBytes($setup)
    Copy-Item "target\$target\release\setup.exe" $setup -Force
    $stream = [IO.File]::Open($setup, [IO.FileMode]::Append)
    try {
        $stream.Write($engine, 0, $engine.Length)
        $length = [BitConverter]::GetBytes([UInt64]$engine.Length)
        $stream.Write($length, 0, 8)
        $marker = [Text.Encoding]::ASCII.GetBytes("CDSETUP1")
        $stream.Write($marker, 0, 8)
    } finally { $stream.Dispose() }
    Copy-Item "target\$target\release\downloader.exe" $downloader -Force
    Copy-Item "target\$target\release\web_installer.exe" $web_installer -Force
    Compress-Archive -LiteralPath $exe -DestinationPath $portable -Force
    @($setup, $downloader, $web_installer, $portable) | ForEach-Object {
        "$((Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($_))"
    } | Set-Content (Join-Path $dist.FullName "SHA256SUMS.txt") -Encoding ascii
    Write-Host "Created installer, downloader, web installer, portable ZIP and checksums in $($dist.FullName)"
}
if ($Run) { Start-Process $exe }
