# Applies every seed .surql file to the running Phoenix SurrealDB.
# Called by the database launcher; no application code knows about these files.
param(
  [string]$Endpoint = "",
  [string]$Namespace = "phoenix",
  [string]$Database = "phoenix",
  [string]$User = "root",
  [string]$Cli = "",
  [string]$PassFile = ""
)

$ErrorActionPreference = "Stop"

$seedDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$endpointsFile = Join-Path (Split-Path -Parent $seedDir) "config/endpoints.json"
if ([string]::IsNullOrWhiteSpace($Endpoint) -and (Test-Path $endpointsFile)) {
  $endpoints = Get-Content $endpointsFile -Raw | ConvertFrom-Json
  $Endpoint = "ws://$($endpoints.host):$($endpoints.surreal)"
}
if ([string]::IsNullOrWhiteSpace($Endpoint)) { $Endpoint = "ws://127.0.0.1:8000" }

# Resolve operator-specific locations at runtime rather than baking in one
# machine's paths. Explicit parameters and environment overrides win.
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

$pass = (Get-Content $PassFile -Raw).Trim()

Get-ChildItem -Path $seedDir -Filter "*.surql" -File | Sort-Object Name | ForEach-Object {
  Write-Host "Importing $($_.Name)"
  & $Cli import --endpoint $Endpoint --namespace $Namespace --database $Database --username $User --password $pass $_.FullName
  if ($LASTEXITCODE -ne 0) { throw "Failed to import $($_.Name)" }
}
