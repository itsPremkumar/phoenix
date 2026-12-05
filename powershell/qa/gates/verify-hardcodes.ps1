<#
.SYNOPSIS
One-shot verification that no secrets, machine-specific paths, or topology
port literals have crept back into tracked source.

.DESCRIPTION
Runs, in order:
  1. git grep for real API-key patterns / personal paths / test-name leftovers
  2. powershell/qa/gates/check-endpoint-drift.ps1 -ReportOnly (triage only; CI runs the
     checker directly without this flag so drift fails the build)
  3. phoenix config validate  (only if a built binary is on PATH)

Use -ReportOnly to print findings without failing this script.
#>
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
Set-Location $root

$failures = 0

Write-Host "=== 1. Secret / PII sweep ===" -ForegroundColor Cyan
$pattern = 'sk-or-v1-[0-9a-f]{20}|PREM KUMAR|C:\\phx-(t|dev)|reviewer\s*=\s*"prem"'
# Exclude the checkers themselves (they define the patterns) and historical docs.
$matches = & git grep -n -I -E $pattern -- ':!*.md' ':!powershell/qa/gates/check-endpoint-drift.ps1' ':!powershell/qa/gates/verify-hardcodes.ps1' 2>$null
if ($matches) {
    $matches | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    Write-Host "  Found $($matches.Count) suspicious line(s)" -ForegroundColor Red
    $failures += $matches.Count
} else {
    Write-Host "  clean" -ForegroundColor Green
}

Write-Host "=== 2. Endpoint drift ===" -ForegroundColor Cyan
$drift = & powershell -ExecutionPolicy Bypass -NoProfile -File (Join-Path $root 'powershell/qa/gates/check-endpoint-drift.ps1') -ReportOnly 2>&1
$drift | ForEach-Object { Write-Host "  $_" }
$driftCount = ($drift | Select-String -Pattern 'hardcoded endpoint\(s\)' | Select-Object -Last 1)
if ($driftCount) { Write-Host "  $($driftCount.Line.Trim())" -ForegroundColor Yellow }

Write-Host "=== 3. Config validation (optional) ===" -ForegroundColor Cyan
$exe = Get-Command phoenix -ErrorAction SilentlyContinue
if ($exe) {
    & phoenix config validate --profile local
    if ($LASTEXITCODE -ne 0) { $failures++; Write-Host "  config validate FAILED" -ForegroundColor Red }
} else {
    Write-Host "  skipped: 'phoenix' binary not on PATH" -ForegroundColor DarkGray
}

Write-Host "=== Summary ===" -ForegroundColor Cyan
Write-Host "  hard failures: $failures"
if ($failures -gt 0 -and -not $ReportOnly) {
    Write-Host "FAILED" -ForegroundColor Red
    exit 1
}
Write-Host "OK (endpoint drift is enforced by the separate blocking drift step / powershell/qa/gates/check-endpoint-drift.ps1)" -ForegroundColor Green
