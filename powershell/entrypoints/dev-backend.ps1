<#
.SYNOPSIS
    Watch Rust backend files and automatically check, test, or restart `phoenix serve`.

.DESCRIPTION
    Provides a Vite-like watch loop for the Rust backend on Windows without
    requiring external tools (uses `cargo-watch` if installed, otherwise uses
    a built-in .NET FileSystemWatcher with debounce).

    Respects the repository's low-RAM Windows build settings (`--offline -j 1`,
    a short space-free target directory, and no rustc wrapper).

    This uses the DEV profile (target/debug/phoenix.exe), not release: no LTO,
    opt-level 0 for workspace crates, opt-level 1 for dependencies, incremental
    compilation on. The first run still compiles the dependency graph, but each
    later one-file change recompiles only that crate. Use `phoenix doctor` and
    `phoenix serve` from this binary during development; ship with --release.

    Modes:
      check  (default)  cargo check only - fastest feedback, no codegen/link
      test              cargo test for the selected crate
      serve             rebuild phoenix.exe, restart `serve` on the given port

.PARAMETER Mode
    `check` (default, fastest — skips codegen/linking), `test`, or `serve`
    (rebuilds `phoenix.exe` and restarts `phoenix serve` on the configured
    Phoenix port).

.PARAMETER Crate
    Cargo package to check/test (defaults to `phoenix-api`; `serve` always builds `phoenix-cli`).

.PARAMETER TestFilter
    Optional test name filter when `-Mode test` is selected.

.PARAMETER Port
    Backend port to restart when `-Mode serve` is selected (default: the Phoenix
    port from config/endpoints.json).

.PARAMETER DebounceMs
    Milliseconds to wait after the last file save before running (default: 600).

.EXAMPLE
    ./powershell/entrypoints/dev-backend.ps1
    ./powershell/entrypoints/dev-backend.ps1 -Mode test -Crate phoenix-api -TestFilter command_handlers
    ./powershell/entrypoints/dev-backend.ps1 -Mode serve
#>
[CmdletBinding()]
param(
    [ValidateSet("check", "test", "serve")]
    [string]$Mode = "check",
    [string]$Crate = "phoenix-api",
    [string]$TestFilter = "",
    [int]$Port = 0,
    [int]$DebounceMs = 600
)

$ErrorActionPreference = "Stop"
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
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Console.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Build.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Process.ps1')
$tmpDir = Join-Path $repoRoot ".tmp"
[System.IO.Directory]::CreateDirectory($tmpDir) | Out-Null

$env:TEMP = $tmpDir
$env:TMP = $tmpDir

# An unspecified port comes from the shared endpoint configuration.
if (-not $PSBoundParameters.ContainsKey('Port') -or $Port -le 0) {
    $Port = $script:PhoenixPort
}

# Cargo passes every --extern / -L path to rustc on one command line and Windows
# caps that at 32,767 characters; a target directory inside a checkout whose
# path has spaces can fail with "filename or extension is too long (os error
# 206)". Use the short, space-free directory supplied by PHOENIX_TARGET_DIR (or
# its TEMP-based default) so builds do not depend on the checkout location.
$env:CARGO_TARGET_DIR = $script:TargetDir
[System.IO.Directory]::CreateDirectory($env:CARGO_TARGET_DIR) | Out-Null
Write-Host "Dev target directory: $env:CARGO_TARGET_DIR" -ForegroundColor DarkGray

# sccache is deliberately not used: its own dep-info re-spawn overflows the
# Windows command line on the hub crates, and it dies under this machine's
# memory pressure, after which cargo recompiles locally anyway.
Disable-PhoenixSccache

# Write-DevStep (timestamped) comes from powershell/shared/Phoenix.Console.ps1;
# Stop-BackendOnPort comes from powershell/shared/Phoenix.Process.ps1.

$script:serveProc = $null

