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
# This script lives in powershell/entrypoints/, two levels below the repo
# root. Walk up until Cargo.toml is found so the repository root, scripts/,
# and powershell/entrypoints/ all resolve to the same root.
$repoRoot = $PSScriptRoot
while (-not (Test-Path -LiteralPath (Join-Path $repoRoot "Cargo.toml"))) {
    $parent = Split-Path -Parent $repoRoot
    if ([string]::IsNullOrWhiteSpace($parent) -or $parent -eq $repoRoot) { break }
    $repoRoot = $parent
}
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Frontend.ps1')
Set-Location $repoRoot

Write-Host "=== Packaging Phoenix Windows Desktop App ===" -ForegroundColor Cyan

# The product version lives in config/versions.json only; fail before a long
# build when a derived manifest was edited by hand or left stale.
Write-Host "`n0. Verifying the product version is single-sourced..." -ForegroundColor Yellow
node (Join-Path $repoRoot 'scripts/version/sync-version.mjs') --check
if ($LASTEXITCODE -ne 0) { throw "product version drift (exit code $LASTEXITCODE); run node scripts/version/sync-version.mjs" }

$tmpDir = Join-Path $repoRoot ".tmp"
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
$env:TEMP = $tmpDir
$env:TMP = $tmpDir
# The build target comes from the shared configuration (PHOENIX_TARGET_DIR or
# its TEMP-based default), so the staging path below always matches the build.
$env:CARGO_TARGET_DIR = $script:TargetDir
# Reuse the configured compiler cache only after an actual rustc probe. A live
# sccache stats endpoint alone does not prove that the server can launch rustc.
$useSccache = $false
if (Get-Command sccache -ErrorAction SilentlyContinue) {
    & sccache --show-stats *> $null
    if ($LASTEXITCODE -ne 0) {
        & sccache --start-server
    }
    if ($LASTEXITCODE -eq 0) {
        $probeDir = Join-Path $tmpDir "sccache-probe"
        $probeProject = Join-Path $probeDir "project"
        New-Item -ItemType Directory -Force -Path (Join-Path $probeProject "src") | Out-Null
        Set-Content -Path (Join-Path $probeProject "Cargo.toml") -Encoding utf8 -Value "[package]`nname = 'phoenix-sccache-probe'`nversion = '0.0.0'`nedition = '2021'`n`n[workspace]`n"
        Set-Content -Path (Join-Path $probeProject "src\lib.rs") -Encoding utf8 -Value "pub fn cache_probe() -> bool { true }`n"
        $savedTargetDir = $env:CARGO_TARGET_DIR
        $env:CARGO_TARGET_DIR = Join-Path $probeDir "target"
        $env:RUSTC_WRAPPER = (Get-Command sccache).Source
        $probeManifest = Join-Path $probeProject "Cargo.toml"
        cargo clean --manifest-path $probeManifest *> $null
        $probeExitCode = $LASTEXITCODE
        if ($probeExitCode -eq 0) {
            cargo build --lib --manifest-path $probeManifest --offline -j 1 *> $null
            $probeExitCode = $LASTEXITCODE
        }
        $useSccache = $probeExitCode -eq 0
        $env:CARGO_TARGET_DIR = $savedTargetDir
        if (-not $useSccache) {
            Remove-Item Env:RUSTC_WRAPPER -ErrorAction SilentlyContinue
            Write-Warning "sccache could not compile a probe; using Cargo directly for the release build."
        }
    } else {
        Write-Warning "sccache server could not start; using Cargo directly for the release build."
    }
}

Write-Host "`n1. Building frontend (frontend/dist)..." -ForegroundColor Yellow
Invoke-PhoenixFrontendBuild -LockfileMismatchMessage "bun install failed" -BuildFailedMessage "bun build failed"

Write-Host "`n2. Building Phoenix backend (remote SurrealDB client)..." -ForegroundColor Yellow
$backendBuildLog = Join-Path $tmpDir "phoenix-backend-release-build.log"
if ($useSccache) {
    cargo build --release --locked -p phoenix-cli --bin phoenix -j 1 2>&1 | Tee-Object -FilePath $backendBuildLog
    $backendBuildExitCode = $LASTEXITCODE
    if ($backendBuildExitCode -ne 0 -and (Select-String -Path $backendBuildLog -Pattern 'sccache:.*failed to spawn|failed to spawn.*rustc' -Quiet)) {
        Write-Warning "sccache failed while launching rustc; retrying the backend build directly with Cargo."
        Remove-Item Env:RUSTC_WRAPPER -ErrorAction SilentlyContinue
        cargo --config 'build.rustc-wrapper=""' build --release --locked -p phoenix-cli --bin phoenix -j 1
        $backendBuildExitCode = $LASTEXITCODE
    }
} else {
    Remove-Item Env:RUSTC_WRAPPER -ErrorAction SilentlyContinue
    cargo --config 'build.rustc-wrapper=""' build --release --locked -p phoenix-cli --bin phoenix -j 1
    $backendBuildExitCode = $LASTEXITCODE
}
if ($backendBuildExitCode -ne 0) { throw "cargo build failed (exit code $backendBuildExitCode)" }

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
