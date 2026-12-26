<#
.SYNOPSIS
    Share local Phoenix publicly (free options, no domain required).

.DESCRIPTION
    Optional helper for public sharing. Supports multiple free tunnel providers.
    Does not modify Phoenix source code or runtime defaults.

    Providers:
      - opentunnel  (recommended): anomalyco/opentunnel, blind TLS tunnel, no signup, no domain.
      - cloudflared: Cloudflare Quick Tunnel, no signup, no domain (random trycloudflare URL).

.PARAMETER Action
    check   - detect installed tools / running tunnels / config (default)
    start   - start a public tunnel
    stop    - stop/remove tunnel (provider-specific)
    status  - show provider route/status
    install - install selected provider CLI

.PARAMETER Provider
    auto|opentunnel|cloudflared. Default: PHOENIX_SHARE_PROVIDER or 'auto'.

.PARAMETER Port
    Local Phoenix port. Default: PHOENIX_SHARE_PORT/PHOENIX_PORT/config endpoints.json.

.PARAMETER RouteName
    Optional route/name (opentunnel only). Default: OPENTUNNEL_ROUTE_NAME.

.PARAMETER OpenTunnelBin
    OpenTunnel CLI command/path. Default: OPENTUNNEL_BIN or 'opentunnel'.

.PARAMETER CloudflaredBin
    cloudflared command/path. Default: CLOUDFLARED_BIN or 'cloudflared'.

.PARAMETER InstallMethod
    auto|npm|cargo|npx|winget|download. Default: PHOENIX_SHARE_INSTALL_METHOD or 'auto'.

.PARAMETER AutoInstall
    Auto-install missing CLI when possible. Default: PHOENIX_SHARE_AUTO_INSTALL != '0'.

.EXAMPLE
    ./powershell/share/share-tunnel.ps1 -Action check

.EXAMPLE
    ./powershell/share/share-tunnel.ps1 -Action start -Provider opentunnel

.EXAMPLE
    ./powershell/share/share-tunnel.ps1 -Action start -Provider cloudflared
