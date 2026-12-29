# Plain-assertion tests for shared environment override readers.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Config.ps1')


$name = 'PHOENIX_TEST_ENV_READER_' + [guid]::NewGuid().ToString('N')
$previousValue = [Environment]::GetEnvironmentVariable($name, 'Process')
try {
    [Environment]::SetEnvironmentVariable($name, $null, 'Process')
    Assert-PhoenixEqual (Get-PhoenixOptionalEnvironmentValue -Name $name) '' 'unset optional environment value is empty'
    Assert-PhoenixEqual (Get-PhoenixBooleanEnvironmentValue -Name $name -Default $false) $false 'unset boolean uses false default'
    Assert-PhoenixEqual (Get-PhoenixBooleanEnvironmentValue -Name $name -Default $true) $true 'unset boolean uses true default'

    [Environment]::SetEnvironmentVariable($name, '  phoenix  ', 'Process')
    Assert-PhoenixEqual (Get-PhoenixOptionalEnvironmentValue -Name $name) 'phoenix' 'optional value is trimmed'
    Assert-PhoenixEqual (Get-PhoenixBooleanEnvironmentValue -Name $name -Default $false) $true 'non-false boolean value is true'

    [Environment]::SetEnvironmentVariable($name, ' FALSE ', 'Process')
    Assert-PhoenixEqual (Get-PhoenixBooleanEnvironmentValue -Name $name -Default $true) $false 'false boolean spelling is case-insensitive'

    [Environment]::SetEnvironmentVariable($name, '   ', 'Process')
    Assert-PhoenixEqual (Get-PhoenixBooleanEnvironmentValue -Name $name -Default $false) $false 'blank boolean uses default'
} finally {
    [Environment]::SetEnvironmentVariable($name, $previousValue, 'Process')
}

$shareSettingsNames = @(
    'PHOENIX_SHARE_PORT',
    'PHOENIX_PORT',
    'PHOENIX_SHARE_HOST',
    'OPENTUNNEL_ROUTE_NAME',
    'PHOENIX_SHARE_LOCAL_URL'
)
$previousShareSettings = @{}
foreach ($settingName in $shareSettingsNames) {
    $previousShareSettings[$settingName] = [Environment]::GetEnvironmentVariable($settingName, 'Process')
    [Environment]::SetEnvironmentVariable($settingName, $null, 'Process')
}
try {
    Assert-PhoenixEqual (Resolve-PhoenixSharePort -Port 4567) 4567 'explicit share port wins'
    [Environment]::SetEnvironmentVariable('PHOENIX_PORT', '4569', 'Process')
    [Environment]::SetEnvironmentVariable('PHOENIX_SHARE_PORT', '4568', 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixSharePort) 4568 'share port override precedes Phoenix port'
    [Environment]::SetEnvironmentVariable('PHOENIX_SHARE_PORT', $null, 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixSharePort) 4569 'Phoenix port is the share port fallback'
    [Environment]::SetEnvironmentVariable('PHOENIX_PORT', $null, 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixSharePort) $script:PhoenixPort 'configured Phoenix port is the final fallback'

    [Environment]::SetEnvironmentVariable('PHOENIX_SHARE_HOST', '  share.example  ', 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixShareHost -LocalHost 'explicit.example') 'explicit.example' 'explicit share host wins'
    Assert-PhoenixEqual (Resolve-PhoenixShareHost) 'share.example' 'share host override is trimmed'
    [Environment]::SetEnvironmentVariable('PHOENIX_SHARE_HOST', $null, 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixShareHost) $script:PhoenixHost 'configured Phoenix host is the fallback'

    [Environment]::SetEnvironmentVariable('OPENTUNNEL_ROUTE_NAME', 'shared-route', 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixShareRouteName -RouteName 'explicit-route') 'explicit-route' 'explicit route name wins'
    Assert-PhoenixEqual (Resolve-PhoenixShareRouteName) 'shared-route' 'route name environment override is read'
    [Environment]::SetEnvironmentVariable('OPENTUNNEL_ROUTE_NAME', $null, 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixShareRouteName -Default 'phoenix') 'phoenix' 'route name default is retained'

    [Environment]::SetEnvironmentVariable('PHOENIX_SHARE_LOCAL_URL', '  http://share.example  ', 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixShareLocalUrl -LocalHost '127.0.0.1' -Port 8181) 'http://share.example' 'local URL override is trimmed'
    [Environment]::SetEnvironmentVariable('PHOENIX_SHARE_LOCAL_URL', $null, 'Process')
    Assert-PhoenixEqual (Resolve-PhoenixShareLocalUrl -LocalHost '127.0.0.1' -Port $script:PhoenixPort) "http://127.0.0.1:$script:PhoenixPort" 'local URL is built from resolved host and port'
} finally {
    foreach ($settingName in $shareSettingsNames) {
        [Environment]::SetEnvironmentVariable($settingName, $previousShareSettings[$settingName], 'Process')
    }
}

Write-Host 'Phoenix.Config tests passed'
