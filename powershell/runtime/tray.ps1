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
    [Parameter(Mandatory = $false)][switch]$OpenUi,
    [Parameter(Mandatory = $false)][switch]$EnsureFrontend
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
# The host rewrites this every few seconds while its message loop runs. The
# launcher and the supervisor treat a stale file as a wedged host: the pid is
# still alive, but nothing would ever repair the icon without a takeover.
$heartbeatPath = Join-Path $StateDir 'tray.heartbeat'
$staleAfterSeconds = 60

function Get-PhoenixStateFileContent {
    param([Parameter(Mandatory = $true)][string]$Path, [Parameter(Mandatory = $true)][string]$Description)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $null }
    try {
        return [System.IO.File]::ReadAllText($Path)
    }
    catch {
        Write-Warning ("The {0} could not be read: {1}" -f $Description, $_.Exception.Message)
        return $null
    }
}

function Remove-PhoenixStateFileIfOwned {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$OwnerMarker,
        [Parameter(Mandatory = $true)][string]$Description,
        [switch]$ExactMatch
    )
    $contents = Get-PhoenixStateFileContent -Path $Path -Description $Description
    if ($null -eq $contents) { return }
    $owned = if ($ExactMatch) {
        $contents.Trim() -eq $OwnerMarker
    } else {
        $pattern = '(?:^|\s)' + [regex]::Escape($OwnerMarker) + '(?:\s|$)'
        $contents -match $pattern
    }
    if (-not $owned) { return }
    try {
        Remove-Item -LiteralPath $Path -Force -ErrorAction Stop
    }
    catch {
        Write-Warning ("The owned {0} could not be removed: {1}" -f $Description, $_.Exception.Message)
    }
}

# Registration is deliberately independent of the mutex, the icon and the
# message loop: a host that is alive must always be visible to `phoenix tray
# --status` and to the takeover logic, even if a later startup step blocks.
# A failed write is reported but never stops the host.
$script:iconPresent = $false
$script:hostReady = $false
function Write-PhoenixHeartbeat {
    $state = if ($script:iconPresent) { 'present' } else { 'missing' }
    $ready = if ($script:hostReady) { '1' } else { '0' }
    try {
        [System.IO.File]::WriteAllText($heartbeatPath, ("{0} pid={1} icon={2} ready={3}" -f [DateTimeOffset]::UtcNow.ToUnixTimeSeconds(), $PID, $state, $ready))
    } catch {
        # Event-handler output is not part of the host pipeline, so warnings
        # there are routed to stderr explicitly.
        [Console]::Error.WriteLine(("the tray heartbeat could not be written: {0}" -f $_.Exception.Message))
    }
}
function Write-PhoenixPid {
    try {
        [System.IO.File]::WriteAllText($pidPath, $PID.ToString(), [System.Text.Encoding]::ASCII)
    } catch {
        [Console]::Error.WriteLine(("the tray pid file could not be written: {0}" -f $_.Exception.Message))
    }
}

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

# The notification area belongs to explorer.exe, not to this process. These
# helpers let the host ask the shell whether it still holds the icon, so an
# icon the shell dropped can be re-added instead of silently staying gone.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class PhoenixTrayNative
{
    public delegate bool EnumWindowsProc(IntPtr window, IntPtr parameter);

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr parameter);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr window, StringBuilder name, int count);
    [DllImport("shell32.dll")]
    private static extern int Shell_NotifyIconGetRect(ref NOTIFYICONIDENTIFIER identifier, out RECT rect);

    [StructLayout(LayoutKind.Sequential)]
    private struct NOTIFYICONIDENTIFIER
    {
        public uint cbSize;
        public IntPtr hWnd;
        public uint uID;
        public Guid guidItem;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    public struct TrayIconLocation
    {
        public bool Found;
        public IntPtr Window;
        public uint Id;
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    // WinForms keeps the NotifyIcon window and its shell id private, so ask
    // the shell which (window, id) pair is registered for this process.
    public static TrayIconLocation FindIcon(uint processId)
    {
        TrayIconLocation location = new TrayIconLocation();
        EnumWindows(delegate(IntPtr window, IntPtr parameter)
        {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner != processId) { return true; }
            StringBuilder name = new StringBuilder(256);
            GetClassName(window, name, 256);
            if (!name.ToString().StartsWith("WindowsForms10.Window", StringComparison.Ordinal)) { return true; }
            for (uint id = 0; id <= 64; id++)
            {
                NOTIFYICONIDENTIFIER identifier = new NOTIFYICONIDENTIFIER();
                identifier.cbSize = (uint)Marshal.SizeOf(typeof(NOTIFYICONIDENTIFIER));
                identifier.hWnd = window;
                identifier.uID = id;
                RECT rect;
                if (Shell_NotifyIconGetRect(ref identifier, out rect) == 0)
                {
                    location.Found = true;
                    location.Window = window;
                    location.Id = id;
                    location.Left = rect.Left;
                    location.Top = rect.Top;
                    location.Right = rect.Right;
                    location.Bottom = rect.Bottom;
                    return false;
                }
            }
            return true;
        }, IntPtr.Zero);
        return location;
    }
}
'@
Write-Output ("Phoenix tray host starting: pid={0} script={1} exe={2} port={3} ui={4}" -f $PID, $PSCommandPath, $Exe, $Port, $UiUrl)

