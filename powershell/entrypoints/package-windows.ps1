<#
.SYNOPSIS
    Build the full Phoenix Windows Desktop App installer (.exe + .msi)
.DESCRIPTION
    1. Builds frontend/dist
    2. Builds phoenix.exe (release, remote-only SurrealDB client)
    3. Stages phoenix.exe as Tauri externalBin sidecar
    4. Runs `bun run tauri:build` in frontend to output native Windows installers
#>

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Frontend.ps1')
Push-Location -LiteralPath $script:RepoRoot
try {

Write-Host "=== Packaging Phoenix Windows Desktop App ===" -ForegroundColor Cyan

# The product version lives in config/versions.json only; fail before a long
# build when a derived manifest was edited by hand or left stale.
Write-Host "`n0. Verifying the product version is single-sourced..." -ForegroundColor Yellow
node (Join-Path $repoRoot 'scripts/version/sync-version.mjs') --check
if ($LASTEXITCODE -ne 0) { throw "product version drift (exit code $LASTEXITCODE); run node scripts/version/sync-version.mjs" }

$env:CARGO_TARGET_DIR = Resolve-PhoenixBuildTargetDir
$env:CARGO_BUILD_JOBS = 1

Write-Host "`n1. Building frontend (frontend/dist)..." -ForegroundColor Yellow
Invoke-PhoenixFrontendBuild -LockfileMismatchMessage "bun install failed" -BuildFailedMessage "bun build failed"

Write-Host "`n2. Building Phoenix backend (remote SurrealDB client)..." -ForegroundColor Yellow
Invoke-PhoenixCliBuild -Release

Write-Host "`n3. Staging sidecar binary for Tauri..." -ForegroundColor Yellow
$sidecarDir = Join-Path $repoRoot "frontend\src-tauri\bin"
New-Item -ItemType Directory -Force -Path $sidecarDir | Out-Null
$builtExe = Join-Path $env:CARGO_TARGET_DIR "release\phoenix.exe"
$sidecarExe = Join-Path $sidecarDir "phoenix-x86_64-pc-windows-msvc.exe"
Copy-Item -Path $builtExe -Destination $sidecarExe -Force

Write-Host "`n4. Building Windows Desktop Installer (.exe + .msi)..." -ForegroundColor Yellow
Push-Location frontend
try {
    bun run tauri:build
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
} finally { Pop-Location }

$bundleDir = Join-Path $env:CARGO_TARGET_DIR "release\bundle"
Write-Host "`n=== Windows App Build Complete! ===" -ForegroundColor Green
Write-Host "Installers located under: $bundleDir"
} finally { Pop-Location }
