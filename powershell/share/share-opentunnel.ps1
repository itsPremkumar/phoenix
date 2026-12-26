<#
.SYNOPSIS
    Share local Phoenix publicly with OpenTunnel (free, no domain, no signup).

.DESCRIPTION
    Optional helper that exposes the local Phoenix HTTP port through
    anomalyco/opentunnel. It does not change Phoenix code or runtime behavior;
    it only runs the external opentunnel CLI.

    Everything is configurable via parameters or environment variables.
    Defaults are read from config/endpoints.json (same source as other scripts).

.PARAMETER Action
    start   - add/start a tunnel route and print the public URL (default)
    stop    - remove a route by name (requires -RouteName or OPENTUNNEL_ROUTE_NAME)
    status  - show opentunnel routes/status
    install - install opentunnel CLI only

.PARAMETER Port
    Local Phoenix port to expose. Default: PHOENIX_SHARE_PORT, then PHOENIX_PORT,
    then config/endpoints.json phoenix port.

.PARAMETER LocalHost
    Local host to expose. Default: PHOENIX_SHARE_HOST, then PHOENIX_HOST, then
    config/endpoints.json host. OpenTunnel forwards to local port on localhost.

.PARAMETER RouteName
    Optional stable route name (readable URL component). Default: OPENTUNNEL_ROUTE_NAME.
    If empty, OpenTunnel generates a random name.

.PARAMETER OpenTunnelBin
    Path/command for opentunnel CLI. Default: OPENTUNNEL_BIN or 'opentunnel'.

.PARAMETER InstallMethod
    auto|npm|cargo|npx. Default: OPENTUNNEL_INSTALL_METHOD or 'auto'.

.PARAMETER AutoInstall
    Install opentunnel automatically when missing. Default: OPENTUNNEL_AUTO_INSTALL
    is not '0'/'false' (enabled by default for this helper).

.EXAMPLE
    ./powershell/share/share-opentunnel.ps1

.EXAMPLE
    ./powershell/share/share-opentunnel.ps1 -Port 8181 -RouteName my-phoenix

.EXAMPLE
    $env:PHOENIX_SHARE_PORT='8181'; ./powershell/share/share-opentunnel.ps1
#>
[CmdletBinding()]
param(
    [ValidateSet('start', 'stop', 'status', 'install')]
    [string]$Action = 'start',
    [int]$Port = 0,
    [string]$LocalHost = '',
    [string]$RouteName = '',
    [string]$OpenTunnelBin = '',
    [ValidateSet('auto', 'npm', 'cargo', 'npx')]
    [string]$InstallMethod = 'auto',
    [Nullable[bool]]$AutoInstall = $null
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot 'OpenTunnel.Defaults.ps1')

function Get-OptionalEnv([string]$Name) {
    $v = [Environment]::GetEnvironmentVariable($Name)
    if ([string]::IsNullOrWhiteSpace($v)) { return '' }
    return ([string]$v).Trim()
}

function Get-BoolEnv([string]$Name, [bool]$Default) {
    $v = Get-OptionalEnv $Name
    if ([string]::IsNullOrWhiteSpace($v)) { return $Default }
    return $v -notin @('0', 'false', 'False', 'no', 'No', 'off', 'OFF')
}

# ---- Resolve dynamic config (all optional overrides) ----
if ($Port -le 0) {
    $envPort = Get-OptionalEnv 'PHOENIX_SHARE_PORT'
    if (-not $envPort) { $envPort = Get-OptionalEnv 'PHOENIX_PORT' }
    if ($envPort) { $Port = [int]$envPort } else { $Port = [int]$script:PhoenixPort }
}
if ($Port -lt 1 -or $Port -gt 65535) { throw "Port must be between 1 and 65535. Got: $Port" }

if ([string]::IsNullOrWhiteSpace($LocalHost)) {
    $LocalHost = Get-OptionalEnv 'PHOENIX_SHARE_HOST'
    if (-not $LocalHost) { $LocalHost = [string]$script:PhoenixHost }
}

if ([string]::IsNullOrWhiteSpace($RouteName)) {
    $RouteName = Get-OptionalEnv 'OPENTUNNEL_ROUTE_NAME'
}

if ([string]::IsNullOrWhiteSpace($OpenTunnelBin)) {
    $OpenTunnelBin = Get-OptionalEnv 'OPENTUNNEL_BIN'
    if (-not $OpenTunnelBin) { $OpenTunnelBin = 'opentunnel' }
}

if ($InstallMethod -eq 'auto') {
    $envMethod = Get-OptionalEnv 'OPENTUNNEL_INSTALL_METHOD'
    if ($envMethod) { $InstallMethod = $envMethod }
}

if ($null -eq $AutoInstall) {
    $AutoInstall = Get-BoolEnv 'OPENTUNNEL_AUTO_INSTALL' $true
}

$LocalUrl = Get-OptionalEnv 'PHOENIX_SHARE_LOCAL_URL'
if (-not $LocalUrl) { $LocalUrl = "http://$($LocalHost):$Port" }

function Test-CommandAvailable([string]$Name) {
    try {
        return $null -ne (Get-Command $Name -ErrorAction Stop)
    } catch {
        return $false
    }
}

function Test-OpenTunnel([string]$Bin) {
    return Test-CommandAvailable $Bin
}

function Invoke-OpenTunnel([string[]]$Arguments) {
    # If user configured npx mode explicitly, run through npx.
    if ($script:UseNpx) {
        & npx -y opentunnel @Arguments
        return $LASTEXITCODE
    }
    & $OpenTunnelBin @Arguments
    return $LASTEXITCODE
}

