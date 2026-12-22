param(
    [switch]$Run,
    [switch]$Package,
    [switch]$SkipTests,
    [switch]$Lint,
    [switch]$PreviewPackage,
    [string]$SigningThumbprint = $env:DESKTOPUI_SIGNING_THUMBPRINT,
    [string]$Repo = $env:DESKTOPUI_UPDATE_REPO
)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$timer = [Diagnostics.Stopwatch]::StartNew()
$target = "x86_64-pc-windows-msvc"
$exe = Join-Path $PSScriptRoot "target\$target\release\DesktopUI.exe"

# ── Helpers ──────────────────────────────────────────────────────────────────

function Write-Step([string]$Message) {
    Write-Host ""
    Write-Host $Message -ForegroundColor Cyan
}

# Runs a native command (first argument) and throws if it exits non-zero.
function Invoke-Native {
    $file = $args[0]
    $rest = @($args | Select-Object -Skip 1)
    & $file @rest
    if ($LASTEXITCODE -ne 0) {
        throw "'$file $($rest -join ' ')' failed with exit code $LASTEXITCODE."
    }
}

# Quiet git query: returns $null when git is missing or the command fails.
function Get-GitOutput {
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) { return $null }
    $ErrorActionPreference = 'Continue'
    $out = & git @args 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    return $out
}

# ── Detect GitHub repository ─────────────────────────────────────────────────

# Default to the official release repository; explicit -Repo/environment overrides remain.
if (-not $Repo) {
    $Repo = "DesktopUI-Team/DesktopUI"
}

if ($Repo -notmatch '^[A-Za-z0-9_-][A-Za-z0-9_.-]*/[A-Za-z0-9_-][A-Za-z0-9_.-]*$') {
    throw "Use -Repo owner/repository (without a URL)."
}

$env:DESKTOPUI_UPDATE_REPO = $Repo

Write-Host ""
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "       DesktopUI Build System" -ForegroundColor Cyan
Write-Host "========================================" -ForegroundColor Cyan
Write-Host "GitHub releases: https://github.com/$Repo/releases"
Write-Host "Build target: $target"

# ── Packaging preflight (fail fast, before the slow build) ───────────────────

$version = $null
$iscc = $null

if ($Package) {
    # Release builds must embed the same supplied artwork as cargo run.
    $env:DESKTOPUI_REQUIRE_ICONS = '1'
    # Read the same stable-name/source mapping as build.rs.
    $artwork = ConvertFrom-StringData (Get-Content -LiteralPath 'config/artwork.ini' -Raw)
    $missingArtwork = @()
    foreach ($name in $artwork.Keys) {
        $relative = [string]$artwork[$name]
        $parts = $relative -split '/'
        if ($relative -notmatch '^icons/(?:[A-Za-z0-9 _.-]+/)*[A-Za-z0-9 _.-]+\.ico$' -or
            ($parts | Where-Object { $_ -eq '.' -or $_ -eq '..' -or $_.EndsWith(' ') -or $_.EndsWith('.') })) {
            throw "Invalid artwork path in config/artwork.ini for ${name}: $relative"
        }
        $path = Join-Path $PSScriptRoot $relative
        $optionalPlaceholder = $name -cmatch '^Settings(ControlCenter|PrivacySafety|Issues)-(Light|Dark)\.ico$' -and
            $relative -ceq "icons/PLACEHOLDER-$name"
        $optionalIssueArtwork = ($name -ceq 'SettingsIssues-Light.ico' -and $relative -ceq 'icons/Settings-Issues-LightMode.ico') -or
            ($name -ceq 'SettingsIssues-Dark.ico' -and $relative -ceq 'icons/Settings-Issues-DarkMode.ico')
        if (-not ($optionalPlaceholder -or $optionalIssueArtwork) -and -not (Test-Path -LiteralPath $path -PathType Leaf)) {
            $missingArtwork += "${name}: $relative"
        }
    }
    if ($missingArtwork.Count -gt 0) {
        throw ("Missing required release artwork. Edit config/artwork.ini:" + [Environment]::NewLine +
            ($missingArtwork -join [Environment]::NewLine))
    }
    if (-not $artwork.ContainsKey('DesktopUI.ico')) {
        throw 'Missing application icon mapping in config/artwork.ini.'
    }
    $appIcon = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot ([string]$artwork['DesktopUI.ico']))).Path
    $version = [regex]::Match(
        (Get-Content Cargo.toml -Raw),
        '(?m)^version\s*=\s*"([^"]+)"'
    ).Groups[1].Value

    $stablePattern = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$'
    $previewPattern = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-(beta|rc)\.(0|[1-9]\d*)$'
    if (($PreviewPackage -and $version -notmatch $previewPattern) -or
        (-not $PreviewPackage -and $version -notmatch $stablePattern)) {
        throw "Use a stable x.y.z version, or explicitly use -PreviewPackage with x.y.z-beta.N or x.y.z-rc.N."
    }

    if (-not (Test-Path -LiteralPath "installer\DesktopUI.iss" -PathType Leaf)) {
        throw "installer\DesktopUI.iss was not found."
    }

    Write-Step "Locating Inno Setup..."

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

    # Warn (don't block) when the artifacts won't match a clean, tagged commit.
    if (Get-GitOutput status --porcelain) {
        Write-Warning "The working tree has uncommitted changes; these artifacts won't match any commit."
    }
    $tags = @(Get-GitOutput tag --points-at HEAD)
    if ($tags -notcontains "v$version") {
        Write-Warning "HEAD is not tagged v$version. Release builds normally come from the tagged commit."
    }
}

