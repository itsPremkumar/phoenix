# Phoenix notification-area host.
#
# Runs a real Windows tray icon for the Phoenix agent: live health, start/stop/
# restart of the always-on service, "run at login" toggle, log folder and quit.
# Launched by `phoenix tray` (the Rust CLI writes this file next to the runtime
# state and starts it hidden). ASCII only: PowerShell 5.1 reads no-BOM files as ANSI.

param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][int]$Port,
    [string]$UiUrl = 'http://127.0.0.1:3000',
    [string]$StateDir = '',
    [string]$WorkingDir = '',
    [Parameter(Mandatory = $false)][string]$LogDir = "",
    [Parameter(Mandatory = $false)][switch]$Quiet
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
    $bmp = New-Object System.Drawing.Bitmap 32, 32
    $graphics = [System.Drawing.Graphics]::FromImage($bmp)
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $graphics.Clear([System.Drawing.Color]::Transparent)

    $disc = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 24, 24, 27))
    $graphics.FillEllipse($disc, 1, 1, 30, 30)

    # A flame: outer body plus a brighter core, so the icon reads at 16 px too.
    $bodyColor = if ($Active) { [System.Drawing.Color]::FromArgb(255, 249, 115, 22) } else { [System.Drawing.Color]::FromArgb(255, 120, 120, 128) }
    $coreColor = if ($Active) { [System.Drawing.Color]::FromArgb(255, 253, 224, 71) } else { [System.Drawing.Color]::FromArgb(255, 160, 160, 168) }
    $body = New-Object System.Drawing.SolidBrush $bodyColor
    $core = New-Object System.Drawing.SolidBrush $coreColor

    $graphics.FillPolygon($body, @(
        (New-Object System.Drawing.Point 16, 3),
        (New-Object System.Drawing.Point 24, 14),
        (New-Object System.Drawing.Point 22, 24),
        (New-Object System.Drawing.Point 16, 29),
        (New-Object System.Drawing.Point 10, 24),
        (New-Object System.Drawing.Point 8, 14)
    ))
    $graphics.FillPolygon($core, @(
        (New-Object System.Drawing.Point 16, 12),
        (New-Object System.Drawing.Point 20, 18),
        (New-Object System.Drawing.Point 18, 24),
        (New-Object System.Drawing.Point 16, 26),
        (New-Object System.Drawing.Point 14, 24),
        (New-Object System.Drawing.Point 12, 18)
    ))

    $handle = $bmp.GetHicon()
    $icon = [System.Drawing.Icon]::FromHandle($handle)
    $graphics.Dispose()
    $bmp.Dispose()
    $disc.Dispose(); $body.Dispose(); $core.Dispose()
    return $icon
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
        $script:healthTask = $httpClient.GetAsync(("http://127.0.0.1:{0}/api/ready" -f $Port))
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
    if ($Enabled) {
        $command = '"{0}" tray' -f $Exe
        Set-ItemProperty -Path $runKey -Name $runValue -Value $command
    } else {
        Remove-ItemProperty -Path $runKey -Name $runValue -ErrorAction SilentlyContinue
    }
}

function Start-PhoenixService {
    $connection = [System.Net.Sockets.TcpClient]::new()
    try {
        if ($connection.ConnectAsync('127.0.0.1', $Port).Wait(500) -and $connection.Connected) { return }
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
    Start-Process -FilePath $Exe -ArgumentList @('service', 'stop') -WorkingDirectory $WorkingDir -WindowStyle Hidden -Wait | Out-Null
    Start-Sleep -Seconds 2
    Start-PhoenixService
}

$script:healthy = $false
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
}

& $refresh

# Rust makes the one-shot startup decision. The host never starts a duplicate
# server just because a readiness request is slow or still pending.

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 1000
$timer.add_Tick($refresh)
$timer.Start()

if (-not $Quiet) { Write-Host ("Phoenix tray started for 127.0.0.1:{0}" -f $Port) }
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
