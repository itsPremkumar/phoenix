<#
.SYNOPSIS
Runs the SurrealDB migration integrity gate (lint and/or smoke).

.DESCRIPTION
Thin wrapper around scripts/qa/db-migration-smoke.mjs.

- lint (default): fails on unreviewed destructive statements in migration .surql files.
  No database required.
- smoke: connects to a real external SurrealDB endpoint, applies/checks migrations in an
  isolated random namespace/database, then cleans up. Requires a reachable SurrealDB.

This gate never uses embedded SurrealDB.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-db-migrations.ps1

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-db-migrations.ps1 -Mode smoke -Endpoint ws://<host>:<port>
#>
[CmdletBinding()]
param(
    [ValidateSet('lint', 'smoke')]
    [string]$Mode = 'lint',

    [string]$Endpoint = $env:PHOENIX_SURREAL_ENDPOINT,
    [string]$Username = $(if ($env:PHOENIX_SURREAL_USER) { $env:PHOENIX_SURREAL_USER } else { $env:PHOENIX_SURREAL_USERNAME }),
    [string]$SurrealSecret = $(if ($env:PHOENIX_SURREAL_PASS) { $env:PHOENIX_SURREAL_PASS } else { $env:PHOENIX_SURREAL_PASSWORD }),
    [string]$Namespace = $env:PHOENIX_SURREAL_NAMESPACE,
    [string]$Database = '',
    [string]$MigrationsDir = '',
    [string]$Allowlist = '',
    [string]$Command = '',
    [switch]$NoCleanup,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
Set-Location $root

$node = $null
try {
    $node = Get-Command node -ErrorAction Stop
}
catch {
    throw "node is required but was not found on PATH. Install Node.js to run the DB migration gate."
}

$script = Join-Path $root 'scripts\qa\db-migration-smoke.mjs'
if (-not (Test-Path -LiteralPath $script)) {
    throw "Missing gate script: $script"
}

if ([string]::IsNullOrWhiteSpace($Endpoint)) {
    $endpoints = Get-Content -LiteralPath (Join-Path $root 'config/endpoints.json') -Raw | ConvertFrom-Json
    $Endpoint = "ws://$($endpoints.host):$($endpoints.surreal)"
}
if ([string]::IsNullOrWhiteSpace($Namespace)) { $Namespace = 'phoenix_test' }
if ([string]::IsNullOrWhiteSpace($MigrationsDir)) { $MigrationsDir = 'crates/platform/storage/phoenix-storage-schema/migrations' }

if ($Mode -eq 'smoke' -and ([string]::IsNullOrWhiteSpace($Username) -or [string]::IsNullOrWhiteSpace($SurrealSecret))) {
    throw "Smoke mode requires explicit credentials. Pass -Username/-SurrealSecret or set PHOENIX_SURREAL_USER/PHOENIX_SURREAL_PASS (or PHOENIX_SURREAL_USERNAME/PASSWORD)."
}

$argsList = @($script, "--$Mode", '--endpoint', $Endpoint, '--username', $Username, '--password', $SurrealSecret, '--namespace', $Namespace, '--migrations-dir', $MigrationsDir)
if (-not [string]::IsNullOrWhiteSpace($Database)) { $argsList += @('--database', $Database) }
if (-not [string]::IsNullOrWhiteSpace($Allowlist)) { $argsList += @('--allowlist', $Allowlist) }
if (-not [string]::IsNullOrWhiteSpace($Command)) { $argsList += @('--command', $Command) }
if ($NoCleanup) { $argsList += '--no-cleanup' }
if ($DryRun) { $argsList += '--dry-run' }

Write-Host "=== DB migration gate ($Mode) ===" -ForegroundColor Cyan
Write-Host "  endpoint:  $Endpoint"
Write-Host "  namespace: $Namespace"
Write-Host "  migrations: $MigrationsDir"
if ($Mode -eq 'smoke') {
    Write-Host "  note: smoke uses a real external SurrealDB and an isolated random database (cleaned up unless -NoCleanup)."
}

& $node.Source @argsList
$exit = $LASTEXITCODE
if ($exit -ne 0) {
    throw "DB migration gate failed (mode=$Mode, exit=$exit)."
}

Write-Host "DB migration gate OK ($Mode)." -ForegroundColor Green
