param(
    [switch]$Run,
    [switch]$Package,
    [string]$Repo = $env:CLEANDOCK_UPDATE_REPO
)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$target = "x86_64-pc-windows-msvc"

# Detect GitHub repository
if (-not $Repo -and (Get-Command git -ErrorAction SilentlyContinue)) {
    $origin = git remote get-url origin 2>$null

    if ($LASTEXITCODE -eq 0 -and $origin -match '^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+?)(?:\.git)?/?$') {
        $Repo = $Matches[1]
    }
}

if (-not $Repo) {
    $Repo = "Aidenthebest6789/CleanDock"
}

if ($Repo -notmatch '^[A-Za-z0-9_-][A-Za-z0-9_.-]*/[A-Za-z0-9_-][A-Za-z0-9_.-]*$') {
    throw "Use -Repo owner/repository (without a URL)."
}

$env:CLEANDOCK_UPDATE_REPO = $Repo

Write-Host ""
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "       CleanDock Build System" -ForegroundColor Cyan
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "GitHub releases: https://github.com/$Repo/releases"
Write-Host "Build target: $target"

# Detect Inno Setup before compiling
if ($Package) {
    Write-Host ""
    Write-Host "Locating Inno Setup..." -ForegroundColor Cyan

    $iscc = $null

    $command = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1

    if ($command) {
        $iscc = $command.Source
    }

    if (-not $iscc -or -not (Test-Path -LiteralPath $iscc -PathType Leaf)) {
        $locations = @(
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
        )

        $iscc = $locations |
            Where-Object {
                Test-Path -LiteralPath $_ -PathType Leaf
            } |
            Select-Object -First 1
    }

    if (-not $iscc) {
        throw "Inno Setup 6 could not be located. Install it from https://jrsoftware.org/isdl.php"
    }

    Write-Host "Found Inno Setup: $iscc" -ForegroundColor Green
}

# Install required Rust target
Write-Host ""
Write-Host "Checking Rust target..." -ForegroundColor Cyan

rustup target add $target

if ($LASTEXITCODE -ne 0) {
    throw "Rust target installation failed."
}

# Run tests
Write-Host ""
Write-Host "Running CleanDock tests..." -ForegroundColor Cyan

cargo test --locked --target $target

if ($LASTEXITCODE -ne 0) {
    throw "Tests failed."
}

# Build main application
Write-Host ""
Write-Host "Building CleanDock..." -ForegroundColor Cyan

cargo build --locked --release --bin cleandock --target $target

if ($LASTEXITCODE -ne 0) {
    throw "CleanDock build failed."
}

$exe = Join-Path $PSScriptRoot "target\$target\release\cleandock.exe"

if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "CleanDock executable was not found."
}

Write-Host "Built: $exe" -ForegroundColor Green

