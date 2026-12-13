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

# The CLI import/export speak HTTP even when the store endpoint is ws(s).
Assert-Equal (ConvertTo-SurrealHttpEndpoint -Endpoint 'ws://127.0.0.1:8000') 'http://127.0.0.1:8000' 'ws endpoint becomes http'
Assert-Equal (ConvertTo-SurrealHttpEndpoint -Endpoint 'wss://db.example.com:8443') 'https://db.example.com:8443' 'wss endpoint becomes https'
Assert-Equal (ConvertTo-SurrealHttpEndpoint -Endpoint 'http://127.0.0.1:8000/some/path?q=1#frag') 'http://127.0.0.1:8000' 'path, query and fragment are cleared'
$badEndpoint = $null
try { ConvertTo-SurrealHttpEndpoint -Endpoint 'not a uri' } catch { $badEndpoint = $_.Exception.Message }
Assert-True ($badEndpoint -match 'absolute URI') 'a relative endpoint is rejected'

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

# The pinned component is authoritative. A copy in Program Files (or on PATH)
# must never be returned for a different version.
$fixtureRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("phoenix-surreal-" + [guid]::NewGuid().ToString('N'))
$originalUserProfile = $env:USERPROFILE
$originalProgramFiles = $env:ProgramFiles
try {
    $componentDir = Join-Path $fixtureRoot ".surrealdb/components/db/$($script:SurrealVersion)"
    New-Item -ItemType Directory -Force -Path $componentDir | Out-Null
    $pinnedExe = Join-Path $componentDir 'surreal-db.exe'
    New-Item -ItemType File -Path $pinnedExe | Out-Null
    $env:USERPROFILE = $fixtureRoot
    Assert-Equal (Resolve-SurrealExe) $pinnedExe 'Resolve-SurrealExe returns the pinned component binary'

    Remove-Item -LiteralPath $pinnedExe -Force
    $unpinnedDir = Join-Path $fixtureRoot 'Program Files/SurrealDB'
    New-Item -ItemType Directory -Force -Path $unpinnedDir | Out-Null
    New-Item -ItemType File -Path (Join-Path $unpinnedDir 'surreal.exe') | Out-Null
    $env:ProgramFiles = Join-Path $fixtureRoot 'Program Files'
    Assert-True ($null -eq (Resolve-SurrealExe)) 'Resolve-SurrealExe ignores unpinned copies elsewhere'

    $missingMessage = $null
    try { $resolved = Assert-SurrealExe } catch { $missingMessage = $_.Exception.Message }
    Assert-True ($missingMessage -match 'install-surrealdb') 'Assert-SurrealExe explains how to install the pinned component'
}
finally {
    $env:USERPROFILE = $originalUserProfile
    $env:ProgramFiles = $originalProgramFiles
    Remove-Item -LiteralPath $fixtureRoot -Recurse -Force
}

