param([switch]$Run)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$target = "x86_64-pc-windows-msvc"
rustup target add $target
if ($LASTEXITCODE -ne 0) { throw "Rust target installation failed" }
cargo test --locked --target $target
if ($LASTEXITCODE -ne 0) { throw "Tests failed" }
cargo build --locked --release --bin cleandock --target $target
if ($LASTEXITCODE -ne 0) { throw "Build failed" }
$exe = Join-Path $PSScriptRoot "target\$target\release\cleandock.exe"
Write-Host "Built $exe"
if ($Run) { Start-Process $exe }
