<#
.SYNOPSIS
    Watch Rust backend files and automatically check, test, or restart `phoenix serve`.

.DESCRIPTION
    Provides a Vite-like watch loop for the Rust backend on Windows without
    requiring external tools (uses `cargo-watch` if installed, otherwise uses
    a built-in .NET FileSystemWatcher with debounce).

    Respects the repository's low-RAM Windows build settings (`--offline -j 1`,
    `.tmp` for TEMP/TMP, shared `target/` directory, and `sccache`).

.PARAMETER Mode
    `check` (default, fastest — skips codegen/linking), `test`, or `serve`
    (rebuilds `phoenix.exe` and restarts `phoenix serve` on port 8181).

.PARAMETER Crate
    Cargo package to check/test (defaults to `phoenix-api`; `serve` always builds `phoenix-cli`).

.PARAMETER TestFilter
    Optional test name filter when `-Mode test` is selected.

.PARAMETER Port
    Backend port to restart when `-Mode serve` is selected (default: 8181).

.PARAMETER DebounceMs
    Milliseconds to wait after the last file save before running (default: 600).

.EXAMPLE
    ./scripts/dev-backend.ps1
    ./scripts/dev-backend.ps1 -Mode test -Crate phoenix-api -TestFilter command_handlers
    ./scripts/dev-backend.ps1 -Mode serve
#>
[CmdletBinding()]
param(
    [ValidateSet("check", "test", "serve")]
    [string]$Mode = "check",
    [string]$Crate = "phoenix-api",
    [string]$TestFilter = "",
    [int]$Port = 8181,
    [int]$DebounceMs = 600
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$tmpDir = Join-Path $repoRoot ".tmp"
[System.IO.Directory]::CreateDirectory($tmpDir) | Out-Null

$env:TEMP = $tmpDir
$env:TMP = $tmpDir
$env:CARGO_TARGET_DIR = Join-Path $repoRoot "target"

function Write-Step([string]$message) {
    $ts = (Get-Date).ToString("HH:mm:ss")
    Write-Host "[$ts] ==> $message" -ForegroundColor Cyan
}

function Stop-BackendOnPort([int]$listenPort) {
    $conns = Get-NetTCPConnection -State Listen -LocalPort $listenPort -ErrorAction SilentlyContinue
    foreach ($conn in $conns) {
        if ($conn.OwningProcess -gt 0) {
            Write-Step "Stopping existing backend (PID $($conn.OwningProcess)) on port $listenPort"
            Stop-Process -Id $conn.OwningProcess -Force -ErrorAction SilentlyContinue
        }
    }
}

$script:serveProc = $null

function Invoke-BackendCycle {
    Push-Location $repoRoot
    try {
        switch ($Mode) {
            "check" {
                Write-Step "cargo check -p $Crate --offline -j 1"
                & cargo check -p $Crate --offline -j 1
            }
            "test" {
                if ([string]::IsNullOrWhiteSpace($TestFilter)) {
                    Write-Step "cargo test -p $Crate --offline -j 1"
                    & cargo test -p $Crate --offline -j 1
                } else {
                    Write-Step "cargo test -p $Crate $TestFilter --offline -j 1"
                    & cargo test -p $Crate $TestFilter --offline -j 1
                }
            }
            "serve" {
                Write-Step "Building phoenix.exe (cargo build -p phoenix-cli --bin phoenix --offline -j 1)"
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
                Write-Step "Starting $exe serve"
                $script:serveProc = Start-Process -FilePath $exe `
                    -ArgumentList @("serve") `
                    -WorkingDirectory $repoRoot `
                    -PassThru `
                    -WindowStyle Hidden `
                    -RedirectStandardOutput (Join-Path $tmpDir "phoenix-serve.out.log") `
                    -RedirectStandardError (Join-Path $tmpDir "phoenix-serve.err.log")
                Write-Step "Backend restarted (PID $($script:serveProc.Id)) on port $Port"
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
    Write-Step "Using cargo-watch: $cmd"
    Push-Location $repoRoot
    try {
        & cargo watch -w crates -x $cmd
    } finally {
        Pop-Location
    }
    exit $LASTEXITCODE
}

Write-Step "Watching crates/ for .rs / Cargo.toml changes (Mode=$Mode, Crate=$Crate). Press Ctrl+C to stop."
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
