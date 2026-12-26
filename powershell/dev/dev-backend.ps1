<#
.SYNOPSIS
    Watch the Rust sources, rebuild the Phoenix backend and restart the dev gateway it owns.

.DESCRIPTION
    The gateway serves a compiled binary, so an edited backend is invisible until
    it is rebuilt and restarted. This loop watches crates/, Cargo.toml and
    Cargo.lock, rebuilds `phoenix-cli` on change and restarts ONLY the gateway
    process it started itself (tracked by PID). It never touches another Phoenix
    instance: it binds its own port (default 8281) while the supervised service
    keeps the configured service port.

    Pair it with `./powershell/dev/dev-web.ps1 -PhoenixUrl http://<host>:<Port>`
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
. (Join-Path $PSScriptRoot '../shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR }
    elseif ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR }
    else { Join-Path $repoRoot 'target' }
$binary = Join-Path $targetDir (Join-Path 'debug' $(if ($IsWindows -or $env:OS -eq 'Windows_NT') { 'phoenix.exe' } else { 'phoenix' }))
$healthUrl = "http://$($script:PhoenixHost):$Port/health"

$ownedGateway = $null
function Stop-OwnedGateway {
    if ($ownedGateway -and -not $ownedGateway.HasExited) {
        Write-Host "[backend-watch] stopping owned gateway (PID $($ownedGateway.Id))" -ForegroundColor Yellow
        Stop-Process -InputObject $ownedGateway
        if (!$ownedGateway.WaitForExit(10000)) { throw "Gateway shutdown timed out." }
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
        $env:PHOENIX_HOST = $script:PhoenixHost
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
    $oldTarget = $env:CARGO_TARGET_DIR
    try {
        $env:CARGO_TARGET_DIR = Resolve-PhoenixBuildTargetDir -Candidates @($targetDir)
        Invoke-PhoenixDevBuild { Invoke-PhoenixCliBuild } | Out-Host
        return $true
    } catch {
        Write-Warning "Build failed. Keeping the previous gateway running. $($_.Exception.Message)"
        return $false
    } finally {
        $env:CARGO_TARGET_DIR = $oldTarget
    }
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

$subscriptions = @()
$watcher = $null
try {
    $watcher = [IO.FileSystemWatcher]::new($repoRoot)
    $watcher.IncludeSubdirectories = $true
    $watcher.NotifyFilter = [IO.NotifyFilters]'FileName, LastWrite'
    foreach ($filter in '*.rs','Cargo.toml','Cargo.lock') { $watcher.Filters.Add($filter) }
    foreach ($kind in 'Changed','Created','Deleted','Renamed') {
        $id = "phoenix-watch-$([guid]::NewGuid())"
        Register-ObjectEvent -InputObject $watcher -EventName $kind -SourceIdentifier $id
        $subscriptions += $id
    }
    $watcher.EnableRaisingEvents = $true
    Write-Host '[backend-watch] Watching Rust sources and Cargo manifests. Ctrl+C to stop.'
    while ($true) {
        Start-Sleep -Seconds 2
        if (Get-Event | Where-Object SourceIdentifier -In $subscriptions) {
            Start-Sleep -Seconds 4
            Get-Event | Where-Object SourceIdentifier -In $subscriptions | Remove-Event
            if (Invoke-Rebuild) {
                Stop-OwnedGateway
                Start-OwnedGateway
            }
        }
    }
} finally {
    if ($watcher) { $watcher.Dispose() }
    foreach ($id in $subscriptions) { Unregister-Event -SourceIdentifier $id }
    Get-Event | Where-Object SourceIdentifier -In $subscriptions | Remove-Event
    Stop-OwnedGateway
}