function Install-OpenTunnel() {
    $method = $InstallMethod
    if ($method -eq 'auto') {
        if (Test-CommandAvailable 'npm') { $method = 'npm' }
        elseif (Test-CommandAvailable 'cargo') { $method = 'cargo' }
        elseif (Test-CommandAvailable 'npx') { $method = 'npx' }
        else { throw 'No opentunnel install method available. Install npm or cargo, or set OPENTUNNEL_BIN.' }
    }

    Write-Host "[share] Installing OpenTunnel via $method..." -ForegroundColor Cyan
    switch ($method) {
        'npm' {
            if (-not (Test-CommandAvailable 'npm')) { throw 'npm not found for OPENTUNNEL_INSTALL_METHOD=npm.' }
            & npm install -g opentunnel
            if ($LASTEXITCODE -ne 0) { throw "npm install -g opentunnel failed with exit code $LASTEXITCODE" }
        }
        'cargo' {
            if (-not (Test-CommandAvailable 'cargo')) { throw 'cargo not found for OPENTUNNEL_INSTALL_METHOD=cargo.' }
            & cargo install opentunnel-cli
            if ($LASTEXITCODE -ne 0) { throw "cargo install opentunnel-cli failed with exit code $LASTEXITCODE" }
        }
        'npx' {
            if (-not (Test-CommandAvailable 'npx')) { throw 'npx not found for OPENTUNNEL_INSTALL_METHOD=npx.' }
            # No persistent install; runtime will use npx.
            $script:UseNpx = $true
            Write-Host '[share] npx mode selected: opentunnel will be downloaded on demand (no global install).' -ForegroundColor Yellow
            return
        }
        default { throw "Unsupported install method: $method" }
    }

    if (-not (Test-OpenTunnel $OpenTunnelBin)) {
        # npm global bin may not be on PATH in current session; warn but continue.
        Write-Host "[share] Install finished but '$OpenTunnelBin' is not on PATH in this session. Open a new terminal or set OPENTUNNEL_BIN." -ForegroundColor Yellow
    }
}

$script:UseNpx = ($InstallMethod -eq 'npx')
if (-not $script:UseNpx -and -not (Test-OpenTunnel $OpenTunnelBin)) {
    if ($Action -eq 'install') {
        Install-OpenTunnel
        Write-Host '[share] OpenTunnel install step completed.' -ForegroundColor Green
        exit 0
    }
    if ($AutoInstall) {
        Install-OpenTunnel
    } else {
        throw "OpenTunnel CLI not found ('$OpenTunnelBin'). Install with: npm install -g opentunnel  (or set OPENTUNNEL_AUTO_INSTALL=1 / OPENTUNNEL_BIN)."
    }
}

# Re-check after install unless npx mode.
if (-not $script:UseNpx -and -not (Test-OpenTunnel $OpenTunnelBin)) {
    # Try npx fallback if available.
    if (Test-CommandAvailable 'npx') {
        Write-Host "[share] '$OpenTunnelBin' not found on PATH; falling back to npx -y opentunnel." -ForegroundColor Yellow
        $script:UseNpx = $true
    } else {
        throw "OpenTunnel CLI not available. Set OPENTUNNEL_BIN or install opentunnel."
    }
}

switch ($Action) {
    'install' {
        Write-Host '[share] OpenTunnel is available.' -ForegroundColor Green
        exit 0
    }
    'status' {
        Write-Host '[share] OpenTunnel status/routes:' -ForegroundColor Cyan
        $code = Invoke-OpenTunnel @('route', 'list')
        exit $code
    }
    'stop' {
        if ([string]::IsNullOrWhiteSpace($RouteName)) {
            throw 'stop requires -RouteName or OPENTUNNEL_ROUTE_NAME (so only the intended route is removed).'
        }
        Write-Host "[share] Removing OpenTunnel route '$RouteName'..." -ForegroundColor Cyan
        $code = Invoke-OpenTunnel @('route', 'remove', $RouteName)
        exit $code
    }
    'start' {
        Write-Host '[share] Phoenix local target:' " $LocalUrl" -ForegroundColor Cyan
        Write-Host '[share] Exposing local port:' " $Port (no code/config changes; optional tunnel only)" -ForegroundColor Cyan
        if ($RouteName) {
            Write-Host "[share] Requested route name: $RouteName" -ForegroundColor Cyan
        } else {
            Write-Host '[share] Route name: random (set OPENTUNNEL_ROUTE_NAME to pick one)' -ForegroundColor DarkGray
        }
        Write-Host '[share] Security note: anyone with the public URL can access the exposed Phoenix UI/API. Stop the tunnel when done.' -ForegroundColor Yellow

        $routeArgs = @('route', 'add', "$Port")
        if ($RouteName) { $routeArgs += @('--name', $RouteName) }

        $code = Invoke-OpenTunnel $routeArgs
        if ($code -ne 0) {
            throw "opentunnel route add failed with exit code $code"
        }

        Write-Host ''
        Write-Host '[share] Tunnel command completed. If a URL was printed above, share it with your friends.' -ForegroundColor Green
        Write-Host '[share] To see routes:    ./scripts/share-opentunnel.ps1 -Action status' -ForegroundColor DarkGray
        Write-Host '[share] To remove route:  ./scripts/share-opentunnel.ps1 -Action stop -RouteName <name>' -ForegroundColor DarkGray
        exit 0
    }
}
