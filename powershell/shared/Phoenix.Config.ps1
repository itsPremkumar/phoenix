# Shared Phoenix constants. Dot-source this file from a repository script:
#
#   . (Join-Path $PSScriptRoot 'powershell/shared/Phoenix.Config.ps1')  # from the repo root
#   . (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')          # from powershell/<area>/
#
# The legacy path scripts/config.ps1 is a compatibility shim forwarding here.
#
# It reads the single sources of truth in config/endpoints.json and
# config/versions.json. Ports, versions and the build target directory are never
# duplicated here, so changing config changes every script that dot-sources it.
# This file intentionally does not change the caller's preferences or location.

# Resolve the repository root by walking up from this file until the config
# directory is found, so the file works from its canonical home
# (powershell/shared/) and from the legacy scripts/ shim alike.
$script:RepoRoot = $PSScriptRoot
while (-not (Test-Path -LiteralPath (Join-Path $script:RepoRoot 'config/endpoints.json'))) {
    $parent = Split-Path -Parent $script:RepoRoot
    if ([string]::IsNullOrWhiteSpace($parent) -or $parent -eq $script:RepoRoot) { break }
    $script:RepoRoot = $parent
}
# `*_FILE` are the names the Rust resolvers honour; accept the older short
# names as aliases so scripts and the binary cannot silently read different
# configuration files.
$endpointsOverride = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_ENDPOINTS_FILE)) { $env:PHOENIX_ENDPOINTS_FILE } elseif (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_ENDPOINTS)) { $env:PHOENIX_ENDPOINTS } else { '' }
$versionsOverride = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_VERSIONS_FILE)) { $env:PHOENIX_VERSIONS_FILE } elseif (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_VERSIONS)) { $env:PHOENIX_VERSIONS } else { '' }
$script:EndpointsPath = if ($endpointsOverride) { [string]$endpointsOverride } else { Join-Path $script:RepoRoot 'config/endpoints.json' }
$script:VersionsPath = if ($versionsOverride) { [string]$versionsOverride } else { Join-Path $script:RepoRoot 'config/versions.json' }

if (-not (Test-Path -LiteralPath $script:EndpointsPath)) {
    throw "Missing endpoint configuration: $($script:EndpointsPath)"
}
if (-not (Test-Path -LiteralPath $script:VersionsPath)) {
    throw "Missing version configuration: $($script:VersionsPath)"
}

$script:Endpoints = Get-Content -LiteralPath $script:EndpointsPath -Raw | ConvertFrom-Json
$script:Versions = Get-Content -LiteralPath $script:VersionsPath -Raw | ConvertFrom-Json

# Loopback host and ports from config/endpoints.json, with the same
# environment overrides the Rust resolver applies on top of that file.
$script:PhoenixHost = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_HOST)) { ([string]$env:PHOENIX_HOST).Trim() } else { [string]$script:Endpoints.host }
$script:PhoenixPort = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_PORT)) { [int]$env:PHOENIX_PORT } else { [int]$script:Endpoints.phoenix }
$script:DevUiPort = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_DEV_UI_PORT)) { [int]$env:PHOENIX_DEV_UI_PORT } else { [int]$script:Endpoints.dev_ui }
$script:SurrealPort = if (-not [string]::IsNullOrWhiteSpace($env:SURREAL_PORT)) { [int]$env:SURREAL_PORT } else { [int]$script:Endpoints.surreal }
$script:OllamaPort = if (-not [string]::IsNullOrWhiteSpace($env:OLLAMA_PORT)) { [int]$env:OLLAMA_PORT } else { [int]$script:Endpoints.ollama }
$script:LmStudioPort = if (-not [string]::IsNullOrWhiteSpace($env:LM_STUDIO_PORT)) { [int]$env:LM_STUDIO_PORT } else { [int]$script:Endpoints.lm_studio }
$vllmOverride = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_VLLM_PORT)) { $env:PHOENIX_VLLM_PORT } elseif (-not [string]::IsNullOrWhiteSpace($env:VLLM_PORT)) { $env:VLLM_PORT } else { '' }
$script:VllmPort = if ($vllmOverride) { [int]$vllmOverride } else { [int]$script:Endpoints.vllm }
$script:PeerHintsPort = if (-not [string]::IsNullOrWhiteSpace($env:PEER_HINTS_PORT)) { [int]$env:PEER_HINTS_PORT } else { [int]$script:Endpoints.peer_hints }
$script:OtlpPort = if (-not [string]::IsNullOrWhiteSpace($env:OTLP_PORT)) { [int]$env:OTLP_PORT } else { [int]$script:Endpoints.otlp }

