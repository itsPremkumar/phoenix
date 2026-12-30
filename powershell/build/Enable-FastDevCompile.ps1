# Optional session-only setup for faster Rust dev/test compilation (nightly).
#
# Dot-source it so environment changes survive in your shell:
#   . .\powershell\build\Enable-FastDevCompile.ps1
#   . .\powershell\build\Enable-FastDevCompile.ps1 -Threads 4
#   . .\powershell\build\Enable-FastDevCompile.ps1 -Status
#   . .\powershell\build\Enable-FastDevCompile.ps1 -Disable
#
# This enables (by default, when dot-sourced with no -Disable/-Status):
# - rustc parallel frontend via RUSTFLAGS (--jobs-frontend=N, nightly unstable)
# - Cranelift dev-profile codegen backend via CARGO_PROFILE_DEV_CODEGEN_BACKEND
#
# It does NOT write project config files and does NOT change production builds.
# The repo toolchain is pinned to stable; run compile commands with `cargo +nightly`.

[CmdletBinding()]
param(
    [ValidateRange(1, 256)]
    [int]$Threads = 2,

    [switch]$Disable,

    [switch]$Status,

    [switch]$SkipCranelift
)

$ErrorActionPreference = 'Stop'

$parallelScript = Join-Path $PSScriptRoot 'Enable-ParallelFrontend.ps1'
$craneliftScript = Join-Path $PSScriptRoot 'Enable-Cranelift.ps1'

if (-not (Test-Path -LiteralPath $parallelScript)) {
    throw "Missing script: $parallelScript"
}
if (-not (Test-Path -LiteralPath $craneliftScript)) {
    throw "Missing script: $craneliftScript"
}

if ($Status) {
    . $parallelScript -Status
    Write-Host ''
    . $craneliftScript -Status
    return
}

if ($Disable) {
    . $parallelScript -Disable
    Write-Host ''
    . $craneliftScript -Disable
    return
}

. $parallelScript -Threads $Threads
Write-Host ''
if ($SkipCranelift) {
    Write-Host 'Cranelift step skipped (-SkipCranelift).' -ForegroundColor Yellow
} else {
    . $craneliftScript
}
Write-Host ''
Write-Host 'Fast dev compile setup complete (session-only).' -ForegroundColor Cyan
Write-Host 'Suggested command (nightly):' -ForegroundColor Gray
Write-Host '  cargo +nightly check -p phoenix-cli' -ForegroundColor Gray
