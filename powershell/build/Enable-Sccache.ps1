# Enable sccache for the CURRENT PowerShell session only.
#
# Dot-source it so RUSTC_WRAPPER survives in your shell:
#   . .\powershell\build\Enable-Sccache.ps1
#   . .\powershell\build\Enable-Sccache.ps1 -CacheSize 20G
#
# Disable again with:
#   Remove-Item Env:RUSTC_WRAPPER
#
# This script never writes machine-wide or user-wide environment variables.
#
# Cache directory (sccache 0.19 default on Windows):
#   %LOCALAPPDATA%\Mozilla\sccache\cache
# Override it with $env:SCCACHE_DIR before running; cap it with
# $env:SCCACHE_CACHE_SIZE (or -CacheSize). The actual location and current
# hit rate are printed by `sccache --show-stats` below.
#
# Known risk on this workspace: sccache can re-spawn rustc with a dep-info
# command line that exceeds the Windows 32,767-character limit (os error 206),
# and its server can shut down under memory pressure. See
# docs/BUILD_SPEED_MASTER_PLAN.md section 7 before making it the default.

[CmdletBinding()]
param(
    # Optional SCCACHE_CACHE_SIZE for this session, e.g. '20G'.
    [string]$CacheSize = ''
)

$ErrorActionPreference = 'Stop'

$sccache = Get-Command sccache -ErrorAction SilentlyContinue
if (-not $sccache) {
    Write-Host 'sccache is not installed; nothing was enabled.' -ForegroundColor Yellow
    Write-Host 'Install it, then dot-source this script again:'
    Write-Host '  cargo install sccache --locked'
    Write-Host '  # or: winget install Mozilla.sccache'
    return
}

$env:RUSTC_WRAPPER = $sccache.Source
if ($CacheSize) {
    $env:SCCACHE_CACHE_SIZE = $CacheSize
}

$cacheDir = if ($env:SCCACHE_DIR) { $env:SCCACHE_DIR } else { Join-Path $env:LOCALAPPDATA 'Mozilla\sccache\cache' }

Write-Host "sccache: $($sccache.Source)" -ForegroundColor Cyan
Write-Host 'RUSTC_WRAPPER is set for THIS PowerShell process only (no machine-wide change).' -ForegroundColor Gray
Write-Host "cache dir: $cacheDir" -ForegroundColor Gray
if ($CacheSize) {
    Write-Host "cache size cap: $CacheSize" -ForegroundColor Gray
}
Write-Host ''

& $sccache.Source --show-stats
