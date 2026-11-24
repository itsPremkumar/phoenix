# Shared Phoenix constants. Dot-source this file from a repository script:
#
#   . (Join-Path $PSScriptRoot 'config.ps1')          # from scripts/
#   . (Join-Path $PSScriptRoot 'scripts/config.ps1')  # from the repo root
#
# It reads the single sources of truth in config/endpoints.json and
# config/versions.json. Ports, versions and the build target directory are never
# duplicated here, so changing config changes every script that dot-sources it.
# This file intentionally does not change the caller's preferences or location.

$script:RepoRoot = Split-Path -Parent $PSScriptRoot
$script:EndpointsPath = Join-Path $script:RepoRoot 'config/endpoints.json'
$script:VersionsPath = Join-Path $script:RepoRoot 'config/versions.json'

if (-not (Test-Path -LiteralPath $script:EndpointsPath)) {
    throw "Missing endpoint configuration: $($script:EndpointsPath)"
}
if (-not (Test-Path -LiteralPath $script:VersionsPath)) {
    throw "Missing version configuration: $($script:VersionsPath)"
}

$script:Endpoints = Get-Content -LiteralPath $script:EndpointsPath -Raw | ConvertFrom-Json
$script:Versions = Get-Content -LiteralPath $script:VersionsPath -Raw | ConvertFrom-Json

# Loopback host and ports, straight from config/endpoints.json.
$script:PhoenixHost = [string]$script:Endpoints.host
$script:PhoenixPort = [int]$script:Endpoints.phoenix
$script:DevUiPort = [int]$script:Endpoints.dev_ui
$script:SurrealPort = [int]$script:Endpoints.surreal
$script:OllamaPort = [int]$script:Endpoints.ollama
$script:LmStudioPort = [int]$script:Endpoints.lm_studio
$script:VllmPort = [int]$script:Endpoints.vllm
$script:PeerHintsPort = [int]$script:Endpoints.peer_hints
$script:OtlpPort = [int]$script:Endpoints.otlp

# Pinned tool versions, straight from config/versions.json.
$script:NodeVersion = [string]$script:Versions.node
$script:RustVersion = [string]$script:Versions.rust
$script:PnpmVersion = [string]$script:Versions.pnpm
$script:SurrealVersion = [string]$script:Versions.surrealdb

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
