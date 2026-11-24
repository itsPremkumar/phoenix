<#
.SYNOPSIS
    Phoenix AI Agent - Production Windows Launcher & Orchestrator
.DESCRIPTION
    1. Verifies/Starts the Phoenix Agent Backend Service (config/endpoints.json).
    2. Ensures the Windows System Tray notification icon is active.
    3. Launches the Dedicated Standalone Native Application Window (Chromium App Mode).
#>

param(
    [switch]$NoWindow,
    [switch]$Dev
)

$ErrorActionPreference = 'SilentlyContinue'

. (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'scripts/config.ps1')

$appDataDir = Join-Path $env:APPDATA 'phoenix'
$binDir = Join-Path $appDataDir 'bin'
$logsDir = Join-Path $appDataDir 'logs'
$profileDir = Join-Path $appDataDir 'desktop-profile'
$phoenixExe = Join-Path $binDir 'phoenix.exe'

[System.IO.Directory]::CreateDirectory($logsDir) | Out-Null
[System.IO.Directory]::CreateDirectory($profileDir) | Out-Null

$logFile = Join-Path $logsDir 'launcher.log'

function Write-Log {
    param([string]$Msg)
    $timestamp = (Get-Date).ToString("yyyy-MM-dd HH:mm:ss")
    "[$timestamp] $Msg" | Out-File -FilePath $logFile -Append -Encoding utf8
}

Write-Log "Phoenix launcher started."

# 1. Test Port Helper
function Test-Port {
    param([int]$Port)
    $tcp = New-Object System.Net.Sockets.TcpClient
    try {
        $ar = $tcp.BeginConnect($script:PhoenixHost, $Port, $null, $null)
        if ($ar.AsyncWaitHandle.WaitOne(400)) {
            $tcp.EndConnect($ar)
            return $true
        }
        return $false
    } catch {
        return $false
    } finally {
        $tcp.Dispose()
    }
}

# 2. Ensure Backend Service is Running
$backendPort = $script:PhoenixPort
if (-not (Test-Port -Port $backendPort)) {
    Write-Log "Backend port $backendPort not responding. Starting phoenix.exe serve..."
    if (Test-Path $phoenixExe) {
        Start-Process -FilePath $phoenixExe -ArgumentList @('serve') -WorkingDirectory $binDir -WindowStyle Hidden
        # Wait up to 15 seconds for readiness
        for ($i = 0; $i -lt 30; $i++) {
            Start-Sleep -Milliseconds 500
            if (Test-Port -Port $backendPort) {
                Write-Log "Backend came online on port $backendPort after $(($i+1)*0.5) seconds."
                break
            }
        }
    } else {
        Write-Log "Warning: $phoenixExe not found!"
    }
} else {
    Write-Log "Backend service is already online on port $backendPort."
}

# 3. Ensure Windows Notification Tray is Running
$trayScript = Join-Path $appDataDir 'tray\tray.ps1'
$trayPidFile = Join-Path $appDataDir 'tray\tray.pid'
$trayRunning = $false

if (Test-Path $trayPidFile) {
    $recordedPid = (Get-Content $trayPidFile -ErrorAction SilentlyContinue).Trim()
    if ($recordedPid -and (Get-Process -Id $recordedPid -ErrorAction SilentlyContinue)) {
        $trayRunning = $true
    }
}

if (-not $trayRunning -and (Test-Path $trayScript)) {
    Write-Log "Tray host not running. Launching tray icon..."
    Start-Process -FilePath "powershell.exe" -ArgumentList @(
        '-NoProfile',
        '-ExecutionPolicy', 'Bypass',
        '-File', "`"$trayScript`"",
        '-Exe', "`"$phoenixExe`"",
        '-Port', "$backendPort",
        '-UiUrl', (Get-PhoenixUrl),
        '-StateDir', (Join-Path $appDataDir 'tray'),
        '-WorkingDir', (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)),
        '-LogDir', $logsDir,
        '-Quiet'
    ) -WindowStyle Hidden
}

if ($NoWindow) {
    Write-Log "NoWindow requested. Exiting launcher."
    exit 0
}

# 4. Resolve Target UI URL
$uiUrl = Get-PhoenixUrl
if ($Dev -or (Test-Port -Port $script:DevUiPort)) {
    $uiUrl = Get-DevUiUrl
}
Write-Log "Launching UI window for $uiUrl"

# 5. Launch Dedicated Standalone Application Window
# Resolve the browser without baking in Program Files paths. Operators can set
# PHOENIX_BROWSER explicitly; otherwise use Windows App Paths / PATH lookup.
$browser = $env:PHOENIX_BROWSER
if (-not $browser) {
    foreach ($appName in @('msedge.exe', 'chrome.exe')) {
        $appPath = Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\$appName" -ErrorAction SilentlyContinue
        if ($appPath -and (Test-Path $appPath.'(default)')) {
            $browser = $appPath.'(default)'
            break
        }
    }
}
if (-not $browser) {
    foreach ($commandName in @('msedge', 'chrome')) {
        $command = Get-Command $commandName -ErrorAction SilentlyContinue
        if ($command) {
            $browser = $command.Source
            break
        }
    }
}

if ($browser) {
    $appArgs = @(
        "--app=$uiUrl",
        "--window-size=1400,900",
        "--user-data-dir=`"$profileDir`"",
        "--enable-features=OverlayScrollbar",
        "--app-id=phoenix-agent"
    )
    Start-Process -FilePath $browser -ArgumentList $appArgs
    Write-Log "Spawned standalone browser app window with $browser"
} else {
    Start-Process $uiUrl
    Write-Log "Opened default browser for $uiUrl"
}
