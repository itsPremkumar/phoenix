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

. (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'powershell/shared/Phoenix.Config.ps1')

$appDataDir = Join-Path $env:APPDATA 'phoenix'
$legacyBinDir = Join-Path $appDataDir 'bin'
$installedBinDir = if ($env:LOCALAPPDATA) { Join-Path $env:LOCALAPPDATA 'phoenix\bin' } else { $null }
$machineBinDir = if ($env:ProgramData) { Join-Path $env:ProgramData 'phoenix\bin' } else { $null }
$logsDir = Join-Path $appDataDir 'logs'
$profileDir = Join-Path $appDataDir 'desktop-profile'

# install.ps1 places the current CLI in LocalAppData. The AppData copy is kept
# as a compatibility fallback for source deployments, but may be older than
# the binary installed by the normal updater. PHOENIX_BIN is the explicit
# operator override and is useful for side-by-side or portable installs.
$phoenixCandidates = @()
if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_BIN)) {
    $configuredPhoenixExe = [Environment]::ExpandEnvironmentVariables($env:PHOENIX_BIN.Trim().Trim('"'))
    if (-not (Test-Path -LiteralPath $configuredPhoenixExe -PathType Leaf)) {
        throw "PHOENIX_BIN points to a missing Phoenix executable: $configuredPhoenixExe"
    }
    $phoenixExe = $configuredPhoenixExe
}
$installedCandidates = @()
if ($installedBinDir) { $installedCandidates += Join-Path $installedBinDir 'phoenix.exe' }
if ($machineBinDir) { $installedCandidates += Join-Path $machineBinDir 'phoenix.exe' }
$installedCandidates += Join-Path $legacyBinDir 'phoenix.exe'
$phoenixCommand = Get-Command 'phoenix.exe' -ErrorAction SilentlyContinue
if ($phoenixCommand -and $phoenixCommand.Source) { $installedCandidates += $phoenixCommand.Source }
$phoenixCandidates += $installedCandidates
if (-not $phoenixExe) {
    $phoenixExe = $installedCandidates |
        Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } |
        ForEach-Object { Get-Item -LiteralPath $_ } |
        Sort-Object -Property LastWriteTimeUtc -Descending |
        Select-Object -First 1 -ExpandProperty FullName
}
$binDir = if ($phoenixExe) { Split-Path -Parent $phoenixExe } else { $legacyBinDir }

[System.IO.Directory]::CreateDirectory($logsDir) | Out-Null
[System.IO.Directory]::CreateDirectory($profileDir) | Out-Null

$logFile = Join-Path $logsDir 'launcher.log'

function Write-Log {
    param([string]$Msg)
    $timestamp = (Get-Date).ToString("yyyy-MM-dd HH:mm:ss")
    "[$timestamp] $Msg" | Out-File -FilePath $logFile -Append -Encoding utf8
}

Write-Log "Phoenix launcher started."
if ($phoenixExe) {
    $binaryInfo = Get-Item -LiteralPath $phoenixExe
    Write-Log "Selected Phoenix executable: $phoenixExe (modified $($binaryInfo.LastWriteTime.ToString('o')))."
} else {
    Write-Log "No Phoenix executable found. Checked: $($phoenixCandidates -join '; ')."
}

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

function Test-BackendReady {
    try {
        $response = Invoke-WebRequest -Uri (Get-PhoenixReadyUrl -Port $backendPort) `
            -UseBasicParsing -TimeoutSec 2 -ErrorAction Stop
        return ($response.StatusCode -eq 200)
    } catch {
        return $false
    }
}

# 2. Ensure Backend Service is Running
$backendPort = $script:PhoenixPort
if (-not (Test-BackendReady)) {
    if (Test-Port -Port $backendPort) {
        Write-Log "Port $backendPort is open but Phoenix is not ready; waiting for /api/ready before starting another process."
    } else {
        Write-Log "Backend port $backendPort is closed."
    }
    if (-not $phoenixExe) {
        Write-Log "Cannot start Phoenix because no executable was found."
    } elseif (Test-Port -Port $backendPort) {
        # A listener already owns the configured port. Give an in-progress
        # service startup time to become ready instead of launching a duplicate.
        for ($i = 0; $i -lt 30; $i++) {
            Start-Sleep -Milliseconds 500
            if (Test-BackendReady) {
                Write-Log "Backend became ready on port $backendPort after $(($i+1)*0.5) seconds."
                break
            }
        }
        if (-not (Test-BackendReady)) {
            Write-Log "A process still owns port $backendPort but /api/ready did not become healthy; refusing to launch a duplicate Phoenix process."
        }
    } else {
        Write-Log "Starting '$phoenixExe' serve..."
        Start-Process -FilePath $phoenixExe -ArgumentList @('serve') -WorkingDirectory $binDir -WindowStyle Hidden
        # Wait up to 15 seconds for application readiness, not merely a bound socket.
        for ($i = 0; $i -lt 30; $i++) {
            Start-Sleep -Milliseconds 500
            if (Test-BackendReady) {
                Write-Log "Backend became ready on port $backendPort after $(($i+1)*0.5) seconds."
                break
            }
        }
        if (-not (Test-BackendReady)) {
            Write-Log "Phoenix did not become ready on port $backendPort; inspect the Phoenix service logs."
        }
    }
} else {
    Write-Log "Phoenix backend is ready on port $backendPort."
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
