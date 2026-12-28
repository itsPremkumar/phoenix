# Plain-assertion tests for powershell/shared/ShareFrontend.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/shared/ShareFrontend.ps1')



# ---- provider resolution ----
Assert-PhoenixEqual (Resolve-ShareProvider -Provider 'kiri') 'kiri' 'explicit provider'
Assert-PhoenixEqual (Resolve-ShareProvider -Provider '') 'kiri' 'default provider is kiri'
Assert-PhoenixEqual (Resolve-ShareProvider -Provider '' -EnvironmentValue 'Cloudflare') 'cloudflare' 'environment value is normalised'
Assert-PhoenixEqual (Resolve-ShareProvider -Provider 'kiri' -EnvironmentValue 'cloudflare') 'kiri' 'explicit wins over environment'
Assert-PhoenixException { Resolve-ShareProvider -Provider 'ngrok' } 'Unknown share provider' 'unknown provider is refused'

# ---- kiri arguments ----
Assert-PhoenixEqual ((New-KiriShareArguments -Port 8181 -Auth 'secret') -join ' ') 'share 8181 --auth secret' 'port and auth'
Assert-PhoenixEqual ((New-KiriShareArguments -Port 8181 -Auth 'secret' -Name 'phoenix') -join ' ') 'share 8181 --name phoenix --auth secret' 'name is included'
Assert-PhoenixEqual ((New-KiriShareArguments -Port 3000 -NoAuth) -join ' ') 'share 3000' 'NoAuth omits the password'
Assert-PhoenixException { New-KiriShareArguments -Port 8181 } 'Refusing a public link without a password' 'password is required by default'
Assert-PhoenixException { New-KiriShareArguments -Port 0 -NoAuth } 'outside 1..65535' 'port zero is refused'
Assert-PhoenixException { New-KiriShareArguments -Port 70000 -NoAuth } 'outside 1..65535' 'port above range is refused'

# ---- Kiri Share readiness ----
Assert-KiriShareStatus -ExitCode 0 -Output '{"signed_in":true}'
Write-Host 'ok - signed-in status is accepted'
Assert-PhoenixException { Assert-KiriShareStatus -ExitCode 1 -Output '{}' } 'kiri share status failed' 'status command failure is reported'
Assert-PhoenixException { Assert-KiriShareStatus -ExitCode 0 -Output '{"signed_in":false}' } 'Kiri Share is not signed in' 'signed-out status is refused'

# ---- cloudflared URL extraction ----
Assert-PhoenixEqual (Select-CloudflareTunnelUrl -Lines @('starting', 'Your quick Tunnel has been created! Visit it at https://abc-def-ghi.trycloudflare.com')) 'https://abc-def-ghi.trycloudflare.com' 'URL is extracted'
Assert-PhoenixEqual (Select-CloudflareTunnelUrl -Lines @('starting', 'no url yet')) $null 'no URL yet returns null'

# ---- cloudflared path resolution ----
$fixture = Join-Path $env:TEMP ("phoenix-share-test-" + [guid]::NewGuid().ToString('N') + '.exe')
try {
    Set-Content -LiteralPath $fixture -Value 'placeholder'
    Assert-PhoenixEqual (Resolve-CloudflaredPath -ExplicitPath $fixture) $fixture 'explicit path wins'
    Assert-PhoenixEqual (Resolve-CloudflaredPath -EnvironmentValue $fixture) $fixture 'environment path'
    Assert-PhoenixEqual (Resolve-CloudflaredPath -PathCommand $fixture) $fixture 'PATH lookup result'
    Assert-PhoenixException { Resolve-CloudflaredPath } 'cloudflared was not found' 'missing cloudflared is refused'
} finally {
    if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture -Force }
}

Write-Host 'ShareFrontend tests passed'
