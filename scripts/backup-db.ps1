# Exports the local Phoenix SurrealDB to a timestamped .surql file.
# The output contains real workspace data — never commit it.
param(
  [string]$Endpoint = "ws://127.0.0.1:8000",
  [string]$Namespace = "phoenix",
  [string]$Database = "phoenix",
  [string]$User = "root",
  [string]$Cli = "",
  [string]$PassFile = "",
  [string]$OutputDir = "backups"
)

$ErrorActionPreference = "Stop"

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
$pass = (Get-Content $PassFile -Raw).Trim()

$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
$targetDir = if ([System.IO.Path]::IsPathRooted($OutputDir)) { $OutputDir } else { Join-Path $root $OutputDir }
New-Item -ItemType Directory -Force -Path $targetDir | Out-Null

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$output = Join-Path $targetDir "phoenix-$stamp.surql"

Write-Host "Exporting $Namespace/$Database from $Endpoint to $output"
& $Cli export --endpoint $Endpoint --namespace $Namespace --database $Database --username $User --password $pass $output
if ($LASTEXITCODE -ne 0) { throw "SurrealDB export failed" }
if (-not (Test-Path $output) -or (Get-Item $output).Length -eq 0) {
  throw "Export produced no data: $output"
}
Write-Host "Backup complete: $output ($((Get-Item $output).Length) bytes)"
