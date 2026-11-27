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
    & (Join-Path $repo 'scripts/qa-crud-smoke.ps1') -Base 'http://127.0.0.1:1' -Manifest $manifest -Out $out -TimeoutSec 2 | Out-Null
    Assert-Exit 'crud smoke rejects a dead server' 1 $LASTEXITCODE 'status=0 was accepted as a clean run'
    $report = Get-Content -LiteralPath $out -Raw | ConvertFrom-Json
    if ([int]$report.bugs -ne 1) {
        $script:failures += "crud smoke report recorded $($report.bugs) bugs, expected 1"
        Write-Output "FAIL  crud smoke report bug count ($($report.bugs) != 1)"
    } else {
        Write-Output 'PASS  crud smoke report bug count (1)'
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
Write-Output 'SELF-TEST PASSED: both gates demonstrably fail on a broken state.'
exit 0
