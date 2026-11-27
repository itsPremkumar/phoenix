# Exports the local Phoenix SurrealDB to a timestamped .surql file.
# The output contains real workspace data — never commit it.
#
# Scheduled operation (S-19): register this script in Task Scheduler with a
# daily trigger and a service account that can read store.pass, e.g.
#   schtasks /Create /TN "Phoenix Backup" /TR "powershell -NoProfile -File `"`C:\path\backup-db.ps1`"" /SC DAILY /ST 03:00 /RL HIGHEST
# Keep a bounded rotation of OutputDir (for example, delete exports older
# than 30 days) and perform a monthly restore drill into a QA namespace —
# an untested backup is not a backup. Never restore into the active store.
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
. (Join-Path $PSScriptRoot 'config.ps1')

# An omitted endpoint uses the shared SurrealDB URL from config/endpoints.json.
if ([string]::IsNullOrWhiteSpace($Endpoint)) { $Endpoint = Get-SurrealUrl }

if ([string]::IsNullOrWhiteSpace($PassFile)) {
  if ($env:APPDATA) {
    $PassFile = Join-Path $env:APPDATA "phoenix\store.pass"
  } else {
    $PassFile = Join-Path $HOME ".config\phoenix\store.pass"
  }
}

if ([string]::IsNullOrWhiteSpace($Cli)) {
  if ($env:SURREAL_CLI) {
    $Cli = $env:SURREAL_CLI
  } else {
    $dbRoot = Join-Path $env:USERPROFILE ".surrealdb\components\db"
    if (Test-Path $dbRoot) {
      $found = Get-ChildItem -Path $dbRoot -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        ForEach-Object { Join-Path $_.FullName "surreal-db.exe" } |
        Where-Object { Test-Path $_ } |
        Select-Object -First 1
      if ($found) { $Cli = $found }
    }
    if (-not $Cli) { $Cli = "surreal" }  # fall back to a binary on PATH
  }
}

if (-not (Test-Path $PassFile)) {
  throw "Password file not found: $PassFile"
}
# Pass the credential to the child through its environment, never through
# `surreal ... --password <value>`: argv is visible to every process on the
# machine and is captured by crash dumps and process-listing telemetry.
$priorPass = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
$env:SURREAL_PASS = (Get-Content $PassFile -Raw).Trim()

$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
$targetDir = if ([System.IO.Path]::IsPathRooted($OutputDir)) { $OutputDir } else { Join-Path $root $OutputDir }
New-Item -ItemType Directory -Force -Path $targetDir | Out-Null

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$output = Join-Path $targetDir "phoenix-$stamp.surql"

Write-Host "Exporting $Namespace/$Database from $Endpoint to $output"
try {
  & $Cli export --endpoint $Endpoint --namespace $Namespace --database $Database --username $User $output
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
