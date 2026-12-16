# Phoenix notification-area host.
#
# Runs a real Windows tray icon for the Phoenix agent: live health, start/stop/
# restart of the always-on service, "run at login" toggle, log folder and quit.
# Launched by `phoenix tray` (the Rust CLI writes this file next to the runtime
# state and starts it hidden). ASCII only: PowerShell 5.1 reads no-BOM files as ANSI.

param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][int]$Port,
    [string]$UiUrl = '',
    [string]$StateDir = '',
    [string]$WorkingDir = '',
    [Parameter(Mandatory = $false)][string]$LogDir = "",
    [Parameter(Mandatory = $false)][string]$IconPath = "",
    [Parameter(Mandatory = $false)][switch]$Quiet,
    [Parameter(Mandatory = $false)][switch]$OpenUi
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Net.Http
if ([System.Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'The Phoenix tray host requires PowerShell -STA.'
}
if (-not [Environment]::UserInteractive) { throw 'The Phoenix tray requires an interactive Windows desktop.' }
if (-not $WorkingDir) { $WorkingDir = (Get-Location).Path }
if (-not $StateDir) { $StateDir = Join-Path $env:APPDATA 'phoenix\tray' }
[System.IO.Directory]::CreateDirectory($StateDir) | Out-Null
$pidPath = Join-Path $StateDir 'tray.pid'

# This asset is also deployed next to the app data, where no checkout exists.
# When the repository is available, load its shared endpoint helpers; otherwise
# use the host/port the launcher supplied.
$configScript = Join-Path $WorkingDir 'powershell/shared/Phoenix.Config.ps1'
if (-not (Test-Path -LiteralPath $configScript)) {
    $assetConfig = Join-Path $PSScriptRoot 'config.ps1'
    if (Test-Path -LiteralPath $assetConfig) { $configScript = $assetConfig }
}
if (Test-Path -LiteralPath $configScript) {
    try { . $configScript }
    catch { Write-Warning "The shared Phoenix config could not be loaded: $($_.Exception.Message)" }
}

# HC-09: never invent a loopback host. Prefer an explicit PHOENIX_HOST, then
# config/endpoints.json (loaded above), then the host in the launcher-supplied
# UI URL, which the Rust binary derives from the same config resolver.
function Resolve-PhoenixTrayHost {
    if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_HOST)) { return ([string]$env:PHOENIX_HOST).Trim() }
    if (-not [string]::IsNullOrWhiteSpace([string]$script:PhoenixHost)) { return [string]$script:PhoenixHost }
    if (-not [string]::IsNullOrWhiteSpace($UiUrl)) {
        try {
            $candidate = [Uri]$UiUrl
            if ($candidate.Host) { return $candidate.Host }
        } catch { }
    }
    throw 'The Phoenix tray host is unknown. Set PHOENIX_HOST or provide config/endpoints.json.'
}
$script:TrayHost = Resolve-PhoenixTrayHost
if ([string]::IsNullOrWhiteSpace($UiUrl)) {
    if (Get-Command Get-DevUiUrl -ErrorAction SilentlyContinue) {
        $UiUrl = Get-DevUiUrl
    } else {
        $UiUrl = "http://$($script:TrayHost):$Port"
    }
}
$uiAddress = [Uri]$UiUrl
if ($uiAddress.Scheme -notin @('http', 'https')) { throw 'The tray UI address must use HTTP(S).' }
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class PhoenixTrayIcons { [DllImport("user32.dll")] public static extern bool DestroyIcon(IntPtr handle); }'

# One tray per desktop session. A named mutex is the cheapest reliable guard:
# `phoenix tray` may be started by the startup entry, by the user, or by both.
$created = $false
$mutex = New-Object System.Threading.Mutex($true, 'Local\PhoenixTrayHost', [ref]$created)
if (-not $created) {
    if (-not $Quiet) { Write-Host 'Phoenix tray is already running.' }
    exit 0
}

$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runValue = 'PhoenixTray'

function New-PhoenixIcon {
    param([bool]$Active)
    # The icon is the project's own logo, written next to this script by the
    # binary that launched it. It carries every size Windows asks for, so the
    # notification area shows a crisp mark at whatever scale the desktop runs.
    if (-not $IconPath -or -not (Test-Path -LiteralPath $IconPath)) {
        throw "The Phoenix tray icon is missing at '$IconPath'."
    }
    $icon = New-Object System.Drawing.Icon($IconPath)
    if ($Active) { return $icon }

    # The idle mark is the same bird, desaturated: the operator can see the
    # state at a glance without the branding disappearing.
    $source = $icon.ToBitmap()
    $grey = New-Object System.Drawing.Bitmap $source.Width, $source.Height
    for ($x = 0; $x -lt $source.Width; $x++) {
        for ($y = 0; $y -lt $source.Height; $y++) {
            $pixel = $source.GetPixel($x, $y)
            $luminance = [int](0.299 * $pixel.R + 0.587 * $pixel.G + 0.114 * $pixel.B)
            $grey.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($pixel.A, $luminance, $luminance, $luminance))
        }
    }
    $source.Dispose()
    $icon.Dispose()
    $handle = $grey.GetHicon()
    $idle = [System.Drawing.Icon]::FromHandle($handle)
    $grey.Dispose()
    return $idle
}