function Invoke-BackendCycle {
    Push-Location $repoRoot
    try {
        switch ($Mode) {
            "check" {
                # --keep-going collects every error in one pass (fewer
                # fix/recheck cycles on this slow-building machine).
                Write-DevStep "cargo check -p $Crate --offline -j 1 --keep-going"
                & cargo check -p $Crate --offline -j 1 --keep-going
            }
            "test" {
                if ([string]::IsNullOrWhiteSpace($TestFilter)) {
                    Write-DevStep "cargo test -p $Crate --offline -j 1"
                    & cargo test -p $Crate --offline -j 1
                } else {
                    Write-DevStep "cargo test -p $Crate $TestFilter --offline -j 1"
                    & cargo test -p $Crate $TestFilter --offline -j 1
                }
            }
            "serve" {
                Write-DevStep "Building phoenix.exe (cargo build -p phoenix-cli --bin phoenix --offline -j 1)"
                & cargo build -p phoenix-cli --bin phoenix --offline -j 1
                if ($LASTEXITCODE -ne 0) {
                    Write-Host "Build failed (exit $LASTEXITCODE); keeping previous server state." -ForegroundColor Red
                    return
                }
                if ($script:serveProc -and -not $script:serveProc.HasExited) {
                    Stop-Process -Id $script:serveProc.Id -Force -ErrorAction SilentlyContinue
                }
                Stop-BackendOnPort -listenPort $Port
                $exe = Join-Path $env:CARGO_TARGET_DIR "debug/phoenix.exe"
                Write-DevStep "Starting $exe serve"

                # Start-Process leaves the server inside this script's process
                # tree, so a harness/session restart kills it. Launch through
                # WMI instead: the parent becomes WmiPrvSE.exe and the server
                # survives. Track it by the port rather than by a PID we no
                # longer own.
                $outLog = Join-Path $tmpDir "phoenix-serve.out.log"
                $errLog = Join-Path $tmpDir "phoenix-serve.err.log"
                $launch = 'cmd.exe /c cd /d "{0}" && "{1}" serve > "{2}" 2> "{3}"' -f `
                    $repoRoot, $exe, $outLog, $errLog
                $result = Start-DetachedViaWmi -CommandLine $launch -WorkingDirectory $repoRoot
                Write-DevStep "Backend restarted (WMI PID $($result.ProcessId)) on port $Port"
                $script:serveProc = $null
            }
        }
    } finally {
        Pop-Location
    }
}

# If cargo-watch is installed and mode is check/test, delegate directly.
if ($Mode -ne "serve" -and (Get-Command cargo-watch -ErrorAction SilentlyContinue)) {
    $cmd = if ($Mode -eq "check") {
        "check -p $Crate --offline -j 1"
    } elseif ([string]::IsNullOrWhiteSpace($TestFilter)) {
        "test -p $Crate --offline -j 1"
    } else {
        "test -p $Crate $TestFilter --offline -j 1"
    }
    Write-DevStep "Using cargo-watch: $cmd"
    Push-Location $repoRoot
    try {
        & cargo watch -w crates -x $cmd
    } finally {
        Pop-Location
    }
    exit $LASTEXITCODE
}

Write-DevStep "Watching crates/ for .rs / Cargo.toml changes (Mode=$Mode, Crate=$Crate). Press Ctrl+C to stop."
Invoke-BackendCycle

$watcher = New-Object System.IO.FileSystemWatcher
$watcher.Path = Join-Path $repoRoot "crates"
$watcher.IncludeSubdirectories = $true
$watcher.NotifyFilter = [System.IO.NotifyFilters]::LastWrite -bor [System.IO.NotifyFilters]::FileName
$watcher.EnableRaisingEvents = $true

$pending = $false
$lastChange = Get-Date

$onChange = {
    param($sender, $e)
    if ($e.FullPath -match '\.(rs|toml)$') {
        $script:pending = $true
        $script:lastChange = Get-Date
    }
}

$handlers = @(
    (Register-ObjectEvent -InputObject $watcher -EventName Changed -Action $onChange),
    (Register-ObjectEvent -InputObject $watcher -EventName Created -Action $onChange),
    (Register-ObjectEvent -InputObject $watcher -EventName Renamed -Action $onChange)
)

try {
    while ($true) {
        Start-Sleep -Milliseconds 150
        if ($script:pending -and (((Get-Date) - $script:lastChange).TotalMilliseconds -ge $DebounceMs)) {
            $script:pending = $false
            Invoke-BackendCycle
        }
    }
} finally {
    $watcher.EnableRaisingEvents = $false
    foreach ($h in $handlers) { Unregister-Event -SubscriptionId $h.Id -ErrorAction SilentlyContinue }
    $watcher.Dispose()
    if ($script:serveProc -and -not $script:serveProc.HasExited) {
        Stop-Process -Id $script:serveProc.Id -Force -ErrorAction SilentlyContinue
    }
}
