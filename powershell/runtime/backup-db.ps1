# Exports the local Phoenix SurrealDB to a timestamped .surql file.
# The output contains real workspace data — never commit it.
#
# Scheduled operation (S-19): register this script in Task Scheduler with a
# daily trigger and a service account that can read store.pass, e.g.
#   schtasks /Create /TN "Phoenix Backup" /TR "powershell -NoProfile -File `"`C:\path\backup-db.ps1`"" /SC DAILY /ST 03:00 /RL HIGHEST
# Monitor the task's exit code and alert if the newest export in OutputDir is
# older than 48 hours: a silent scheduler failure is indistinguishable from a
# healthy backup until a restore is attempted.
#
# Rotation / retention (operator procedure — this script never deletes data):
#   - Retain at most 30 daily exports and 12 monthly exports in OutputDir.
#     Prune only exports older than the retention window, and only after
#     `phoenix backup describe <export-dir>` succeeds; review every deletion
#     (e.g. preview with `Remove-Item -WhatIf`) before executing it.
#   - Keep at least one verified copy off-host and record its SHA-256
#     (`Get-FileHash`) alongside the scheduled job's log so a restore can
#     prove byte integrity, not just that a file exists.
#
# Restore drill (monthly — an untested backup is not a backup):
#   1. Choose a verified export; check its manifest namespace/database/owner
#      and reject a `schema_revision` newer than the restoring binary.
#   2. Restore into a disposable QA namespace/database on a separate endpoint
#      (or a throwaway local datastore path via `phoenix backup restore` with
#      an isolated config). NEVER restore into the active store.
#   3. Verify the drill: row counts for owner-scoped tables (audit_event,
#      agent_message, task_event), a representative owner's data, and a clean
#      `phoenix doctor` run against the restored copy.
#   4. Record the date, export hash, manifest revision and verification result;
#      remove the disposable QA store only after the report is filed.
#
# One-shot migration checksum re-baseline (owner literals -> tokens):
#   If Phoenix refuses to start with "migration ... uses the audited pre-token
#   checksum", first confirm the drill's row counts are unchanged and that the
#   reported version is one of 1, 2, 3, 4, 14, 20 or 22. Then start Phoenix once
#   with PHOENIX_MIGRATION_REBASELINE=1 in its environment: migration 0025
#   rewrites only schema_version.checksum rows, guarded by the old checksum and
#   migration name. Remove the variable afterwards. Any other drift (renamed
#   migrations, unknown versions or arbitrary checksums) is never re-baselined;
#   restore the original file or export instead.
param(
  [string]$Endpoint = "",
  [string]$Namespace = "phoenix",
  [string]$Database = "phoenix",
  [string]$User = "root",
  [string]$Cli = "",
  [string]$PassFile = "",
  [string]$OutputDir = "backups"
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Surreal.ps1')

# An omitted endpoint uses the shared SurrealDB URL from config/endpoints.json.
if ([string]::IsNullOrWhiteSpace($Endpoint)) { $Endpoint = Get-SurrealUrl }
# `surreal export` speaks HTTP; the pinned server rejects an export over the
# RPC/ws path even though the same export works over http(s).
$exportEndpoint = ConvertTo-SurrealHttpEndpoint -Endpoint $Endpoint

if ([string]::IsNullOrWhiteSpace($PassFile)) {
  if ($env:APPDATA) {
    $PassFile = Join-Path $env:APPDATA "phoenix\store.pass"
  } else {
    $PassFile = Join-Path $HOME ".config\phoenix\store.pass"
  }
}

# Resolve the pinned component, never the newest directory or whatever is on
# PATH: exporting from the live store with a different SurrealDB version can
# silently produce a dump the pinned server cannot read back.
if ([string]::IsNullOrWhiteSpace($Cli)) { $Cli = $env:SURREAL_CLI }
$Cli = Assert-SurrealExe -SurrealExe $Cli

if (-not (Test-Path $PassFile)) {
  throw "Password file not found: $PassFile"
}
# Pass the credential to the child through its environment, never through
# `surreal ... --password <value>`: argv is visible to every process on the
# machine and is captured by crash dumps and process-listing telemetry.
$priorPass = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
$env:SURREAL_PASS = (Get-Content $PassFile -Raw).Trim()

$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent
$targetDir = if ([System.IO.Path]::IsPathRooted($OutputDir)) { $OutputDir } else { Join-Path $root $OutputDir }
New-Item -ItemType Directory -Force -Path $targetDir | Out-Null

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$output = Join-Path $targetDir "phoenix-$stamp.surql"

Write-Host "Exporting $Namespace/$Database from $exportEndpoint to $output"
try {
  & $Cli export --endpoint $exportEndpoint --namespace $Namespace --database $Database --username $User $output
  if ($LASTEXITCODE -ne 0) { throw "SurrealDB export failed" }
  if (-not (Test-Path $output) -or (Get-Item $output).Length -eq 0) {
    throw "Export produced no data: $output"
  }
} finally {
  # Do not leave the secret in this process's (or its children's) environment.
  if ($null -eq $priorPass) {
    Remove-Item Env:SURREAL_PASS -ErrorAction SilentlyContinue
  } else {
    $env:SURREAL_PASS = $priorPass
  }
}
Write-Host "Backup complete: $output ($((Get-Item $output).Length) bytes)"