# The record left by the previous host, read before this host registers itself
# so a takeover decision never mistakes our own fresh state for the
# predecessor's.
$recordedPid = 0
$recordedPidText = Get-PhoenixStateFileContent -Path $pidPath -Description 'previous tray pid file'
if ($recordedPidText) {
    $parsedPid = 0
    if ([int]::TryParse($recordedPidText.Trim(), [ref]$parsedPid) -and $parsedPid -gt 0) {
        $recordedPid = $parsedPid
    } else {
        Write-Warning 'The previous tray pid file contains an invalid process id.'
    }
}
$recordedAge = $null
$heartbeatText = Get-PhoenixStateFileContent -Path $heartbeatPath -Description 'previous tray heartbeat'
if ($heartbeatText) {
    $stampText = ($heartbeatText.Trim() -split '\s+', 2)[0]
    $stamp = 0L
    if ([long]::TryParse($stampText, [ref]$stamp)) {
        $recordedAge = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - $stamp
    } else {
        Write-Warning 'The previous tray heartbeat contains an invalid timestamp.'
    }
}
$recordedProcess = if ($recordedPid -gt 0) {
    Get-CimInstance Win32_Process -Filter "ProcessId=$recordedPid"
} else { $null }
# A reused pid is never killed: the command line must prove this is the host.
# Never treat our own PID as the predecessor: a PID reused by this host would
# otherwise look like a stale tray process and make the script kill itself.
$recordedIsTrayHost = [bool]($recordedProcess -and $recordedPid -ne $PID -and $recordedProcess.CommandLine -match 'tray\.ps1')
$recordedIsStale = $recordedIsTrayHost -and $null -ne $recordedAge -and $recordedAge -gt $staleAfterSeconds

# Register this host before any takeover kill or mutex wait. A host that is
# alive is then always visible to `phoenix tray --status`, even if a later
# startup step blocks. Both timers below keep refreshing the heartbeat whether
# or not the shell holds the icon.
Write-PhoenixPid
Write-PhoenixHeartbeat

# Takeover runs on every startup, not only when the mutex is already held: a
# host killed without cleanup leaves a dead pid and an old heartbeat behind,
# and the next host (for example one started by the desktop launcher, which
# never consults the heartbeat) must replace that record deterministically.
if ($recordedIsStale) {
    Write-Output ("the running Phoenix tray host (pid {0}) is wedged: no heartbeat for {1}s; replacing it" -f $recordedPid, $recordedAge)
    try {
        Stop-Process -Id $recordedPid -Force -ErrorAction Stop
    }
    catch {
        $stopError = $_.Exception.Message
        $remainingProcess = Get-CimInstance Win32_Process -Filter "ProcessId=$recordedPid"
        if ($remainingProcess -and $remainingProcess.CommandLine -match 'tray\.ps1') {
            throw "Could not stop the stale Phoenix tray host (pid $recordedPid): $stopError"
        }
        Write-Output ("the stale Phoenix tray host (pid {0}) exited during takeover" -f $recordedPid)
    }
}