# ── Toolchain ────────────────────────────────────────────────────────────────

Write-Step "Checking Rust target..."

if (Get-Command rustup -ErrorAction SilentlyContinue) {
    $installed = @(& rustup target list --installed)
    if ($installed -notcontains $target) {
        Invoke-Native rustup target add $target
    }
    else {
        Write-Host "Target $target is already installed."
    }
}
else {
    Write-Warning "rustup was not found; assuming the $target target is already installed."
}

if ($Lint) {
    Write-Step "Checking formatting..."
    Invoke-Native cargo fmt --all -- --check

    Write-Step "Running clippy..."
    Invoke-Native cargo clippy --locked --target $target --all-targets
}

if ($SkipTests) {
    Write-Warning "Skipping general tests (-SkipTests)."
    if ($Package) {
        Write-Step "Validating embedded release artwork..."
        Invoke-Native cargo test --locked --target $target required_release_artwork_decodes
    }
}
else {
    Write-Step "Running DesktopUI tests..."
    Invoke-Native cargo test --locked --target $target
}

# ── Build ────────────────────────────────────────────────────────────────────

if ($Run) {
    # A running copy locks the exe and makes the linker fail.
    $running = @(Get-Process DesktopUI -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
    if ($running.Count -gt 0) {
        Write-Host "Requesting clean shutdown so DesktopUI can be rebuilt..." -ForegroundColor Yellow
        $maintenance = Start-Process -FilePath $exe -ArgumentList '--prepare-maintenance' -Wait -PassThru -WindowStyle Hidden
        if ($maintenance.ExitCode -ne 0 -or @(Get-Process DesktopUI -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }).Count -gt 0) {
            throw "DesktopUI could not shut down safely. Quit it from the dock menu, ensure the Windows taskbar is restored, and retry."
        }
    }
}

$bins = @('DesktopUI')
if ($Package) {
    $bins += @('downloader', 'web_installer', 'setup')
}

Write-Step "Building $($bins -join ', ')..."

$cargoArgs = @('build', '--locked', '--release', '--target', $target)
foreach ($bin in $bins) {
    $cargoArgs += @('--bin', $bin)
}
Invoke-Native cargo @cargoArgs

foreach ($bin in $bins) {
    $built = Join-Path $PSScriptRoot "target\$target\release\$bin.exe"
    if (-not (Test-Path -LiteralPath $built -PathType Leaf)) {
        throw "$bin.exe was not found after the build."
    }
}

Write-Host "Built: $exe" -ForegroundColor Green

# Optional signing with an existing current-user code-signing certificate.
# Never create/import a certificate or request elevated privileges.
$signingCertificate = $null
if ($SigningThumbprint) {
    $thumb = ($SigningThumbprint -replace '\s', '').ToUpperInvariant()
    if ($thumb -notmatch '^[0-9A-F]{40}$') { throw "Invalid signing certificate thumbprint." }
    $signingCertificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$thumb" -ErrorAction Stop
    if (-not $signingCertificate.HasPrivateKey) { throw "Signing certificate has no private key." }
}
function Set-DesktopUIFileSignature([string]$Path) {
    if ($null -eq $signingCertificate) { return }
    $signature = Set-AuthenticodeSignature -LiteralPath $Path -Certificate $signingCertificate -HashAlgorithm SHA256
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $signingCertificate.Thumbprint) {
        throw "Signing failed for $Path ($($signature.Status))."
    }
}
Set-DesktopUIFileSignature $exe
if ($Package) {
    Set-DesktopUIFileSignature (Join-Path $PSScriptRoot "target\$target\release\downloader.exe")
    Set-DesktopUIFileSignature (Join-Path $PSScriptRoot "target\$target\release\web_installer.exe")
}

