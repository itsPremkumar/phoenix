# Read-only workflow checks. Never start Cargo, deploy a binary or stop a task.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'shared/Phoenix.Config.ps1')
. (Join-Path $root 'shared/Phoenix.Build.ps1')
$previous = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = Join-Path $env:SystemDrive 'test-cargo'
    if ((Get-PhoenixCargoTarget) -ne $env:CARGO_TARGET_DIR) { throw 'Cargo target precedence failed' }
    $explicit = Join-Path $env:SystemDrive 'test-explicit'
    if ((Get-PhoenixCargoTarget -Override $explicit) -ne $explicit) { throw 'Explicit target precedence failed' }
} finally { $env:CARGO_TARGET_DIR = $previous }

# Verify actual argument passing and failure propagation without modifying the toolchain.
function cargo {
    $script:observed = @($args)
    $global:LASTEXITCODE = $script:simulatedExit
}
$before = (Get-Location).Path
$previousSherpa = $env:SHERPA_ONNX_LIB_DIR
$testSherpaLibDir = Join-Path $env:TEMP ("phoenix-workflow-sherpa-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testSherpaLibDir -Force | Out-Null
try {
    # The cargo function is stubbed below, so an empty isolated directory is
    # enough to exercise explicit native-library configuration without relying
    # on a developer or CI runner cache.
    $env:SHERPA_ONNX_LIB_DIR = $testSherpaLibDir
    $script:simulatedExit = 0
    Invoke-PhoenixCliBuild -Release -Offline
    if (($script:observed -join ' ') -ne 'build -p phoenix-cli --bin phoenix --locked -j 1 --release --offline') {
        throw "Unexpected CLI build arguments: $script:observed"
    }
    $script:simulatedExit = 19
    $rejected = $false
    try { Invoke-PhoenixCliBuild } catch { $rejected = $_.Exception.Message -match 'exit 19' }
    if (-not $rejected -or (Get-Location).Path -ne $before) { throw 'Build failure was lost or changed location' }
} finally {
    $env:SHERPA_ONNX_LIB_DIR = $previousSherpa
    if (Test-Path -LiteralPath $testSherpaLibDir -PathType Container) {
        Remove-Item -LiteralPath $testSherpaLibDir -Recurse -Force
    }
}

$deploy = Join-Path $root 'build/deploy-production.ps1'
$rejected = $false
try { & $deploy -WhatIf } catch { $rejected = $_.Exception.Message -match 'PackageDirectory' }
if (-not $rejected) { throw 'Deployment accepted a missing package' }
foreach ($name in 'build/build-fast','build/build-production','entrypoints/package-windows','entrypoints/dev-backend','dev/dev-web') {
    $source = Get-Content -LiteralPath (Join-Path $root "$name.ps1") -Raw
    if ($source -notmatch 'Resolve-PhoenixBuildTargetDir') { throw "$name bypasses shared target selection" }
}
. (Join-Path $root 'qa/lib/Phoenix.Smoke.ps1')
$env:PHOENIX_TEST_SURREAL_ENDPOINT = $null
$refused = $false
try { New-PhoenixSmokeContext } catch { $refused = $_.Exception.Message -match 'Run-IsolatedDbTests' }
if (-not $refused) { throw 'Smoke context accepted a missing isolated store.' }
$env:PHOENIX_TEST_SURREAL_ENDPOINT = Get-SurrealUrl
$env:PHOENIX_SURREAL_ENDPOINT = Get-SurrealUrl
$refused = $false
try { New-PhoenixSmokeContext } catch { $refused = $_.Exception.Message -match 'Refusing|Run-IsolatedDbTests' }
if (-not $refused) { throw 'Smoke context accepted the normal server.' }
$refused = $false
try { & (Join-Path $root 'qa/smoke/qa-crud-smoke.ps1') } catch { $refused = $_.Exception.Message -match 'Pass -Base' }
if (-not $refused) { throw 'CRUD smoke accepted an implicit gateway.' }

# Verify cooperative Cargo slot serialization: stale dead-PID reclamation,
# re-entrancy when PHOENIX_CARGO_SLOT_HELD matches, and refusal while a live
# PID holds the slot.
$slotTestRoot = Join-Path $env:TEMP ('phoenix-slot-test-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $slotTestRoot -Force | Out-Null
try {
    $lockDir = Join-Path $slotTestRoot '.cargo-slot'
    New-Item -ItemType Directory -Path $lockDir -Force | Out-Null
    '{"token":"dead-slot-token","pid":999999,"started_at":"2026-01-01T00:00:00Z"}' | Set-Content -LiteralPath (Join-Path $lockDir 'owner.json') -Encoding UTF8

    $ranInner = $false
    Invoke-PhoenixCargoSerialized -TargetDir $slotTestRoot -SkipSherpa -Action {
        $script:ranInner = $true
        # Nested call with the inherited PHOENIX_CARGO_SLOT_HELD token must re-enter cleanly.
        Invoke-PhoenixCargoSerialized -TargetDir $slotTestRoot -SkipSherpa -WaitSeconds 0 -Action {
            $script:ranNested = $true
        }
    }
    if (-not $ranInner -or -not $script:ranNested) { throw 'Cargo slot did not reclaim stale lock or allow re-entrant execution.' }
    if (Test-Path -LiteralPath $lockDir) { throw 'Cargo slot directory was not released after execution.' }

    # Live PID lock without a matching token must block and fail after WaitSeconds=0.
    New-Item -ItemType Directory -Path $lockDir -Force | Out-Null
    ("{`"token`":`"other-live-token`",`"pid`":$PID,`"started_at`":`"2026-01-01T00:00:00Z`"}") | Set-Content -LiteralPath (Join-Path $lockDir 'owner.json') -Encoding UTF8
    $blocked = $false
    try {
        Invoke-PhoenixCargoSerialized -TargetDir $slotTestRoot -SkipSherpa -WaitSeconds 0 -Action { }
    } catch {
        $blocked = $_.Exception.Message -match 'Cargo slot is busy'
    }
    if (-not $blocked) { throw 'Cargo slot did not block while held by a live PID.' }
} finally {
    if (Test-Path -LiteralPath $slotTestRoot) {
        Remove-Item -LiteralPath $slotTestRoot -Recurse -Force
    }
}

Write-Host 'Phoenix.Workflow tests passed'
exit 0