# Version comparisons are exact token matches, never substrings: 4.0.10 must
# not satisfy the 4.0.1 pin.
$fakeDir = Join-Path ([System.IO.Path]::GetTempPath()) ("phoenix-version-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $fakeDir | Out-Null
try {
    $fakeExe = Join-Path $fakeDir 'surreal-db.cmd'
    Set-Content -LiteralPath $fakeExe -Encoding Ascii -Value "@echo off`r`necho 4.0.10 for windows on x86_64`r`nexit /b 0"
    Assert-False (Test-SurrealVersion -SurrealExe $fakeExe -Version '4.0.1') '4.0.10 does not satisfy the 4.0.1 pin'
    Assert-True (Test-SurrealVersion -SurrealExe $fakeExe -Version '4.0.10') '4.0.10 satisfies its own version'

    Set-Content -LiteralPath $fakeExe -Encoding Ascii -Value "@echo off`r`necho 4.0.1 for windows on x86_64`r`nexit /b 0"
    Assert-True (Test-SurrealVersion -SurrealExe $fakeExe -Version '4.0.1') '4.0.1 satisfies the 4.0.1 pin'

    Set-Content -LiteralPath $fakeExe -Encoding Ascii -Value "@echo off`r`necho 4.0.1-beta.2 for windows on x86_64`r`nexit /b 0"
    Assert-False (Test-SurrealVersion -SurrealExe $fakeExe -Version '4.0.1') 'a prerelease does not satisfy the release pin'
}
finally {
    Remove-Item -LiteralPath $fakeDir -Recurse -Force
}

# The /version body parser is strict about the SurrealDB prefix.
Assert-Equal (ConvertFrom-SurrealVersionText -Text 'surrealdb-4.0.1') '4.0.1' 'surrealdb-4.0.1 parses to 4.0.1'
Assert-Equal (ConvertFrom-SurrealVersionText -Text " surrealdb-4.0.1`n") '4.0.1' 'surrounding whitespace is tolerated'
Assert-False ((ConvertFrom-SurrealVersionText -Text 'surrealdb-4.0.10') -eq $script:SurrealVersion) 'surrealdb-4.0.10 is not the pinned version'
Assert-True ($null -eq (ConvertFrom-SurrealVersionText -Text 'nginx-1.25.3')) 'a non-SurrealDB version body is rejected'

# Start arguments always use an explicit surrealkv:// datastore URI, and the
# URI is quoted for Start-Process when the path contains a space.
$startArgs = @(Get-SurrealStartArguments -Prefix @('db') -Authority '127.0.0.1:8123' -DataPath 'C:\Users\Test User\data\phoenix.surrealdb')
Assert-Equal $startArgs[0] 'db' 'start arguments keep the command prefix'
Assert-Equal $startArgs[1] 'start' 'start arguments invoke start'
Assert-Equal $startArgs[3] '127.0.0.1:8123' 'start arguments keep the bind authority'
Assert-Equal $startArgs[4] 'surrealkv://C:/Users/Test User/data/phoenix.surrealdb' 'the datastore is a surrealkv URI with forward slashes'
Assert-Equal (ConvertTo-NativeArgumentString -Arguments $startArgs) 'db start --bind 127.0.0.1:8123 "surrealkv://C:/Users/Test User/data/phoenix.surrealdb"' 'the datastore URI is quoted for Start-Process'

$missingPath = $null
try { $startArgs = Get-SurrealStartArguments -Authority '127.0.0.1:8123' -DataPath '' } catch { $missingPath = $_.Exception.Message }
Assert-True ($missingPath -match 'datastore path') 'an empty datastore path is rejected'

# is-ready is the readiness contract: false on a closed port, true on the live
# SurrealDB port when it answers.
if ($surrealExe) {
    $prefix = @(Get-SurrealCommandPrefix -SurrealExe $surrealExe)
    Assert-False (Test-SurrealReady -SurrealExe $surrealExe -Prefix $prefix -Endpoint 'ws://127.0.0.1:59999') 'is-ready rejects a closed port'
    $surrealAuthority = Get-EndpointAuthority -Endpoint (Get-SurrealUrl)
    if (Test-PortListening -Authority $surrealAuthority) {
        Assert-True (Test-SurrealReady -SurrealExe $surrealExe -Prefix $prefix -Endpoint "ws://$surrealAuthority") "is-ready accepts the live SurrealDB server ($surrealAuthority)"
    }
    else {
        Write-Host "ok - live SurrealDB port ($surrealAuthority) not reachable; skipping live is-ready assertion"
    }
}

# Get-TestStorePort resolves env override -> config/endpoints.json -> 18000.
. (Join-Path $root 'powershell/tests/TestStore.ps1')
$savedEndpoints = $script:Endpoints
$savedTestPort = $env:PHOENIX_TEST_SURREAL_PORT
try {
    $env:PHOENIX_TEST_SURREAL_PORT = ''
    $script:Endpoints = [pscustomobject]@{ test_surreal = 19002 }
    Assert-Equal (Get-TestStorePort) 19002 'test store port comes from the endpoint authority'
    $env:PHOENIX_TEST_SURREAL_PORT = '19001'
    Assert-Equal (Get-TestStorePort) 19001 'test store port honors the environment override'
}
finally {
    $script:Endpoints = $savedEndpoints
    $env:PHOENIX_TEST_SURREAL_PORT = $savedTestPort
}

Write-Host 'Phoenix.Surreal tests passed'