$httpHandler = [System.Net.Http.HttpClientHandler]::new()
$httpHandler.UseProxy = $false
$httpClient = [System.Net.Http.HttpClient]::new($httpHandler)
$httpClient.Timeout = [TimeSpan]::FromSeconds(2)
$script:healthTask = $null
$script:nextProbe = [DateTime]::MinValue

# Keep HTTP off the WinForms thread: a slow backend must not freeze the icon/menu.
function Test-PhoenixHealth {
    if ($null -eq $script:healthTask) {
        if ([DateTime]::UtcNow -lt $script:nextProbe) { return $null }
        $readyUrl = if (Get-Command Get-PhoenixReadyUrl -ErrorAction SilentlyContinue) {
            Get-PhoenixReadyUrl -Port $Port
        } else {
            "http://$($script:TrayHost):$Port/api/ready"
        }
        $script:healthTask = $httpClient.GetAsync($readyUrl)
        return $null
    }
    if (-not $script:healthTask.IsCompleted) { return $null }
    try {
        $response = $script:healthTask.GetAwaiter().GetResult()
        if ($response.IsSuccessStatusCode) {
            $payload = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult() | ConvertFrom-Json
            return [pscustomobject]@{ Up = $true; Detail = ("running ({0})" -f $payload.version) }
        }
        return [pscustomobject]@{ Up = $false; Detail = ("HTTP {0}" -f $response.StatusCode) }
    } catch {
        return [pscustomobject]@{ Up = $false; Detail = 'not ready or unreachable' }
    } finally {
        if ($response) { $response.Dispose() }
        $script:healthTask = $null
        $script:nextProbe = [DateTime]::UtcNow.AddSeconds(10)
    }
}

function Get-AutostartEnabled {
    try {
        $value = (Get-ItemProperty -Path $runKey -Name $runValue -ErrorAction Stop).$runValue
        return [bool]$value
    } catch {
        return $false
    }
}

function Open-PhoenixUi {
    Start-Process -FilePath $Exe -ArgumentList @('tray', '--open') -WorkingDirectory $WorkingDir -WindowStyle Hidden | Out-Null
}

function Set-Autostart {
    param([bool]$Enabled)
    # Let the binary write the launcher: it captures PHOENIX_CONFIG and the
    # workspace directory. Writing a bare `"exe" tray` here silently breaks
    # login startup because the config (and .env secrets) are then not found.
    $action = if ($Enabled) { '--install' } else { '--uninstall' }
    $output = & $Exe tray $action
    if ($LASTEXITCODE -ne 0) {
        throw "phoenix tray $action failed with exit code $LASTEXITCODE`: $($output -join ' ')"
    }
}

function Start-PhoenixService {
    $connection = [System.Net.Sockets.TcpClient]::new()
    try {
        if ($connection.ConnectAsync($script:TrayHost, $Port).Wait(500) -and $connection.Connected) { return }
    } catch { } finally { $connection.Dispose() }
    # `service run` is the supervisor itself: it owns the server, restarts it on
    # failure and writes the pid file that `service stop` reads. Starting it directly
    # keeps the tray independent of Task Scheduler quoting, which is fragile.
    Start-Process -FilePath $Exe -ArgumentList @('service', 'run') -WorkingDirectory $WorkingDir -WindowStyle Hidden | Out-Null
}

function Stop-PhoenixService {
    Start-Process -FilePath $Exe -ArgumentList @('service', 'stop') -WorkingDirectory $WorkingDir -WindowStyle Hidden | Out-Null
}

function Restart-PhoenixService {
    $stop = Start-Process -FilePath $Exe -ArgumentList @('service', 'stop') -WorkingDirectory $WorkingDir -WindowStyle Hidden -Wait -PassThru
    if ($stop.ExitCode -ne 0) {
        Write-Warning "phoenix service stop exited with code $($stop.ExitCode); restarting anyway."
    }
    Start-Sleep -Seconds 2
    Start-PhoenixService
}

$script:healthy = $false
$script:uiOpened = $false
$iconActive = New-PhoenixIcon -Active $true
$iconIdle = New-PhoenixIcon -Active $false