#>
[CmdletBinding()]
param(
    [ValidateSet('check', 'start', 'stop', 'status', 'install')]
    [string]$Action = 'check',
    [ValidateSet('auto', 'opentunnel', 'cloudflared')]
    [string]$Provider = 'auto',
    [int]$Port = 0,
    [string]$LocalHost = '',
    [string]$RouteName = '',
    [string]$OpenTunnelBin = '',
    [string]$CloudflaredBin = '',
    [ValidateSet('auto', 'npm', 'cargo', 'npx', 'winget', 'download')]
    [string]$InstallMethod = 'auto',
    [Nullable[bool]]$AutoInstall = $null
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')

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
function Get-CommandOrNull([string]$Name) {
    try {
        return Get-Command $Name -ErrorAction Stop
    } catch {
        return $null
    }
}
function Test-CommandAvailable([string]$Name) { return $null -ne (Get-CommandOrNull $Name) }
function Get-ProcessesOrEmpty([string]$Name) {
    try {
        return @(Get-Process -Name $Name -ErrorAction Stop)
    } catch {
        return @()
    }
}

# Resolve dynamic config
if ($Provider -eq 'auto') {
    $p = Get-OptionalEnv 'PHOENIX_SHARE_PROVIDER'
    if ($p) { $Provider = $p }
}
if ($Port -le 0) {
    $envPort = Get-OptionalEnv 'PHOENIX_SHARE_PORT'
    if (-not $envPort) { $envPort = Get-OptionalEnv 'PHOENIX_PORT' }
    if ($envPort) { $Port = [int]$envPort } else { $Port = [int]$script:PhoenixPort }
}
if ($Port -lt 1 -or $Port -gt 65535) { throw "Port must be 1-65535. Got: $Port" }
if ([string]::IsNullOrWhiteSpace($LocalHost)) {
    $LocalHost = Get-OptionalEnv 'PHOENIX_SHARE_HOST'
    if (-not $LocalHost) { $LocalHost = [string]$script:PhoenixHost }
}
if ([string]::IsNullOrWhiteSpace($RouteName)) { $RouteName = Get-OptionalEnv 'OPENTUNNEL_ROUTE_NAME' }
if ([string]::IsNullOrWhiteSpace($OpenTunnelBin)) { $OpenTunnelBin = Get-OptionalEnv 'OPENTUNNEL_BIN'; if (-not $OpenTunnelBin) { $OpenTunnelBin = 'opentunnel' } }
if ([string]::IsNullOrWhiteSpace($CloudflaredBin)) { $CloudflaredBin = Get-OptionalEnv 'CLOUDFLARED_BIN'; if (-not $CloudflaredBin) { $CloudflaredBin = 'cloudflared' } }
# Auto-detect common local install locations (no hardcoded requirement).
if (-not (Test-CommandAvailable $CloudflaredBin)) {
    $cfCandidates = @(
        (Join-Path $env:USERPROFILE '.local\bin\cloudflared.exe'),
        (Join-Path $env:USERPROFILE '.local\bin\cloudflared')
    )
    if ($env:ProgramFiles) {
        $cfCandidates += (Join-Path $env:ProgramFiles 'cloudflared\cloudflared.exe')
    }
    if (${env:ProgramFiles(x86)}) {
        $cfCandidates += (Join-Path ${env:ProgramFiles(x86)} 'cloudflared\cloudflared.exe')
    }
    foreach ($c in $cfCandidates) { if (Test-Path -LiteralPath $c) { $CloudflaredBin = $c; break } }
}
if ($InstallMethod -eq 'auto') { $m = Get-OptionalEnv 'PHOENIX_SHARE_INSTALL_METHOD'; if ($m) { $InstallMethod = $m } }
if ($null -eq $AutoInstall) { $AutoInstall = Get-BoolEnv 'PHOENIX_SHARE_AUTO_INSTALL' $true }

$LocalUrl = Get-OptionalEnv 'PHOENIX_SHARE_LOCAL_URL'
if (-not $LocalUrl) { $LocalUrl = "http://$($LocalHost):$Port" }

function Get-ProviderState {
    $otCmd = Get-CommandOrNull $OpenTunnelBin
    $cfCmd = Get-CommandOrNull $CloudflaredBin
    $otProc = Get-ProcessesOrEmpty 'opentunnel'
    $cfProc = Get-ProcessesOrEmpty 'cloudflared'
    $cfConfig = Join-Path $env:USERPROFILE '.cloudflared'
    [pscustomobject]@{
        OpenTunnelInstalled = $null -ne $otCmd
        OpenTunnelPath      = if ($otCmd) { $otCmd.Source } else { '' }
        OpenTunnelRunning   = $otProc.Count -gt 0
        CloudflaredInstalled= $null -ne $cfCmd
        CloudflaredPath     = if ($cfCmd) { $cfCmd.Source } else { '' }
        CloudflaredRunning  = $cfProc.Count -gt 0
        CloudflaredConfigDir= (Test-Path $cfConfig)
        CloudflaredConfigPath = $cfConfig
    }
}

function Show-Check {
    $s = Get-ProviderState
    Write-Host '=== Phoenix share/tunnel check (read-only) ===' -ForegroundColor Cyan
    Write-Host "Local Phoenix target: $LocalUrl"
    Write-Host "Configured Phoenix port (endpoints.json/env): $script:PhoenixPort"
    Write-Host ''
    Write-Host "OpenTunnel (anomalyco, recommended):"
    Write-Host "  installed: $($s.OpenTunnelInstalled)  $($s.OpenTunnelPath)"
    Write-Host "  running:   $($s.OpenTunnelRunning)"
    Write-Host "Cloudflare cloudflared:"
    Write-Host "  installed: $($s.CloudflaredInstalled)  $($s.CloudflaredPath)"
    Write-Host "  running:   $($s.CloudflaredRunning)"
    Write-Host "  config dir (~/.cloudflared): $($s.CloudflaredConfigDir)  $($s.CloudflaredConfigPath)"
    $tokenNames = @('CLOUDFLARE_TUNNEL_TOKEN','CF_TUNNEL_TOKEN','TUNNEL_TOKEN','OPENTUNNEL_API')
    foreach ($n in $tokenNames) {
        $v = Get-OptionalEnv $n
        $set = -not [string]::IsNullOrWhiteSpace($v)
        Write-Host "  env $n set: $set"
    }
    Write-Host ''
    if (-not $s.OpenTunnelInstalled -and -not $s.CloudflaredInstalled) {
        Write-Host 'No tunnel CLI found. Recommended (free, no domain/signup): OpenTunnel.' -ForegroundColor Yellow
        Write-Host '  Install: npm install -g opentunnel' -ForegroundColor Yellow
        Write-Host '  Or run:  ./scripts/share-tunnel.ps1 -Action start -Provider opentunnel' -ForegroundColor Yellow
    }
    if ($s.CloudflaredInstalled -and -not $s.CloudflaredRunning) {
        Write-Host 'cloudflared is installed but not running. For a quick public URL (no account):' -ForegroundColor DarkGray
        Write-Host "  cloudflared tunnel --url $LocalUrl" -ForegroundColor DarkGray
    }
    if ($s.OpenTunnelInstalled) {
        Write-Host 'OpenTunnel installed. To expose Phoenix:' -ForegroundColor DarkGray
        Write-Host "  opentunnel route add $Port" -ForegroundColor DarkGray
    }
}

function Install-OpenTunnelCli {
    $method = $InstallMethod
    if ($method -eq 'auto') {
        if (Test-CommandAvailable 'npm') { $method = 'npm' }
        elseif (Test-CommandAvailable 'cargo') { $method = 'cargo' }
        elseif (Test-CommandAvailable 'npx') { $method = 'npx' }
        else { throw 'No install method found (need npm/cargo/npx).' }
    }
    Write-Host "[share] Installing OpenTunnel via $method..." -ForegroundColor Cyan
    switch ($method) {
        'npm' { & npm install -g opentunnel; if ($LASTEXITCODE -ne 0) { throw "npm install failed ($LASTEXITCODE)" } }
        'cargo' { & cargo install opentunnel-cli; if ($LASTEXITCODE -ne 0) { throw "cargo install failed ($LASTEXITCODE)" } }
        'npx' { $script:UseNpx = $true; Write-Host '[share] Using npx (no global install).' -ForegroundColor Yellow }
        default { throw "Install method '$method' not supported for opentunnel. Use npm/cargo/npx." }
    }
}

function Install-CloudflaredCli {
    $method = $InstallMethod
    if ($method -eq 'auto') {
        if (Test-CommandAvailable 'winget') { $method = 'winget' }
        else { throw 'No auto install method for cloudflared found. Install manually: winget install --id Cloudflare.cloudflared' }
    }
    Write-Host "[share] Installing cloudflared via $method..." -ForegroundColor Cyan
    switch ($method) {
        'winget' { & winget install --id Cloudflare.cloudflared --accept-source-agreements --accept-package-agreements; if ($LASTEXITCODE -ne 0) { throw "winget install failed ($LASTEXITCODE)" } }
        default { throw "Install method '$method' not supported for cloudflared. Use winget or install manually." }
    }
}

$script:UseNpx = $false

function Initialize-Provider([string]$p) {
    if ($p -eq 'opentunnel') {
        if ($InstallMethod -eq 'npx') { $script:UseNpx = $true; return }
        if (-not (Test-CommandAvailable $OpenTunnelBin)) {
            if ($AutoInstall) { Install-OpenTunnelCli } else { throw "opentunnel not found. Install: npm install -g opentunnel" }
            if (-not $script:UseNpx -and -not (Test-CommandAvailable $OpenTunnelBin) -and (Test-CommandAvailable 'npx')) { $script:UseNpx = $true; Write-Host '[share] Falling back to npx -y opentunnel.' -ForegroundColor Yellow }
        }
    } elseif ($p -eq 'cloudflared') {
        if (-not (Test-CommandAvailable $CloudflaredBin)) {
            if ($AutoInstall) { Install-CloudflaredCli } else { throw "cloudflared not found. Install: winget install --id Cloudflare.cloudflared" }
        }
        if (-not (Test-CommandAvailable $CloudflaredBin)) { throw 'cloudflared still not found after install. Open a new terminal or set CLOUDFLARED_BIN.' }
    }
}

function Invoke-OpenTunnel([string[]]$Arguments) {
    if ($script:UseNpx) { & npx -y opentunnel @Arguments; return $LASTEXITCODE }
    & $OpenTunnelBin @Arguments; return $LASTEXITCODE
}

function Resolve-ProviderForStart {
    if ($Provider -ne 'auto') { return $Provider }
    $s = Get-ProviderState
    if ($s.OpenTunnelInstalled) { return 'opentunnel' }
    if ($s.CloudflaredInstalled) { return 'cloudflared' }
    # prefer opentunnel (recommended) for auto-install
    return 'opentunnel'
}

if ($Action -eq 'check') { Show-Check; exit 0 }

$selected = Resolve-ProviderForStart
if ($Action -eq 'install') {
    if ($Provider -eq 'auto') {
        # install recommended default
        Initialize-Provider 'opentunnel'
        Write-Host '[share] OpenTunnel install/check complete.' -ForegroundColor Green
        exit 0
    }
    Initialize-Provider $Provider
    Write-Host "[share] $Provider install/check complete." -ForegroundColor Green
    exit 0
}

Initialize-Provider $selected

switch ($Action) {
    'status' {
        if ($selected -eq 'cloudflared') {
            $p = Get-ProcessesOrEmpty 'cloudflared'
            if ($p.Count -gt 0) { $p | Select-Object Id,ProcessName,StartTime,Path | Format-Table -AutoSize }
            else { Write-Host 'cloudflared is not running.' -ForegroundColor Yellow }
            exit 0
        } else {
            $code = Invoke-OpenTunnel @('route', 'list')
            exit $code
        }
    }
    'stop' {
        if ($selected -eq 'cloudflared') {
            $p = Get-ProcessesOrEmpty 'cloudflared'
            if ($p.Count -eq 0) { Write-Host 'cloudflared is not running.' -ForegroundColor Yellow; exit 0 }
            $p | Stop-Process -Force
            Write-Host 'Stopped cloudflared process(es).' -ForegroundColor Green
            exit 0
        } else {
            if ([string]::IsNullOrWhiteSpace($RouteName)) { throw 'stop for opentunnel requires -RouteName or OPENTUNNEL_ROUTE_NAME.' }
            $code = Invoke-OpenTunnel @('route', 'remove', $RouteName)
            exit $code
        }
    }
    'start' {
        Write-Host "=== Phoenix public share (optional) ===" -ForegroundColor Cyan
        Write-Host "Provider:      $selected"
        Write-Host "Local target:  $LocalUrl"
        Write-Host "Local port:    $Port"
        Write-Host "Config source: config/endpoints.json + env overrides (dynamic)"
        Write-Host "Code changes:  none (external tunnel only)"
        Write-Host ''
        Write-Host 'Security: anyone with the public URL can access exposed Phoenix. Share only with trusted people and stop when done.' -ForegroundColor Yellow
        Write-Host ''

        if ($selected -eq 'cloudflared') {
            Write-Host "[share] Starting Cloudflare Quick Tunnel (no account/domain). Press Ctrl+C to stop." -ForegroundColor Cyan
            & $CloudflaredBin tunnel --url $LocalUrl
            exit $LASTEXITCODE
        }

        # opentunnel
        # Windows-friendly fallback: official @opentunnel/client SDK helper (works when native CLI is unavailable).
        $node = Get-CommandOrNull 'node'
        $sdkHelper = Join-Path $PSScriptRoot 'start-opentunnel.ps1'
        $nativeWorks = $true
        if (-not $script:UseNpx -and (Test-CommandAvailable $OpenTunnelBin)) {
            # npm shim on Windows may be present but broken (no native binary in release).
            $probe = & $OpenTunnelBin --version 2>&1 | Out-String
            if ($LASTEXITCODE -ne 0 -or $probe -match 'failed to install the right opentunnel CLI package') { $nativeWorks = $false }
        }
        if (-not $nativeWorks -and $node -and (Test-Path $sdkHelper)) {
            Write-Host "[share] Native OpenTunnel CLI unavailable on this platform; using official Node SDK helper (full end-to-end)." -ForegroundColor Yellow
            $sdkArgs = @('-Port', "$Port")
            if ($LocalHost) { $sdkArgs += @('-LocalHost', $LocalHost) }
            if ($RouteName) { $sdkArgs += @('-RouteName', $RouteName) }
            & $sdkHelper @sdkArgs
            exit $LASTEXITCODE
        }

        $routeArgs = @('route', 'add', "$Port")
        if ($RouteName) { $routeArgs += @('--name', $RouteName) }
        Write-Host "[share] Starting OpenTunnel route..." -ForegroundColor Cyan
        $code = Invoke-OpenTunnel $routeArgs
        if ($code -ne 0) { throw "opentunnel route add failed ($code)" }
        Write-Host ''
        Write-Host '[share] Done. If a URL was printed above, share it with friends.' -ForegroundColor Green
        Write-Host "[share] Status:  ./scripts/share-tunnel.ps1 -Action status -Provider opentunnel" -ForegroundColor DarkGray
        Write-Host "[share] Stop:    ./scripts/share-tunnel.ps1 -Action stop -Provider opentunnel -RouteName <name>" -ForegroundColor DarkGray
        exit 0
    }
}
