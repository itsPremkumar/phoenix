<#
.SYNOPSIS
    Build the full Phoenix Windows Desktop App installer (.exe + .msi)
.DESCRIPTION
    1. Builds frontend/dist
    2. Builds phoenix.exe (release, --features embedded-db)
    3. Stages phoenix.exe as Tauri externalBin sidecar
    4. Runs `pnpm --dir frontend tauri build` to output native Windows installers
#>

$ErrorActionPreference = 'Stop'
$repoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $repoRoot

Write-Host "=== Packaging Phoenix Windows Desktop App ===" -ForegroundColor Cyan

$tmpDir = Join-Path $repoRoot ".tmp"
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
$env:TEMP = $tmpDir
$env:TMP = $tmpDir
$env:CARGO_TARGET_DIR = Join-Path $repoRoot "target"
# Reuse the configured compiler cache on Windows, starting it only when needed.
if (Get-Command sccache -ErrorAction SilentlyContinue) {
    & sccache --show-stats *> $null
    if ($LASTEXITCODE -ne 0) {
        & sccache --start-server
        if ($LASTEXITCODE -ne 0) { throw "sccache could not be started" }
    }
    $env:RUSTC_WRAPPER = (Get-Command sccache).Source
}

Write-Host "`n1. Building frontend (frontend/dist)..." -ForegroundColor Yellow
pnpm --dir frontend install --frozen-lockfile
if ($LASTEXITCODE -ne 0) { throw "pnpm install failed" }
pnpm --dir frontend build
if ($LASTEXITCODE -ne 0) { throw "pnpm build failed" }

Write-Host "`n2. Building Phoenix backend (embedded SurrealDB)..." -ForegroundColor Yellow
cargo build --release --locked -p phoenix-cli --bin phoenix --features embedded-db -j 1
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

Write-Host "`n3. Staging sidecar binary for Tauri..." -ForegroundColor Yellow
$sidecarDir = Join-Path $repoRoot "frontend\src-tauri\bin"
New-Item -ItemType Directory -Force -Path $sidecarDir | Out-Null
$builtExe = Join-Path $repoRoot "target\release\phoenix.exe"
$sidecarExe = Join-Path $sidecarDir "phoenix-x86_64-pc-windows-msvc.exe"
Copy-Item -Path $builtExe -Destination $sidecarExe -Force

Write-Host "`n4. Building Windows Desktop Installer (.exe + .msi)..." -ForegroundColor Yellow
pnpm --dir frontend exec tauri build
if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }

$bundleDir = Join-Path $env:CARGO_TARGET_DIR "release\bundle"
Write-Host "`n=== Windows App Build Complete! ===" -ForegroundColor Green
Write-Host "Installers located under: $bundleDir"
