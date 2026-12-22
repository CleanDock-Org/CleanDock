param(
    [Parameter(Mandatory=$true)][string]$Directory,
    [Parameter(Mandatory=$true)][string]$Version,
    [switch]$PreviewPackage
)
$ErrorActionPreference = "Stop"
$stablePattern = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$'
$previewPattern = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-(beta|rc)\.(0|[1-9]\d*)$'
if (($PreviewPackage -and $Version -notmatch $previewPattern) -or
    (-not $PreviewPackage -and $Version -notmatch $stablePattern)) {
    throw "Invalid package version for selected channel."
}
$names = @(
    "DesktopUI-Setup-$Version.exe",
    "DesktopUI-Downloader.exe",
    "DesktopUI-Web-Installer.exe",
    "desktopui-v$Version-x86_64-pc-windows-msvc.zip"
)
$Directory = (Resolve-Path -LiteralPath $Directory).Path
$manifest = Join-Path $Directory "SHA256SUMS.txt"
if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) { throw "Missing checksum manifest." }
$hashes = @{}
foreach ($line in Get-Content -LiteralPath $manifest) {
    if ($line -notmatch '^([a-fA-F0-9]{64})  ([A-Za-z0-9._-]+)$') {
        throw "Invalid checksum line: $line"
    }
    $name = $Matches[2]
    if ($name -cnotin $names -or $hashes.ContainsKey($name)) {
        throw "Unexpected or duplicate asset: $name"
    }
    $hashes[$name] = $Matches[1]
}
if ($hashes.Count -ne $names.Count) { throw "Missing asset checksum(s)." }

function Assert-WindowsPE([string]$Path, [bool]$RequireX64) {
    $stream = [System.IO.File]::OpenRead($Path)
    $reader = [System.IO.BinaryReader]::new($stream)
    try {
        if ($stream.Length -lt 1024 -or $reader.ReadUInt16() -ne 0x5A4D) {
            throw "$Path is not a Windows executable."
        }
        $stream.Position = 0x3C
        $pe = $reader.ReadUInt32()
        if ($pe -lt 64 -or $pe -gt ($stream.Length - 24)) { throw "Invalid PE offset: $Path" }
        $stream.Position = $pe
        if ($reader.ReadUInt32() -ne 0x00004550) { throw "Missing PE signature: $Path" }
        $machine = $reader.ReadUInt16()
        if ($RequireX64 -and $machine -ne 0x8664) { throw "Expected x64 executable: $Path" }
        if (-not $RequireX64 -and $machine -notin @(0x014C,0x8664)) { throw "Unsupported setup executable: $Path" }
    } finally { $reader.Dispose(); $stream.Dispose() }
}
foreach ($name in $names) {
    $path = Join-Path $Directory $name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing $name" }
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ine $hashes[$name]) {
        throw "Checksum mismatch: $name"
    }
    if ($name.EndsWith(".exe")) {
        Assert-WindowsPE $path ($name -eq "DesktopUI-Downloader.exe")
    }
}

# Validate the portable executable and prevent unanticipated extra ZIP entries.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zipPath = Join-Path $Directory $names[3]
$archive = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
$tmp = $null
try {
    if ($archive.Entries.Count -ne 1 -or $archive.Entries[0].FullName -cne "desktopui.exe") {
        throw "Portable ZIP must contain exactly desktopui.exe."
    }
    $tmp = [System.IO.Path]::GetTempFileName()
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($archive.Entries[0], $tmp, $true)
    Assert-WindowsPE $tmp $true
} finally {
    $archive.Dispose()
    if ($tmp) { Remove-Item -LiteralPath $tmp -Force }
}
Write-Host "Verified installer, downloader, portable x64 binary and SHA256SUMS.txt."
