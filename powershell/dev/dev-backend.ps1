<#
.SYNOPSIS
    Watch the Rust sources, rebuild the Phoenix backend and restart the dev gateway it owns.

.DESCRIPTION
    The gateway serves a compiled binary, so an edited backend is invisible until
    it is rebuilt and restarted. This loop watches crates/, Cargo.toml and
    Cargo.lock, rebuilds `phoenix-cli` on change and restarts ONLY the gateway
    process it started itself (tracked by PID). It never touches another Phoenix
    instance: it binds its own port (default 8281) while the supervised service
    keeps 8181.

    Pair it with `./powershell/dev/dev-web.ps1 -PhoenixUrl http://127.0.0.1:8281`
    for hot UI plus auto-rebuilt backend.

.PARAMETER Port
    Port for the dev-owned gateway. Default 8281, deliberately not the 8181 of
    the supervised instance.

.PARAMETER SkipInitialBuild
    Start straight away with the binary that is already built.

.EXAMPLE
    ./powershell/dev/dev-backend.ps1
#>
[CmdletBinding()]
param(
    [int]$Port = 8281,
    [switch]$SkipInitialBuild
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR }
    elseif ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR }
    else { Join-Path $repoRoot 'target' }
$binary = Join-Path $targetDir (Join-Path 'debug' $(if ($IsWindows -or $env:OS -eq 'Windows_NT') { 'phoenix.exe' } else { 'phoenix' }))
$healthUrl = "http://127.0.0.1:$Port/health"

$ownedGateway = $null
function Stop-OwnedGateway {
    if ($ownedGateway -and -not $ownedGateway.HasExited) {
        Write-Host "[backend-watch] stopping owned gateway (PID $($ownedGateway.Id))" -ForegroundColor Yellow
        Stop-Process -Id $ownedGateway.Id -ErrorAction SilentlyContinue
        $ownedGateway.WaitForExit(10000) | Out-Null
    }
    $script:ownedGateway = $null
}

function Start-OwnedGateway {
    if (-not (Test-Path -LiteralPath $binary)) {
        Write-Host "[backend-watch] no binary yet at $binary" -ForegroundColor Red
        return
    }
    $savedPort = $env:PHOENIX_PORT
    $savedHost = $env:PHOENIX_HOST
    try {
        $env:PHOENIX_PORT = "$Port"
        $env:PHOENIX_HOST = '127.0.0.1'
        $script:ownedGateway = Start-Process -FilePath $binary -ArgumentList 'serve' -WorkingDirectory $repoRoot -PassThru -WindowStyle Hidden
    } finally {
        $env:PHOENIX_PORT = $savedPort
        $env:PHOENIX_HOST = $savedHost
    }
    $deadline = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $deadline) {
        if ($script:ownedGateway.HasExited) {
            Write-Host "[backend-watch] gateway exited with code $($script:ownedGateway.ExitCode)" -ForegroundColor Red
            $script:ownedGateway = $null
            return
        }
        try {
            $status = (Invoke-WebRequest -Uri $healthUrl -UseBasicParsing -TimeoutSec 2).StatusCode
            if ($status -eq 200) {
                Write-Host "[backend-watch] gateway ready on $healthUrl (PID $($script:ownedGateway.Id))" -ForegroundColor Green
                return
            }
        } catch { }
        Start-Sleep -Seconds 2
    }
    Write-Host "[backend-watch] gateway did not become healthy within 90s" -ForegroundColor Red
}

function Invoke-Rebuild {
    Write-Host "[backend-watch] change detected - rebuilding phoenix-cli (-j 1)" -ForegroundColor Cyan
    Push-Location $repoRoot
    try {
        $env:CARGO_INCREMENTAL = '0'
        cargo build -p phoenix-cli --bin phoenix -j 1 2>&1 | Select-Object -Last 12
        $exit = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($exit -ne 0) {
        Write-Host "[backend-watch] build failed (exit $exit); keeping the previous gateway running" -ForegroundColor Red
        return $false
    }
    return $true
}

if (-not $SkipInitialBuild) {
    if (-not (Invoke-Rebuild)) { throw "initial build failed" }
}

try {
    Stop-OwnedGateway
    Start-OwnedGateway
} catch {
    Stop-OwnedGateway
    throw
}

$watchers = @()
try {
    $dirty = $false
    $onEvent = {
        param($sender, $eventArgs)
        $name = $eventArgs.Name
        if ($name -like '*.rs' -or $name -eq 'Cargo.toml' -or $name -eq 'Cargo.lock') {
            $script:dirty = $true
        }
    }
    $watcher = [System.IO.FileSystemWatcher]::new($repoRoot)
    $watcher.IncludeSubdirectories = $true
    $watcher.NotifyFilter = [System.IO.NotifyFilters]'FileName, LastWrite'
    $watcher.EnableRaisingEvents = $true
    Register-ObjectEvent -InputObject $watcher -EventName Changed -Action $onEvent | Out-Null
    Register-ObjectEvent -InputObject $watcher -EventName Created -Action $onEvent | Out-Null
    $watchers += $watcher

    Write-Host "[backend-watch] watching for .rs / Cargo.toml / Cargo.lock changes - Ctrl+C to stop" -ForegroundColor Green
    while ($true) {
        Start-Sleep -Seconds 2
        if ($script:dirty) {
            Start-Sleep -Seconds 4   # debounce a burst of saves
            $script:dirty = $false
            if (Invoke-Rebuild) {
                Stop-OwnedGateway
                Start-OwnedGateway
            }
        }
    }
} finally {
    foreach ($w in $watchers) { $w.Dispose() }
    Get-EventSubscriber | Unregister-Event -ErrorAction SilentlyContinue
    Stop-OwnedGateway
}