# ── Package release files ────────────────────────────────────────────────────

if ($Package) {
    Write-Step "Packaging DesktopUI v$version"

    $dist = New-Item `
        -ItemType Directory `
        -Path (Join-Path $PSScriptRoot "dist") `
        -Force

    $setup = Join-Path $dist.FullName "DesktopUI-Setup-$version.exe"
    $downloader = Join-Path $dist.FullName "DesktopUI-Downloader.exe"
    $web_installer = Join-Path $dist.FullName "DesktopUI-Web-Installer.exe"
    $portable = Join-Path $dist.FullName "DesktopUI-v$version-$target.zip"
    $checksums = Join-Path $dist.FullName "SHA256SUMS.txt"

    # Remove stale output files
    foreach ($file in @($setup, $downloader, $web_installer, $portable, $checksums)) {
        if (Test-Path -LiteralPath $file) {
            Remove-Item -LiteralPath $file -Force
        }
    }

    # Compile Inno Setup installation engine
    Write-Step "Compiling installation engine..."

    $sourceExeSha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    & $iscc `
        "/DAppVersion=$version" `
        "/DSourceExe=$exe" `
        "/DAppIcon=$appIcon" `
        "/DSourceExeSHA256=$sourceExeSha256" `
        "/DRepo=$Repo" `
        "installer\DesktopUI.iss"

    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $setup)) {
        throw "Installer compilation failed."
    }

    # Embed installation engine into custom Rust installer
    Write-Host "Creating custom graphical installer..." -ForegroundColor Cyan

    # Sign the embedded Inno engine before wrapping it. Do not sign the
    # outer wrapper: Authenticode appends data after its final CDSETUP1 marker.
    Set-DesktopUIFileSignature $setup
    if ($null -ne $signingCertificate) {
        Write-Host "Outer graphical setup remains unsigned to preserve its payload marker." -ForegroundColor Yellow
    }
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

    # Self-check: the installer must end with <engine length><marker>.
    $reader = [IO.File]::OpenRead($setup)
    try {
        $tail = New-Object byte[] 16
        $null = $reader.Seek(-16, [IO.SeekOrigin]::End)
        $null = $reader.Read($tail, 0, 16)
    }
    finally {
        $reader.Dispose()
    }

    $tailLength = [BitConverter]::ToUInt64($tail, 0)
    $tailMarker = [Text.Encoding]::ASCII.GetString($tail, 8, 8)

    if ($tailMarker -ne "CDSETUP1" -or $tailLength -ne [UInt64]$engine.Length) {
        throw "The custom installer's embedded engine could not be verified."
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
        -CompressionLevel Fastest `
        -Force

    # Generate SHA256 checksums (LF line endings, so `sha256sum -c` works anywhere)
    Write-Host "Generating SHA256 checksums..." -ForegroundColor Cyan

    $lines = foreach ($artifact in @($setup, $downloader, $web_installer, $portable)) {
        $hash = (
            Get-FileHash -LiteralPath $artifact -Algorithm SHA256
        ).Hash.ToLowerInvariant()

        "$hash  $([IO.Path]::GetFileName($artifact))"
    }

    [IO.File]::WriteAllText(
        $checksums,
        (($lines -join "`n") + "`n"),
        [Text.Encoding]::ASCII
    )

    # Display completed release
    Write-Host ""
    Write-Host "========================================" -ForegroundColor Green
    Write-Host "    BUILD COMPLETED SUCCESSFULLY" -ForegroundColor Green
    Write-Host "========================================" -ForegroundColor Green
    Write-Host ""
    Write-Host "Version: $version"
    Write-Host "Output: $($dist.FullName)"
    Write-Host ("Time: {0:mm\:ss}" -f $timer.Elapsed)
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
else {
    Write-Host ("Done in {0:mm\:ss}." -f $timer.Elapsed) -ForegroundColor Green
}

# ── Launch DesktopUI if requested ────────────────────────────────────────────

if ($Run) {
    Write-Host "Launching DesktopUI..." -ForegroundColor Cyan
    Start-Process $exe
}