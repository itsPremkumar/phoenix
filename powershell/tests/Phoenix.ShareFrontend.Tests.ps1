# Plain-assertion tests for powershell/shared/ShareFrontend.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/ShareFrontend.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}

function Assert-Throws([scriptblock]$Block, [string]$Pattern, [string]$Label) {
    $message = $null
    try { & $Block } catch { $message = $_.Exception.Message }
    if ($null -eq $message) { throw "ASSERT FAIL [$Label]: expected an error" }
    if ($message -notmatch $Pattern) { throw "ASSERT FAIL [$Label]: '$message' does not match '$Pattern'" }
    Write-Host "ok - $Label"
}

# ---- provider resolution ----
Assert-Equal (Resolve-ShareProvider -Provider 'kiri') 'kiri' 'explicit provider'
Assert-Equal (Resolve-ShareProvider -Provider '') 'kiri' 'default provider is kiri'
Assert-Equal (Resolve-ShareProvider -Provider '' -EnvironmentValue 'Cloudflare') 'cloudflare' 'environment value is normalised'
Assert-Equal (Resolve-ShareProvider -Provider 'kiri' -EnvironmentValue 'cloudflare') 'kiri' 'explicit wins over environment'
Assert-Throws { Resolve-ShareProvider -Provider 'ngrok' } 'Unknown share provider' 'unknown provider is refused'

# ---- kiri arguments ----
Assert-Equal ((New-KiriShareArguments -Port 8181 -Auth 'secret') -join ' ') 'share 8181 --auth secret' 'port and auth'
Assert-Equal ((New-KiriShareArguments -Port 8181 -Auth 'secret' -Name 'phoenix') -join ' ') 'share 8181 --name phoenix --auth secret' 'name is included'
Assert-Equal ((New-KiriShareArguments -Port 3000 -NoAuth) -join ' ') 'share 3000' 'NoAuth omits the password'
Assert-Throws { New-KiriShareArguments -Port 8181 } 'Refusing a public link without a password' 'password is required by default'
Assert-Throws { New-KiriShareArguments -Port 0 -NoAuth } 'outside 1..65535' 'port zero is refused'
Assert-Throws { New-KiriShareArguments -Port 70000 -NoAuth } 'outside 1..65535' 'port above range is refused'

# ---- cloudflared URL extraction ----
Assert-Equal (Select-CloudflareTunnelUrl -Lines @('starting', 'Your quick Tunnel has been created! Visit it at https://abc-def-ghi.trycloudflare.com')) 'https://abc-def-ghi.trycloudflare.com' 'URL is extracted'
Assert-Equal (Select-CloudflareTunnelUrl -Lines @('starting', 'no url yet')) $null 'no URL yet returns null'

# ---- cloudflared path resolution ----
$fixture = Join-Path $env:TEMP ("phoenix-share-test-" + [guid]::NewGuid().ToString('N') + '.exe')
try {
    Set-Content -LiteralPath $fixture -Value 'placeholder'
    Assert-Equal (Resolve-CloudflaredPath -ExplicitPath $fixture) $fixture 'explicit path wins'
    Assert-Equal (Resolve-CloudflaredPath -EnvironmentValue $fixture) $fixture 'environment path'
    Assert-Equal (Resolve-CloudflaredPath -PathCommand $fixture) $fixture 'PATH lookup result'
    Assert-Throws { Resolve-CloudflaredPath } 'cloudflared was not found' 'missing cloudflared is refused'
} finally {
    if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture -Force }
}

Write-Host 'ShareFrontend tests passed'
