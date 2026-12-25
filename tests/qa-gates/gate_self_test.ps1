<#
.SYNOPSIS
    Negative-control tests for the QA gates: a gate that cannot fail is not a gate.

    Each case builds a throwaway tree (or uses a closed loopback port), runs the
    real gate script, and asserts the expected non-zero exit. Nothing outside
    the temp directory is written, and no operator data is touched.

    Run: powershell -ExecutionPolicy Bypass -File tests/qa-gates/gate_self_test.ps1
#>
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent
$failures = @()

function Assert-Exit([string]$name, [int]$expected, [int]$actual, [string]$detail) {
    if ($actual -eq $expected) {
        Write-Output "PASS  $name (exit $actual)"
    } else {
        $script:failures += "${name}: expected exit $expected, got $actual. $detail"
        Write-Output "FAIL  $name (expected $expected, got $actual) $detail"
    }
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) "phoenix-gate-self-test-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    # --- parity gate: an empty/stub module must not count as a resolved re-export
    $parityDir = Join-Path $tmp 'crates/hosts/phoenix-api/src/routes/parity'
    $stubDir = Join-Path $tmp 'crates/hosts/phoenix-api-parity-stub/src'
    New-Item -ItemType Directory -Force -Path $parityDir, $stubDir | Out-Null
    Set-Content -LiteralPath (Join-Path $parityDir 'mod.rs') -Value 'pub use phoenix_api_parity_stub::empty_mod;'
    $stubModule = Join-Path $stubDir 'empty_mod.rs'
    Set-Content -LiteralPath $stubModule -Value '// intentionally empty: no Rust items'

    & (Join-Path $repo 'scripts/check-parity-drift.ps1') -Root $tmp | Out-Null
    Assert-Exit 'parity gate rejects stub module' 1 $LASTEXITCODE 'an empty module was accepted as resolved'

    Set-Content -LiteralPath $stubModule -Value 'pub fn router() {}'
    & (Join-Path $repo 'scripts/check-parity-drift.ps1') -Root $tmp | Out-Null
    Assert-Exit 'parity gate accepts real module' 0 $LASTEXITCODE 'a real module was rejected'

    # --- CRUD smoke: a refused connection (no HTTP response at all) is a bug
    $manifest = Join-Path $tmp 'manifest.json'
    $out = Join-Path $tmp 'crud-smoke.json'
    Set-Content -LiteralPath $manifest -Value '{"endpoints":[{"method":"POST","path":"/qa-gate-self-test","crate":"stub"}]}'
    # Port 1 is reserved and has no listener on developer machines/CI runners.
    & (Join-Path $repo 'scripts/qa/qa-crud-smoke.ps1') -Base 'http://127.0.0.1:1' -Manifest $manifest -Out $out -TimeoutSec 2 | Out-Null
    Assert-Exit 'crud smoke rejects a dead server' 1 $LASTEXITCODE 'status=0 was accepted as a clean run'
    $report = Get-Content -LiteralPath $out -Raw | ConvertFrom-Json
    if ([int]$report.bugs -ne 1) {
        $script:failures += "crud smoke report recorded $($report.bugs) bugs, expected 1"
        Write-Output "FAIL  crud smoke report bug count ($($report.bugs) != 1)"
    } else {
        Write-Output 'PASS  crud smoke report bug count (1)'
    }

    # --- DELETE GATE: an UNCOVERED capability row must fail closed
    $gateDir = Join-Path $tmp 'qa/delete-gate'
    New-Item -ItemType Directory -Force -Path $gateDir | Out-Null
    $uncovered = [ordered]@{
        classification       = 'DORMANT'
        replacement          = 'phoenix.qa.canonical'
        capability_matrix    = @([ordered]@{ capability = 'dst-cron'; status = 'UNCOVERED'; evidence = '' })
        signatures           = @{ candidate_owner = 'owner-a'; replacement_owner = 'owner-b'; gate_maintainer = 'owner-c' }
        equivalence          = @{ command = 'cargo test -p phoenix.qa'; exit_code = 0 }
        call_sites           = @()
        registrations        = @()
        reverse_dependencies = @()
        test_wiring          = @{ wired = $true; targets = @('crates/qa/Cargo.toml') }
        symbol_usage         = @{ production = 0; tests = 2; mirrors = 0 }
        route_diff           = @{ before = @(); after = @(); migration_note = ''; alias_route = '' }
        runtime_smoke        = @{ passed = $true; evidence = 'smoke.log' }
        plugin_format_delta  = @{ removed_ids = @(); migration_entries = @(); alias_routes = @() }
        stages               = @('S1', 'S2', 'S3', 'S4', 'S5')
        rollback_tag         = 'pre-qa-uncovered'
    }
    Set-Content -LiteralPath (Join-Path $gateDir 'qa-uncovered.evidence.json') -Value ($uncovered | ConvertTo-Json -Depth 8)
    & (Join-Path $repo 'scripts/qa/qa-delete-gate.ps1') -Root $tmp -Candidate 'qa-uncovered' | Out-Null
    Assert-Exit 'delete gate rejects an UNCOVERED capability row' 1 $LASTEXITCODE 'an uncovered row was accepted'
    $packet = Get-Content -LiteralPath (Join-Path $gateDir 'qa-uncovered.json') -Raw | ConvertFrom-Json
    if ($packet.decision -ne 'KEEP') {
        $script:failures += "delete gate decision was $($packet.decision), expected KEEP"
        Write-Output "FAIL  delete gate decision on uncovered row ($($packet.decision) != KEEP)"
    } else {
        Write-Output 'PASS  delete gate decision on uncovered row (KEEP)'
    }

    # --- plugin format: a removed plugin ID without a migration entry fails
    $qaDir = Join-Path $tmp 'qa'
    New-Item -ItemType Directory -Force -Path $qaDir, (Split-Path -Parent $tmp\docs\PLUGIN_MIGRATIONS.md) | Out-Null
    $ledger = Join-Path $qaDir 'plugin-format-ledger.json'
    $migrations = Join-Path $tmp 'docs/PLUGIN_MIGRATIONS.md'
    $baseline = @{
        schema_version = 1
        items = @(@{ kind = 'plugin_id'; value = 'phoenix.qa.removed'; plugin = 'RemovedPlugin'; source = 'crates/qa/src/lib.rs' })
    }
    Set-Content -LiteralPath $ledger -Value ($baseline | ConvertTo-Json -Depth 6)
    Set-Content -LiteralPath $migrations -Value "| Removed item | Kind | Replacement / alias | Stage | Evidence |`n|---|---|---|---|---|"
    & (Join-Path $repo 'scripts/qa/qa-plugin-format.ps1') -Root $tmp -Migrations $migrations | Out-Null
    Assert-Exit 'plugin format rejects an unmigrated removed ID' 1 $LASTEXITCODE 'a removed ID without a migration entry was accepted'
    Add-Content -LiteralPath $migrations -Value '| phoenix.qa.removed | plugin_id | phoenix.qa.canonical | S2 | equiv-removed-plugin |'
    & (Join-Path $repo 'scripts/qa/qa-plugin-format.ps1') -Root $tmp -Migrations $migrations | Out-Null
    Assert-Exit 'plugin format accepts a migrated removed ID' 0 $LASTEXITCODE 'a documented migration was rejected'

    # --- mirror manifest: unique tests with no wired owner fail in strict mode
    $mirror = Join-Path $tmp 'tests/cfg/qa-demo/src/removed_tests.rs'
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $mirror) | Out-Null
    Set-Content -LiteralPath $mirror -Value "// extracted from crates/qa-missing/src/lib.rs`n#[test]`nfn only_copy_of_test() {}"
    $mirrorReport = Join-Path $qaDir 'mirror-manifest.json'
    & (Join-Path $repo 'scripts/qa/qa-mirror-manifest.ps1') -Root $tmp -Out $mirrorReport -Strict | Out-Null
    Assert-Exit 'mirror manifest rejects tests with no wired owner' 1 $LASTEXITCODE 'a unique unwired mirror test was accepted'
    Set-Content -LiteralPath (Join-Path $tmp 'Cargo.toml') -Value "[package]`nname = `"qa-demo`"`n`n[[test]]`nname = `"removed_tests`"`npath = `"tests/cfg/qa-demo/src/removed_tests.rs`""
    & (Join-Path $repo 'scripts/qa/qa-mirror-manifest.ps1') -Root $tmp -Out $mirrorReport -Strict | Out-Null
    Assert-Exit 'mirror manifest accepts a wired owned mirror' 0 $LASTEXITCODE 'a wired mirror test was rejected'
    # The consolidation must keep triage inside the one manifest: no second file.
    $mirrorDoc = Get-Content -LiteralPath $mirrorReport -Raw | ConvertFrom-Json
    if (-not $mirrorDoc.PSObject.Properties['decisions'] -or -not $mirrorDoc.PSObject.Properties['staged_plan']) {
        $script:failures += 'single mirror report must embed triage decisions and staged plan'
    }

    # --- doc consistency: a hand-edited status doc must fail the governance gate
    $statusDoc = Join-Path $tmp 'docs/STATUS.md'
    Set-Content -LiteralPath $statusDoc -Value '# Hand-written status (no generated banner)'
    & (Join-Path $repo 'scripts/qa/qa-plugin-format.ps1') -Root $tmp -Migrations $migrations | Out-Null
    Assert-Exit 'governance gate rejects a hand-edited status doc' 1 $LASTEXITCODE 'a hand-edited STATUS.md was accepted'
    Set-Content -LiteralPath $statusDoc -Value '<!-- GENERATED by scripts/production-inventory.mjs -- DO NOT HAND-EDIT -->'
    & (Join-Path $repo 'scripts/qa/qa-plugin-format.ps1') -Root $tmp -Migrations $migrations | Out-Null
    Assert-Exit 'governance gate accepts the generated status banner' 0 $LASTEXITCODE 'a generated STATUS.md was rejected'
    # --- SurrealQL gate: a filter that matches nothing must fail, never pass
    $emptyMigrations = Join-Path $tmp 'empty-migrations'
    New-Item -ItemType Directory -Force -Path $emptyMigrations | Out-Null
    $surrealqlOutput = & (Join-Path $repo 'powershell/qa/gates/check-surrealql.ps1') -Migrations $emptyMigrations *>&1 | ForEach-Object { "$_" }
    Assert-Exit 'SurrealQL gate rejects an empty file set' 1 $LASTEXITCODE 'zero .surql files was accepted as a pass'
    if (($surrealqlOutput -join "`n") -match 'no \*\.surql files found') {
        Write-Output 'PASS  SurrealQL gate reports the empty file set'
    } else {
        $script:failures += 'SurrealQL gate failed without reporting the empty file set'
        Write-Output 'FAIL  SurrealQL gate empty-file diagnostic'
    }

    # --- SurrealKit gate: a failing static check must fail, a clean one pass,
    # and an empty schema dir is a failure (never a vacuous pass)
    $skProject = Join-Path $tmp 'surrealkit-project'
    $skSchema = Join-Path $skProject 'migrations'
    New-Item -ItemType Directory -Force -Path $skSchema | Out-Null
    Set-Content -LiteralPath (Join-Path $skSchema '0001_demo.surql') -Value 'DEFINE TABLE demo SCHEMAFULL;'
    Set-Content -LiteralPath (Join-Path $skProject 'surrealkit.toml') -Value "[schema.phoenix]`npath = `"migrations`"`n`n[analyze]`nwarnings_as_errors = true`n"
    $stubPass = Join-Path $tmp 'stub-surrealkit-pass.ps1'
    Set-Content -LiteralPath $stubPass -Value @'
if ($args -contains '--version') { 'surrealkit stub pass'; exit 0 }
if ($args -contains 'check' -and $args -contains '--help') { exit 0 }
exit 0
'@
    $stubFail = Join-Path $tmp 'stub-surrealkit-fail.ps1'
    Set-Content -LiteralPath $stubFail -Value @'
if ($args -contains '--version') { 'surrealkit stub fail'; exit 0 }
if ($args -contains 'check' -and $args -contains '--help') { exit 0 }
Write-Output 'error: E1001 unknown table'
exit 1
'@
    $skGate = Join-Path $repo 'powershell/qa/gates/check-surrealkit.ps1'
    & $skGate -SchemaProject $skProject -SurrealKitExe $stubFail | Out-Null
    Assert-Exit 'SurrealKit gate rejects a failing check' 1 $LASTEXITCODE 'a failing check was accepted'
    & $skGate -SchemaProject $skProject -SurrealKitExe $stubPass | Out-Null
    Assert-Exit 'SurrealKit gate accepts a clean check' 0 $LASTEXITCODE 'a clean check was rejected'
    $emptySkSchema = Join-Path $tmp 'empty-surrealkit-schema'
    New-Item -ItemType Directory -Force -Path $emptySkSchema | Out-Null
    & $skGate -SchemaProject $skProject -SchemaDir $emptySkSchema -SurrealKitExe $stubPass | Out-Null
    Assert-Exit 'SurrealKit gate rejects an empty schema dir' 1 $LASTEXITCODE 'zero .surql files was accepted as a pass'

    # --- test-store hygiene: only stale test_* databases in phoenix_test are removed
    . (Join-Path $repo 'powershell/shared/Phoenix.Config.ps1')
    . (Join-Path $repo 'powershell/shared/Phoenix.Console.ps1')
    . (Join-Path $repo 'powershell/shared/Phoenix.Surreal.ps1')
    . (Join-Path $repo 'powershell/tests/TestStore.ps1')
    $surrealRemovals = Join-Path $tmp 'surreal-removals.log'
    $oldNanos = [string](([DateTimeOffset]::UtcNow.AddHours(-2)).ToUnixTimeSeconds() * 1000000000)
    $freshNanos = [string](([DateTimeOffset]::UtcNow).ToUnixTimeSeconds() * 1000000000)
    $pinnedSurrealVersion = (Get-Content -LiteralPath (Join-Path $repo 'config/versions.json') -Raw | ConvertFrom-Json).surrealdb
    $surrealStub = Join-Path $tmp 'stub-surreal.ps1'
    $stubText = @'
if ($args -contains '--version') { '__SURREAL_VERSION__'; exit 0 }
if ($args -contains 'start' -and $args -contains '--help') { 'Usage: surreal start'; exit 0 }
if ($args -contains 'sql') {
    $query = ($input | Out-String)
    if ($query -match 'INFO FOR NS') {
        '[{"databases":{"test_111___OLD___0":"DEFINE DATABASE","test_222___FRESH___0":"DEFINE DATABASE","test_333_undated_0":"DEFINE DATABASE","phoenix":"DEFINE DATABASE","other_keep":"DEFINE DATABASE"}}]'
        exit 0
    }
    if ($query -match 'REMOVE DATABASE\s+(\S+);') {
        Add-Content -LiteralPath '__LOG__' -Value $Matches[1]
        '[null]'
        exit 0
    }
}
exit 1
'@
    Set-Content -LiteralPath $surrealStub -Value ($stubText.Replace('__SURREAL_VERSION__', $pinnedSurrealVersion).Replace('__OLD__', $oldNanos).Replace('__FRESH__', $freshNanos).Replace('__LOG__', $surrealRemovals))
    Remove-StaleTestDatabases -Endpoint 'ws://127.0.0.1:1' -SurrealExe $surrealStub | Out-Null
    $removedNames = @()
    if (Test-Path -LiteralPath $surrealRemovals) { $removedNames = @(Get-Content -LiteralPath $surrealRemovals) }
    if ($removedNames.Count -eq 1 -and $removedNames[0] -eq "test_111_${oldNanos}_0") {
        Write-Output 'PASS  test-store cleanup reclaims only the stale phoenix_test database'
    } else {
        $script:failures += "test-store cleanup removed [$($removedNames -join ', ')], expected only test_111_${oldNanos}_0"
        Write-Output "FAIL  test-store cleanup removed [$($removedNames -join ', ')]"
    }

    # --- endpoint drift: a hardcoded topology port must fail, a clean tree must pass
    $driftRoot = Join-Path $tmp 'endpoint-drift-repo'
    New-Item -ItemType Directory -Force -Path (Join-Path $driftRoot 'config') | Out-Null
    Copy-Item -LiteralPath (Join-Path $repo 'config/versions.json') -Destination (Join-Path $driftRoot 'config/versions.json')
    Copy-Item -LiteralPath (Join-Path $repo 'config/endpoints.json') -Destination (Join-Path $driftRoot 'config/endpoints.json')
    $endpoints = Get-Content -LiteralPath (Join-Path $driftRoot 'config/endpoints.json') -Raw | ConvertFrom-Json
    @(
        "PHOENIX_HOST=`"`${PHOENIX_HOST:-$($endpoints.host)}`""
        "PHOENIX_PORT=`"`${PHOENIX_PORT:-$($endpoints.phoenix)}`""
    ) | Set-Content -LiteralPath (Join-Path $driftRoot 'install.sh')
    Push-Location $driftRoot
    try {
        git init -q
        git config user.email 'gate@example.invalid'
        git config user.name 'qa-gate'
        git add -A
        git commit -qm 'fixture'
        & (Join-Path $repo 'powershell/qa/gates/check-endpoint-drift.ps1') -Root $driftRoot | Out-Null
        Assert-Exit 'endpoint drift accepts a clean tree' 0 $LASTEXITCODE 'a clean tree was rejected'
        Set-Content -LiteralPath (Join-Path $driftRoot 'bad.rs') -Value 'const URL: &str = "http://127.0.0.1:8181";'
        git add -A
        git commit -qm 'bad literal'
        & (Join-Path $repo 'powershell/qa/gates/check-endpoint-drift.ps1') -Root $driftRoot | Out-Null
        Assert-Exit 'endpoint drift rejects a hardcoded port' 1 $LASTEXITCODE 'a hardcoded port was accepted'
        & (Join-Path $repo 'powershell/qa/gates/check-endpoint-drift.ps1') -Root $driftRoot -ReportOnly | Out-Null
        Assert-Exit 'endpoint drift report-only does not fail' 0 $LASTEXITCODE 'report-only failed the build'
    }
    finally {
        Pop-Location
    }
}
finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failures.Count -gt 0) {
    Write-Output "SELF-TEST FAILED: $($failures.Count) case(s)"
    $failures | ForEach-Object { Write-Output "  $_" }
    exit 1
}
Write-Output 'SELF-TEST PASSED: every gate demonstrably fails on a broken state.'
exit 0