# Fail closed: a missing/malformed value used to cast to 0 and produce a URL
# pointing at an unusable port.
if ([string]::IsNullOrWhiteSpace($script:PhoenixHost)) {
  throw 'Phoenix host is empty. Set PHOENIX_HOST or fix config/endpoints.json.'
}
foreach ($entry in @(@('PhoenixPort', $script:PhoenixPort), @('DevUiPort', $script:DevUiPort), @('SurrealPort', $script:SurrealPort), @('OllamaPort', $script:OllamaPort), @('LmStudioPort', $script:LmStudioPort), @('VllmPort', $script:VllmPort), @('PeerHintsPort', $script:PeerHintsPort), @('OtlpPort', $script:OtlpPort))) {
  if ($entry[1] -lt 1 -or $entry[1] -gt 65535) {
    throw "$($entry[0]) is $($entry[1]); TCP ports must be in 1..65535"
  }
}

# Pinned tool versions from config/versions.json, with the same PHOENIX_*_VERSION
# overrides the Rust resolver honours.
$script:NodeVersion = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_NODE_VERSION)) { ([string]$env:PHOENIX_NODE_VERSION).Trim() } else { [string]$script:Versions.node }
$script:BunVersion = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_BUN_VERSION)) { ([string]$env:PHOENIX_BUN_VERSION).Trim() } else { [string]$script:Versions.bun }
$script:RustVersion = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_RUST_VERSION)) { ([string]$env:PHOENIX_RUST_VERSION).Trim() } else { [string]$script:Versions.rust }
$script:SurrealVersion = if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_SURREALDB_VERSION)) { ([string]$env:PHOENIX_SURREALDB_VERSION).Trim() } else { [string]$script:Versions.surrealdb }
foreach ($entry in @(@('NodeVersion', $script:NodeVersion), @('BunVersion', $script:BunVersion), @('RustVersion', $script:RustVersion), @('SurrealVersion', $script:SurrealVersion))) {
  if ([string]::IsNullOrWhiteSpace($entry[1])) { throw "$($entry[0]) is empty; fix config/versions.json or its PHOENIX_*_VERSION override" }
}

# Environment-value readers used by scripts with optional overrides. Keep the
# blank-value and boolean parsing rules consistent across those callers.
function Get-PhoenixOptionalEnvironmentValue {
    param([Parameter(Mandatory)][string]$Name)
    $value = [Environment]::GetEnvironmentVariable($Name)
    if ([string]::IsNullOrWhiteSpace($value)) { return '' }
    return ([string]$value).Trim()
}

function Get-PhoenixBooleanEnvironmentValue {
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][bool]$Default
    )
    $value = Get-PhoenixOptionalEnvironmentValue -Name $Name
    if ([string]::IsNullOrWhiteSpace($value)) { return $Default }
    return $value -notin @('0', 'false', 'False', 'no', 'No', 'off', 'OFF')
}

function Resolve-PhoenixSharePort {
    param([int]$Port = 0)
    if ($Port -gt 0) { return $Port }
    $configuredPort = Get-PhoenixOptionalEnvironmentValue -Name 'PHOENIX_SHARE_PORT'
    if (-not $configuredPort) { $configuredPort = Get-PhoenixOptionalEnvironmentValue -Name 'PHOENIX_PORT' }
    if ($configuredPort) { return [int]$configuredPort }
    return $script:PhoenixPort
}

