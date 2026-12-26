<#
.SYNOPSIS
    Start a real OpenTunnel (anomalyco/opentunnel.xyz) public URL for Phoenix (Windows-friendly).

.DESCRIPTION
    Uses the official @opentunnel/client Node SDK (cross-platform), so it works on Windows
    even when the opentunnel native CLI has no Windows binary. Optional; does not modify
    Phoenix source code.

.PARAMETER Port
    Local Phoenix port (default: PHOENIX_SHARE_PORT/PHOENIX_PORT/config endpoints.json).

.PARAMETER RouteName
    Route name (default: OPENTUNNEL_ROUTE_NAME or 'phoenix'). Use 'random' for random.

.PARAMETER Api
    OpenTunnel API URL (default: OPENTUNNEL_API or shared default from opentunnel.defaults.json).

.EXAMPLE
    ./powershell/share/start-opentunnel.ps1
#>
[CmdletBinding()]
param(
    [int]$Port = 0,
    [string]$LocalHost = '',
    [string]$RouteName = '',
    [string]$Api = ''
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

if ($Port -le 0) {
    $envPort = Get-OptionalEnv 'PHOENIX_SHARE_PORT'
    if (-not $envPort) { $envPort = Get-OptionalEnv 'PHOENIX_PORT' }
    if ($envPort) { $Port = [int]$envPort } else { $Port = [int]$script:PhoenixPort }
}
if ([string]::IsNullOrWhiteSpace($LocalHost)) {
    $LocalHost = Get-OptionalEnv 'PHOENIX_SHARE_HOST'
    if (-not $LocalHost) { $LocalHost = [string]$script:PhoenixHost }
}
if ([string]::IsNullOrWhiteSpace($RouteName)) { $RouteName = Get-OptionalEnv 'OPENTUNNEL_ROUTE_NAME'; if (-not $RouteName) { $RouteName = 'phoenix' } }
if ([string]::IsNullOrWhiteSpace($Api)) { $Api = Get-OptionalEnv 'OPENTUNNEL_API' }
if ([string]::IsNullOrWhiteSpace($Api)) { $Api = $script:OpenTunnelDefaultApi }

$node = try { Get-Command node -ErrorAction Stop } catch { $null }
if (-not $node) { throw 'Node.js is required for the Windows OpenTunnel SDK helper. Install Node or use cloudflared provider.' }

# Keep tool deps outside the repo to avoid affecting project code.
$toolDir = Join-Path $env:USERPROFILE '.phoenix\tools\opentunnel-share'
New-Item -ItemType Directory -Force -Path $toolDir | Out-Null
$pkgJson = Join-Path $toolDir 'package.json'
if (-not (Test-Path $pkgJson)) {
    @'
{
  "name": "phoenix-opentunnel-share",
  "private": true,
  "type": "module",
  "dependencies": {}
}
'@ | Set-Content -Path $pkgJson -Encoding UTF8
}

$clientPkg = Join-Path $toolDir 'node_modules\@opentunnel\client\package.json'
if (-not (Test-Path $clientPkg)) {
    Write-Host '[opentunnel] Installing @opentunnel/client (one-time, local user tool dir)...' -ForegroundColor Cyan
    Push-Location $toolDir
    try {
        $installOutput = & npm install --silent @opentunnel/client@latest 2>&1 | Out-String
        if ($LASTEXITCODE -ne 0) { throw "npm install @opentunnel/client failed ($LASTEXITCODE): $installOutput" }
    } finally { Pop-Location }
}

$scriptPath = Join-Path $PSScriptRoot 'opentunnel-share.mjs'
if (-not (Test-Path $scriptPath)) { throw "Missing helper script: $scriptPath" }

$env:PHOENIX_SHARE_PORT = "$Port"
$env:PHOENIX_SHARE_HOST = $LocalHost
$env:OPENTUNNEL_ROUTE_NAME = $RouteName
$env:OPENTUNNEL_API = $Api

Write-Host "=== OpenTunnel (anomalyco) full setup ===" -ForegroundColor Cyan
Write-Host "Local target: http://${LocalHost}:$Port"
Write-Host "Route name:   $RouteName (dynamic; set OPENTUNNEL_ROUTE_NAME or -RouteName)"
Write-Host "API:          $Api"
Write-Host "Optional:     set OPENTUNNEL_API for self-hosted server"
Write-Host ""

& node $scriptPath
exit $LASTEXITCODE