# Package release files
if ($Package) {

    # Read application version
    $version = [regex]::Match(
        (Get-Content Cargo.toml -Raw),
        '(?m)^version\s*=\s*"([^"]+)"'
    ).Groups[1].Value

    if ($version -notmatch '^\d+\.\d+\.\d+$') {
        throw "Packaging expects a stable x.y.z Cargo version."
    }

    Write-Host ""
    Write-Host "Packaging CleanDock v$version" -ForegroundColor Cyan

    # Build downloader
    Write-Host "Building downloader..." -ForegroundColor Cyan

    cargo build --locked --release --bin downloader --target $target

    if ($LASTEXITCODE -ne 0) {
        throw "Downloader build failed."
    }

    # Build web installer
    Write-Host "Building web installer..." -ForegroundColor Cyan

    cargo build --locked --release --bin web_installer --target $target

    if ($LASTEXITCODE -ne 0) {
        throw "Web installer build failed."
    }

    # Build custom graphical installer
    Write-Host "Building custom installer..." -ForegroundColor Cyan

    cargo build --locked --release --bin setup --target $target

    if ($LASTEXITCODE -ne 0) {
        throw "Custom setup build failed."
    }

    # Create output directory
    $dist = New-Item `
        -ItemType Directory `
        -Path (Join-Path $PSScriptRoot "dist") `
        -Force

    $setup = Join-Path $dist.FullName "CleanDock-Setup-$version.exe"
    $downloader = Join-Path $dist.FullName "CleanDock-Downloader.exe"
    $web_installer = Join-Path $dist.FullName "CleanDock-Web-Installer.exe"
    $portable = Join-Path $dist.FullName "cleandock-v$version-$target.zip"
    $checksums = Join-Path $dist.FullName "SHA256SUMS.txt"

    # Remove stale output files
    foreach ($file in @($setup, $downloader, $web_installer, $portable, $checksums)) {
        if (Test-Path -LiteralPath $file) {
            Remove-Item -LiteralPath $file -Force
        }
    }

    # Compile Inno Setup installation engine
    Write-Host ""
    Write-Host "Compiling installation engine..." -ForegroundColor Cyan

    & $iscc `
        "/DAppVersion=$version" `
        "/DSourceExe=$exe" `
        "/DRepo=$Repo" `
        "installer\cleandock.iss"

    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $setup)) {
        throw "Installer compilation failed."
    }

    # Embed installation engine into custom Rust installer
    Write-Host "Creating custom graphical installer..." -ForegroundColor Cyan

    $engine = [IO.File]::ReadAllBytes($setup)

    Copy-Item `
        "target\$target\release\setup.exe" `
        $setup `
        -Force

    $stream = [IO.File]::Open(
        $setup,
        [IO.FileMode]::Append
    )

    try {
        $stream.Write($engine, 0, $engine.Length)

        $length = [BitConverter]::GetBytes(
            [UInt64]$engine.Length
        )

        $stream.Write($length, 0, 8)

        $marker = [Text.Encoding]::ASCII.GetBytes("CDSETUP1")

        $stream.Write($marker, 0, 8)
    }
    finally {
        $stream.Dispose()
    }

    # Copy downloader and web installer
    Copy-Item `
        "target\$target\release\downloader.exe" `
        $downloader `
        -Force

    Copy-Item `
        "target\$target\release\web_installer.exe" `
        $web_installer `
        -Force

    # Create portable ZIP
    Write-Host "Creating portable ZIP..." -ForegroundColor Cyan

    Compress-Archive `
        -LiteralPath $exe `
        -DestinationPath $portable `
        -Force

    # Generate SHA256 checksums
    Write-Host "Generating SHA256 checksums..." -ForegroundColor Cyan

    @($setup, $downloader, $web_installer, $portable) |
        ForEach-Object {
            $hash = (
                Get-FileHash -LiteralPath $_ -Algorithm SHA256
            ).Hash.ToLowerInvariant()

            $name = [IO.Path]::GetFileName($_)

            "$hash  $name"
        } |
        Set-Content $checksums -Encoding ascii

    # Display completed release
    Write-Host ""
    Write-Host "========================================" -ForegroundColor Green
    Write-Host "    BUILD COMPLETED SUCCESSFULLY" -ForegroundColor Green
    Write-Host "========================================" -ForegroundColor Green
    Write-Host ""
    Write-Host "Version: $version"
    Write-Host "Output: $($dist.FullName)"
    Write-Host ""

    Get-Item -LiteralPath @(
        $setup,
        $downloader,
        $web_installer,
        $portable,
        $checksums
    ) | Select-Object Name, @{
        Name = "Size (MB)"
        Expression = {
            [math]::Round($_.Length / 1MB, 2)
        }
    } | Format-Table -AutoSize

    Write-Host "Upload these files to:" -ForegroundColor Cyan
    Write-Host "https://github.com/$Repo/releases"
}

# Launch CleanDock if requested
if ($Run) {
    Write-Host "Launching CleanDock..." -ForegroundColor Cyan
    Start-Process $exe
}