# One tray per desktop session. A named mutex is the cheapest reliable guard:
# `phoenix tray` may be started by the startup entry, by the user, or by both.
# A live process is not proof of a working tray: a host whose message loop is
# wedged keeps the mutex forever, so every restart would silently no-op.
$created = $false
$mutex = New-Object System.Threading.Mutex($true, 'Local\PhoenixTrayHost', [ref]$created)
if (-not $created) {
    $owned = $false
    if ($recordedIsStale) {
        try { $owned = $mutex.WaitOne([TimeSpan]::FromSeconds(10)) }
        catch [System.Threading.AbandonedMutexException] { $owned = $true }
    }
    if (-not $owned) {
        # This process never became the host: withdraw its registration so a
        # dead pid is never reported as a running tray, but never delete a
        # record another host has already written.
        Remove-PhoenixStateFileIfOwned -Path $pidPath -OwnerMarker $PID.ToString() -Description 'tray pid file' -ExactMatch
        Remove-PhoenixStateFileIfOwned -Path $heartbeatPath -OwnerMarker "pid=$PID" -Description 'tray heartbeat'
        Write-Output ("the Phoenix tray host is already running (pid {0})." -f $recordedPid)
        exit 0
    }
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

$script:iconWasMissing = $false
$script:iconMisses = 0
$script:iconLocation = $null
$script:shellPid = (Get-Process explorer -ErrorAction SilentlyContinue | Select-Object -First 1).Id

# Ask the shell, not the process list, whether the icon is really there. The
# function returns only the answer: log lines emitted here would be captured by
# the caller's expression instead of reaching the host log.
function Test-PhoenixIcon {
    $script:iconLocation = [PhoenixTrayNative]::FindIcon([uint32]$PID)
    $script:iconPresent = $script:iconLocation.Found
    return $script:iconPresent
}

$httpHandler = [System.Net.Http.HttpClientHandler]::new()
$httpHandler.UseProxy = $false
$httpClient = [System.Net.Http.HttpClient]::new($httpHandler)
$httpClient.Timeout = [TimeSpan]::FromSeconds(2)
$script:healthTask = $null
$script:nextProbe = [DateTime]::MinValue
$script:lastOpenRequestTicks = 0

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
    $healthy = $false
    $response = $null
    try {
        $response = $script:healthTask.GetAwaiter().GetResult()
        if ($response.IsSuccessStatusCode) {
            $payload = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult() | ConvertFrom-Json
            $healthy = $true
            return [pscustomobject]@{ Up = $true; Detail = ("running ({0})" -f $payload.version) }
        }
        return [pscustomobject]@{ Up = $false; Detail = ("HTTP {0}" -f $response.StatusCode) }
    } catch {
        return [pscustomobject]@{ Up = $false; Detail = 'not ready or unreachable' }
    } finally {
        if ($response) { $response.Dispose() }
        $script:healthTask = $null
        # The WinForms timer is the bounded retry cadence while the service
        # starts; adding another delay here would stack two polling intervals.
        $probeDelaySeconds = if ($healthy) { 10 } else { 0 }
        $script:nextProbe = [DateTime]::UtcNow.AddSeconds($probeDelaySeconds)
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
    $now = [System.Diagnostics.Stopwatch]::GetTimestamp()
    if ($script:lastOpenRequestTicks -gt 0) {
        $elapsedMilliseconds = (($now - $script:lastOpenRequestTicks) * 1000.0) / [System.Diagnostics.Stopwatch]::Frequency
        if ($elapsedMilliseconds -lt [System.Windows.Forms.SystemInformation]::DoubleClickTime) { return }
    }
    $script:lastOpenRequestTicks = $now
    if ($script:healthy -and -not $EnsureFrontend -and -not [string]::IsNullOrWhiteSpace($UiUrl)) {
        Start-Process -FilePath $UiUrl | Out-Null
        return
    }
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
    # A throw inside a WinForms handler opens an invisible modal dialog and
    # wedges the message loop; report the failure on stderr and keep running.
    try {
        Set-Autostart -Enabled $loginItem.Checked
    } catch {
        [Console]::Error.WriteLine(("the login startup could not be changed: {0}" -f $_.Exception.Message))
    }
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
    try {
        Set-Content -LiteralPath (Join-Path $StateDir 'tray.stop') -Value (Get-Date -Format o) -ErrorAction Stop
    }
    catch {
        [Console]::Error.WriteLine(("the tray quit marker could not be written: {0}" -f $_.Exception.Message))
        return
    }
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

if (Test-PhoenixIcon) {
    Write-Output ("tray icon is visible in the notification area (id {0})" -f $script:iconLocation.Id)
} else {
    # The shell registers NIM_ADD asynchronously, so this can be a race even
    # when the icon is fine; the watchdog verifies it again in five seconds.
    $script:iconWasMissing = $true
    Write-Output 'the tray icon is not visible to the shell yet; it will be verified and re-added every 5 seconds.'
}

$script:refresh = {
    # Liveness is refreshed on every tick, before any health work: a slow or
    # unreachable backend must never make this host look wedged, and the
    # heartbeat stays honest even while the icon is missing.
    Write-PhoenixHeartbeat
    $health = Test-PhoenixHealth
    if ($null -eq $health) { return }
    if ($health.Up -ne $script:healthy) {
        # Write-Host: output from a WinForms event handler never reaches the
        # host pipeline, so Write-Output there would be silently discarded.
        Write-Host ("server health changed: {0}" -f $health.Detail)
    }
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
            if ($EnsureFrontend) {
                Start-Process -FilePath $Exe -ArgumentList @('tray', '--open') -WorkingDirectory $WorkingDir -WindowStyle Hidden | Out-Null
            } else {
                Start-Process -FilePath $UiUrl | Out-Null
            }
            Write-Host ("opened the Phoenix UI at {0}" -f $UiUrl)
        } catch {
            [Console]::Error.WriteLine(("the Phoenix UI could not be opened: {0}" -f $_.Exception.Message))
        }
    }
}

