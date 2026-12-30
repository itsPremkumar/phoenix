# Enable rustc's parallel frontend for the CURRENT PowerShell session only.
#
# Dot-source it so the RUSTFLAGS change survives in your shell:
#   . .\powershell\build\Enable-ParallelFrontend.ps1
#   . .\powershell\build\Enable-ParallelFrontend.ps1 -Threads 8
#   . .\powershell\build\Enable-ParallelFrontend.ps1 -Status
#   . .\powershell\build\Enable-ParallelFrontend.ps1 -Disable
#
# This sets/updates RUSTFLAGS with the unstable compiler flag:
#   -Zunstable-options --jobs-frontend=<N>
#
# Notes (official Rust behavior):
# - Nightly-only unstable compiler flag. The repo toolchain is pinned to stable
#   in rust-toolchain.toml, so use `cargo +nightly ...` (or a nightly shell)
#   when testing this option.
# - Not enabled by default by this project. No config file is written.
# - Higher thread counts can increase compiler memory use and may not scale well
#   above ~8 threads. Diagnostic order can be non-deterministic.
# - --jobs-frontend=1 disables the parallel frontend.

[CmdletBinding()]
param(
    [ValidateRange(1, 256)]
    [int]$Threads = 2,

    [switch]$Disable,

    [switch]$Status
)

$ErrorActionPreference = 'Stop'

function Get-PhoenixParallelFrontendState {
    $rustflags = [string]$env:RUSTFLAGS
    $managedThreads = [string]$env:PHOENIX_PARALLEL_FRONTEND_THREADS
    $jobsMatch = [regex]::Match($rustflags, '(?:^|\s)--jobs-frontend=(\d+)(?:\s|$)')
    $hasUnstable = $rustflags -match '(?:^|\s)-Zunstable-options(?:\s|$)'
    $flagThreads = ''
    if ($jobsMatch.Success) {
        $flagThreads = $jobsMatch.Groups[1].Value
    }
    [pscustomobject]@{
        Rustflags            = $rustflags
        ManagedThreads       = $managedThreads
        FlagThreads          = $flagThreads
        HasUnstableOptions   = [bool]$hasUnstable
        Enabled              = [bool]$jobsMatch.Success
    }
}

function Get-PhoenixRustflagsWithoutParallelFrontend {
    param([string]$Value)

    if ([string]::IsNullOrWhiteSpace($Value)) {
        return ''
    }

    $updated = [regex]::Replace($Value, '(?:^|\s)--jobs-frontend=\d+(?=\s|$)', ' ')
    $updated = [regex]::Replace($updated, '(?:^|\s)-Zunstable-options(?=\s|$)', ' ')
    $updated = [regex]::Replace($updated, '\s+', ' ').Trim()
    return $updated
}

function Write-PhoenixParallelFrontendStatus {
    param([Parameter(Mandatory = $true)]$State)

    Write-Host 'Rust parallel frontend (session-only, optional):' -ForegroundColor Cyan
    if ($State.Enabled) {
        Write-Host "  status: enabled (--jobs-frontend=$($State.FlagThreads))" -ForegroundColor Gray
    } else {
        Write-Host '  status: disabled (no managed --jobs-frontend flag in RUSTFLAGS)' -ForegroundColor Gray
    }
    if ($State.ManagedThreads) {
        Write-Host "  managed marker: PHOENIX_PARALLEL_FRONTEND_THREADS=$($State.ManagedThreads)" -ForegroundColor Gray
    } else {
        Write-Host '  managed marker: (not set)' -ForegroundColor Gray
    }
    if ($State.Rustflags) {
        Write-Host "  RUSTFLAGS: $($State.Rustflags)" -ForegroundColor Gray
    } else {
        Write-Host '  RUSTFLAGS: (empty)' -ForegroundColor Gray
    }
}

$state = Get-PhoenixParallelFrontendState

if ($Status) {
    Write-PhoenixParallelFrontendStatus -State $state
    return
}

if ($Disable) {
    $env:RUSTFLAGS = Get-PhoenixRustflagsWithoutParallelFrontend -Value ([string]$env:RUSTFLAGS)
    if (Test-Path Env:PHOENIX_PARALLEL_FRONTEND_THREADS) {
        Remove-Item Env:PHOENIX_PARALLEL_FRONTEND_THREADS
    }
    if ([string]::IsNullOrWhiteSpace($env:RUSTFLAGS) -and (Test-Path Env:RUSTFLAGS)) {
        Remove-Item Env:RUSTFLAGS
    }
    Write-Host 'Parallel frontend flags removed for THIS PowerShell process only.' -ForegroundColor Cyan
    Write-Host 'RUSTFLAGS was cleaned of managed --jobs-frontend/-Zunstable-options flags.' -ForegroundColor Gray
    return
}

$rustup = Get-Command rustup -ErrorAction SilentlyContinue
if (-not $rustup) {
    Write-Host 'rustup is not installed; parallel frontend setup can still set RUSTFLAGS, but nightly cargo is required to use it.' -ForegroundColor Yellow
} else {
    $toolchains = & $rustup.Source toolchain list 2>$null
    $nightly = $toolchains | Where-Object { $_ -match '^nightly' } | Select-Object -First 1
    if (-not $nightly) {
        Write-Host 'No nightly toolchain is installed. Install nightly to use this unstable flag:' -ForegroundColor Yellow
        Write-Host '  rustup toolchain install nightly'
    }
}

$clean = Get-PhoenixRustflagsWithoutParallelFrontend -Value ([string]$env:RUSTFLAGS)
$managed = "-Zunstable-options --jobs-frontend=$Threads"
if ([string]::IsNullOrWhiteSpace($clean)) {
    $env:RUSTFLAGS = $managed
} else {
    $env:RUSTFLAGS = "$clean $managed"
}
$env:PHOENIX_PARALLEL_FRONTEND_THREADS = [string]$Threads

Write-Host "Parallel frontend enabled for THIS PowerShell process only (jobs-frontend=$Threads)." -ForegroundColor Cyan
Write-Host "RUSTFLAGS=$env:RUSTFLAGS" -ForegroundColor Gray
Write-Host ''
Write-Host 'Run with nightly (project toolchain is pinned to stable by default):' -ForegroundColor Gray
Write-Host "  cargo +nightly check -p phoenix-cli"
Write-Host "  cargo +nightly test -p phoenix-cli --lib"
Write-Host ''
Write-Host 'Tips:' -ForegroundColor Gray
Write-Host '  - Start with 2-4 threads; scaling often tapers above ~8 threads.'
Write-Host '  - Higher values can increase compiler memory use.'
Write-Host '  - Diagnostic order may be non-deterministic with parallel frontend.'
Write-Host '  - Use -Disable (or --jobs-frontend=1) for deterministic comparison/debugging.'
Write-Host '  - For timings, use a separate short target dir (set CARGO_TARGET_DIR to a short path without spaces).'
