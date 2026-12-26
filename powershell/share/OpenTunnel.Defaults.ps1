# Shared OpenTunnel defaults. Dot-source this from opentunnel share scripts:
#   . (Join-Path $PSScriptRoot 'OpenTunnel.Defaults.ps1')
# Single source of truth: opentunnel.defaults.json (next to this file).
$script:OpenTunnelDefaultsPath = Join-Path $PSScriptRoot 'opentunnel.defaults.json'
if (-not (Test-Path -LiteralPath $script:OpenTunnelDefaultsPath)) {
    throw "Missing OpenTunnel defaults: $($script:OpenTunnelDefaultsPath)"
}
$script:OpenTunnelDefaults = Get-Content -LiteralPath $script:OpenTunnelDefaultsPath -Raw | ConvertFrom-Json
$script:OpenTunnelDefaultApi = [string]$script:OpenTunnelDefaults.defaultApi
if ([string]::IsNullOrWhiteSpace($script:OpenTunnelDefaultApi)) {
    throw "OpenTunnel default API is empty in $($script:OpenTunnelDefaultsPath)"
}
