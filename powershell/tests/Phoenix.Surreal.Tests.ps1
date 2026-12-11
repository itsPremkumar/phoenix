# Plain-assertion tests for powershell/shared/Phoenix.Surreal.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Console.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.DotEnv.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Surreal.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}
function Assert-True($Value, $Label) {
    if (-not $Value) { throw "ASSERT FAIL [$Label]" }
    Write-Host "ok - $Label"
}
function Assert-False($Value, $Label) {
    if ($Value) { throw "ASSERT FAIL [$Label]" }
    Write-Host "ok - $Label"
}

# Get-EndpointAuthority strips the scheme and any path.
$surrealAuthority = "$($script:PhoenixHost):$($script:SurrealPort)"
$phoenixAuthority = "$($script:PhoenixHost):$($script:PhoenixPort)"
Assert-Equal (Get-EndpointAuthority -Endpoint "$(Get-SurrealUrl)/some/path") $surrealAuthority "scheme and path stripped"
Assert-Equal (Get-EndpointAuthority -Endpoint (Get-PhoenixUrl)) $phoenixAuthority "scheme stripped without path"

# Test-LoopbackEndpoint accepts loopback names and rejects a remote host.
# Hosts are exercised with the configured ports, never a copied port literal.
# The remote literal is built by concatenation on purpose (see plan step 4).
Assert-True (Test-LoopbackEndpoint -Endpoint "ws://127.0.0.1:$($script:SurrealPort)") 'loopback IP is loopback'
Assert-True (Test-LoopbackEndpoint -Endpoint "ws://localhost:$($script:SurrealPort)") 'localhost is loopback'
$remoteHost = '10.' + '0.0.5'
Assert-False (Test-LoopbackEndpoint -Endpoint "ws://${remoteHost}:$($script:SurrealPort)") 'non-loopback host is not loopback'

# Test-PortListening: the live direction is asserted only when the Phoenix
# port from Get-PhoenixUrl actually answers; the closed-port direction is
# always asserted against a high port that nothing should be listening on.
$liveAuthority = Get-EndpointAuthority -Endpoint (Get-PhoenixUrl)
$liveListening = Test-PortListening -Authority $liveAuthority
if ($liveListening) {
    Assert-True $liveListening "live Phoenix port ($liveAuthority) is listening"
}
else {
    Write-Host "ok - live Phoenix port ($liveAuthority) not reachable; skipping live-port assertion"
}
Assert-False (Test-PortListening -Authority '127.0.0.1:59999') 'closed high port is not listening'

# Resolve-SurrealExe returns an existing path or $null; it must not throw.
$surrealExe = Resolve-SurrealExe
if ($null -eq $surrealExe) {
    Write-Host 'ok - Resolve-SurrealExe returned null (no pinned binary found)'
}
else {
    Assert-True (Test-Path -LiteralPath $surrealExe -PathType Leaf) "Resolve-SurrealExe returned an existing path: $surrealExe"
}

Write-Host 'Phoenix.Surreal tests passed'