& $script:refresh

# Rust makes the one-shot startup decision. The host never starts a duplicate
# server just because a readiness request is slow or still pending.

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 1000
$timer.add_Tick({
    $script:hostReady = $true
    & $script:refresh
})
$timer.Start()

# Verify the shell still holds the icon and re-add it when it was dropped (a
# shell restart, a display change or a rejected first registration). Without
# this the host keeps running invisibly and the single-instance mutex blocks
# every restart, so the tray could only be repaired by killing the process.
$iconWatch = {
    try {
        if (Test-PhoenixIcon) {
            if ($script:iconWasMissing) {
                $script:iconWasMissing = $false
                Write-Host ("tray icon is visible again in the notification area (id {0})" -f $script:iconLocation.Id)
            }
            $script:iconMisses = 0
            return
        }
        $script:iconWasMissing = $true
        $script:iconMisses++
        $reason = 'the Windows shell dropped the icon'
        $shell = Get-Process explorer -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($shell -and $script:shellPid -and $shell.Id -ne $script:shellPid) {
            $reason = ("explorer.exe restarted ({0} -> {1})" -f $script:shellPid, $shell.Id)
            $script:shellPid = $shell.Id
        }
        if ($script:iconMisses -eq 1 -or ($script:iconMisses % 12) -eq 0) {
            Write-Host ("tray icon missing: {0}; re-adding (attempt {1})" -f $reason, $script:iconMisses)
        }
        # Toggling Visible makes WinForms send NIM_DELETE and NIM_ADD again,
        # which is what recovers an icon the shell no longer tracks.
        $tray.Visible = $false
        $tray.Visible = $true
    } catch {
        # An unhandled error in a WinForms handler opens an invisible modal
        # dialog and wedges the message loop - exactly what this watchdog exists
        # to prevent, so it must never throw.
        [Console]::Error.WriteLine(("the tray icon watchdog failed: {0}" -f $_.Exception.Message))
    } finally {
        Write-PhoenixHeartbeat
    }
}
$iconTimer = New-Object System.Windows.Forms.Timer
$iconTimer.Interval = 5000
$iconTimer.add_Tick($iconWatch)
$iconTimer.Start()

if (-not $Quiet) { Write-Host ("Phoenix tray started for {0}:{1}" -f $script:TrayHost, $Port) }

try {
    [System.Windows.Forms.Application]::Run()
} catch {
    Write-Warning ("the Phoenix tray host failed: {0}" -f $_.Exception.Message)
    throw
} finally {
    $timer.Stop()
    $timer.Dispose()
    $iconTimer.Stop()
    $iconTimer.Dispose()
    $httpClient.Dispose()
    $tray.Visible = $false
    $tray.Dispose()
    $context.Dispose()
    $iconActive.Dispose()
    $iconIdle.Dispose()
    Remove-PhoenixStateFileIfOwned -Path $heartbeatPath -OwnerMarker "pid=$PID" -Description 'tray heartbeat'
    Remove-PhoenixStateFileIfOwned -Path $pidPath -OwnerMarker $PID.ToString() -Description 'tray pid file' -ExactMatch
    [void]$mutex.ReleaseMutex()
    $mutex.Dispose()
    Write-Output ("Phoenix tray host stopped: pid={0}" -f $PID)
}