function Resolve-PhoenixShareHost {
    param([string]$LocalHost = '')
    if (-not [string]::IsNullOrWhiteSpace($LocalHost)) { return $LocalHost }
    $configuredHost = Get-PhoenixOptionalEnvironmentValue -Name 'PHOENIX_SHARE_HOST'
    if ($configuredHost) { return $configuredHost }
    return $script:PhoenixHost
}

function Resolve-PhoenixShareRouteName {
    param([string]$RouteName = '', [string]$Default = '')
    if (-not [string]::IsNullOrWhiteSpace($RouteName)) { return $RouteName }
    $configuredName = Get-PhoenixOptionalEnvironmentValue -Name 'OPENTUNNEL_ROUTE_NAME'
    if ($configuredName) { return $configuredName }
    return $Default
}

function Resolve-PhoenixShareLocalUrl {
    param([string]$LocalUrl = '', [string]$LocalHost, [int]$Port)
    if (-not [string]::IsNullOrWhiteSpace($LocalUrl)) { return $LocalUrl }
    $configuredUrl = Get-PhoenixOptionalEnvironmentValue -Name 'PHOENIX_SHARE_LOCAL_URL'
    if ($configuredUrl) { return $configuredUrl }
    return "http://$($LocalHost):$Port"
}

# URL helpers. Each one derives its scheme, host and port from the config file.
function Get-PhoenixUrl {
    "http://$($script:PhoenixHost):$($script:PhoenixPort)"
}

function Get-SurrealUrl {
    "ws://$($script:PhoenixHost):$($script:SurrealPort)"
}

function Get-DevUiUrl {
    "http://$($script:PhoenixHost):$($script:DevUiPort)"
}

function Get-OllamaUrl {
    "http://$($script:PhoenixHost):$($script:OllamaPort)"
}

# The one canonical health URL. Use this instead of typing a host/port pair.
function Get-PhoenixHealthUrl {
    "$(Get-PhoenixUrl)/api/health"
}

# Readiness uses the same host as the health check. Callers that run a service
# on a non-default port can pass it explicitly (the tray host does this).
function Get-PhoenixReadyUrl {
    param([int]$Port = $script:PhoenixPort)
    "http://$($script:PhoenixHost):$Port/api/ready"
}

# Cargo's target directory: an explicit operator override, otherwise a
# space-free directory under the system temp folder. Never a drive-root path.
$tempRoot = if ($env:TEMP) { $env:TEMP } else { [System.IO.Path]::GetTempPath() }
$script:TargetDir = if ($env:PHOENIX_TARGET_DIR) {
    [string]$env:PHOENIX_TARGET_DIR
} else {
    Join-Path $tempRoot 'phoenix-target'
}

# Scheduled-task name for the Windows service install.
$script:PhoenixScheduledTaskName = 'com.phoenix.agent'

# Default path to the SurrealDB store password file used by local scripts.
function Get-PhoenixStorePassPath {
    if ($env:APPDATA) {
        return (Join-Path $env:APPDATA 'phoenix\store.pass')
    }
    return (Join-Path $HOME '.config/phoenix/store.pass')
}

# Test-only SurrealDB port: env override, then config/endpoints.json, then the
# canonical default (18000). Kept here so build/test scripts do not duplicate
# the fallback literal.
function Get-TestSurrealPort {
    $configuredPort = [Environment]::GetEnvironmentVariable('PHOENIX_TEST_SURREAL_PORT')
    if (-not [string]::IsNullOrWhiteSpace($configuredPort)) {
        return [int]$configuredPort
    }
    if ($null -ne $script:Endpoints -and $script:Endpoints.PSObject.Properties['test_surreal']) {
        return [int]$script:Endpoints.test_surreal
    }
    return 18000
}