$context = New-Object System.Windows.Forms.ContextMenuStrip
$context.ShowImageMargin = $false

$openItem = $context.Items.Add('Open Phoenix')
$openItem.Font = New-Object System.Drawing.Font($openItem.Font, [System.Drawing.FontStyle]::Bold)
$openItem.add_Click({ Open-PhoenixUi })

$statusItem = $context.Items.Add('Checking...')
$statusItem.Enabled = $false

$context.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator)) | Out-Null

$startItem = $context.Items.Add('Start server')
$startItem.Enabled = $false
$startItem.add_Click({ Start-PhoenixService })
$stopItem = $context.Items.Add('Stop server')
$stopItem.add_Click({ Stop-PhoenixService })
$restartItem = $context.Items.Add('Restart server')
$restartItem.add_Click({ Restart-PhoenixService })

$context.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator)) | Out-Null

$loginItem = New-Object System.Windows.Forms.ToolStripMenuItem('Run at login')
$loginItem.CheckOnClick = $true
$loginItem.Checked = Get-AutostartEnabled
$loginItem.add_Click({
    Set-Autostart -Enabled $loginItem.Checked
})
$context.Items.Add($loginItem) | Out-Null

$logsItem = $context.Items.Add('Open logs folder')
$logsItem.add_Click({
    if ($LogDir -and (Test-Path -LiteralPath $LogDir)) { Start-Process explorer.exe $LogDir }
})

$context.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator)) | Out-Null

$quitItem = $context.Items.Add('Quit tray')
$quitItem.add_Click({
    # A quit is a sanctioned stop: the watchdog must not bring the icon straight
    # back. The next explicit `phoenix tray` (including the login entry) clears it.
    Set-Content -LiteralPath (Join-Path $StateDir 'tray.stop') -Value (Get-Date -Format o) -ErrorAction SilentlyContinue
    $script:tray.Visible = $false
    [System.Windows.Forms.Application]::Exit()
})

$tray = New-Object System.Windows.Forms.NotifyIcon
$tray.Icon = $iconActive
$tray.Text = 'Phoenix - starting'
$tray.Visible = $true
$tray.ContextMenuStrip = $context
$tray.add_MouseClick({
    if ($_.Button -eq [System.Windows.Forms.MouseButtons]::Left) {
        Open-PhoenixUi
    }
})
$tray.add_MouseDoubleClick({
    if ($_.Button -eq [System.Windows.Forms.MouseButtons]::Left) {
        Open-PhoenixUi
    }
})

$refresh = {
    $health = Test-PhoenixHealth
    if ($null -eq $health) { return }
    $script:healthy = $health.Up
    $tray.Icon = if ($health.Up) { $iconActive } else { $iconIdle }
    $label = ("Phoenix - {0}" -f $health.Detail)
    if ($label.Length -gt 63) { $label = $label.Substring(0, 63) }
    $tray.Text = $label
    $statusItem.Text = ("Status: {0}" -f $health.Detail)
    $startItem.Enabled = -not $health.Up
    $stopItem.Enabled = $health.Up
    $restartItem.Enabled = $health.Up
    # The login launcher and a manual `phoenix tray` ask for the UI once; a
    # watchdog restart is quiet and never opens a second browser tab. The page
    # is opened only after readiness, so the browser lands on a live server.
    if ($OpenUi -and $health.Up -and -not $script:uiOpened) {
        $script:uiOpened = $true
        try {
            Start-Process -FilePath $UiUrl | Out-Null
            Write-Output ("opened the Phoenix UI at {0}" -f $UiUrl)
        } catch {
            Write-Warning ("The Phoenix UI could not be opened: {0}" -f $_.Exception.Message)
        }
    }
}

& $refresh

# Rust makes the one-shot startup decision. The host never starts a duplicate
# server just because a readiness request is slow or still pending.

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 1000
$timer.add_Tick($refresh)
$timer.Start()

if (-not $Quiet) { Write-Host ("Phoenix tray started for {0}:{1}" -f $script:TrayHost, $Port) }
[System.IO.File]::WriteAllText($pidPath, $PID.ToString(), [System.Text.Encoding]::ASCII)

try {
    [System.Windows.Forms.Application]::Run()
} finally {
    $timer.Stop()
    $timer.Dispose()
    $httpClient.Dispose()
    $tray.Visible = $false
    $tray.Dispose()
    $context.Dispose()
    $iconActive.Dispose()
    $iconIdle.Dispose()
    if ((Get-Content -LiteralPath $pidPath -ErrorAction SilentlyContinue) -eq $PID.ToString()) {
        Remove-Item -LiteralPath $pidPath -ErrorAction SilentlyContinue
    }
    [void]$mutex.ReleaseMutex()
    $mutex.Dispose()
}
