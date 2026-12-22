# Builds a Beeline release: dist\Beeline-Setup-<version>.exe (the installer, with
# Beeline inside) and dist\SHA256SUMS.txt.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#
# Needs only the Rust toolchain from the README. Nothing is signed (see
# docs/decisions.md, ADR-009): Windows SmartScreen warns on first start.

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw 'No version in Cargo.toml' }

Write-Host "Building Beeline $version"
cargo build --release -p beeline
if ($LASTEXITCODE -ne 0) { throw 'cargo build (beeline) failed' }

$payload = Join-Path $root 'target\release\beeline.exe'
$env:BEELINE_PAYLOAD = $payload
try {
    cargo build --release -p beeline-setup
    if ($LASTEXITCODE -ne 0) { throw 'cargo build (beeline-setup) failed' }
} finally {
    Remove-Item Env:\BEELINE_PAYLOAD
}

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$setup = Join-Path $dist "Beeline-Setup-$version.exe"
Copy-Item (Join-Path $root 'target\release\beeline-setup.exe') $setup -Force

$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $(Split-Path -Leaf $setup)" | Out-File (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii

$size = [math]::Round((Get-Item $setup).Length / 1MB, 1)
Write-Host "dist\$(Split-Path -Leaf $setup)  $size MB"
Write-Host "sha256 $hash"
