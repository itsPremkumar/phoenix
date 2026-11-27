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

. (Join-Path (Split-Path -Parent $PSScriptRoot) 'scripts/config.ps1')

# Seed files ship with the default owner ids baked into their SurrealQL. Read
# the configured values so a custom owner scope is honoured at import time
# instead of forcing every operator to edit the seed files by hand.
$localOwner = 'local-user'
$legacyOwner = '__legacy__'
$ownerConfigPath = Join-Path $script:RepoRoot 'config/owner.json'
if (Test-Path -LiteralPath $ownerConfigPath) {
  $ownerConfig = Get-Content -LiteralPath $ownerConfigPath -Raw | ConvertFrom-Json
  if ($ownerConfig.local_owner_scope) { $localOwner = [string]$ownerConfig.local_owner_scope }
  if ($ownerConfig.legacy_owner) { $legacyOwner = [string]$ownerConfig.legacy_owner }
}
if ($env:PHOENIX_LOCAL_OWNER_SCOPE) { $localOwner = $env:PHOENIX_LOCAL_OWNER_SCOPE }
if ($env:PHOENIX_LEGACY_OWNER) { $legacyOwner = $env:PHOENIX_LEGACY_OWNER }
foreach ($ownerId in @($localOwner, $legacyOwner)) {
  if ($ownerId -notmatch '^[A-Za-z0-9_-]{1,128}$' -or $localOwner -eq $legacyOwner) {
    throw "Invalid owner id in config/owner.json: '$ownerId' (expected 1-128 letters, digits, _ or -, and the two ids must differ)"
  }
}

$seedDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($Endpoint)) { $Endpoint = Get-SurrealUrl }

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

# Seeds are unconditional UPSERTs. Re-applying them on every launcher start
# overwrites operator edits to bundled skills/prompts (S-17). Import once per
# datastore; operators can force a re-import explicitly.
$seedStateDir = if ($env:APPDATA) { Join-Path $env:APPDATA 'phoenix' } else { Join-Path $HOME '.config/phoenix' }
$seedMarker = Join-Path $seedStateDir 'seed-import.done'
if ((Test-Path -LiteralPath $seedMarker) -and -not $env:PHOENIX_SEED_FORCE) {
  Write-Host "Seeds already imported ($seedMarker); set PHOENIX_SEED_FORCE=1 to re-apply."
  exit 0
}

Get-ChildItem -Path $seedDir -Filter "*.surql" -File | Sort-Object Name | ForEach-Object {
  Write-Host "Importing $($_.Name)"
  $sourceText = Get-Content -LiteralPath $_.FullName -Raw
  $resolvedText = $sourceText.Replace("'local-user'", "'$localOwner'").Replace("'__legacy__'", "'$legacyOwner'")
  $tempSeed = Join-Path $env:TEMP "phoenix-seed-$($_.Name)"
  try {
    [System.IO.File]::WriteAllText($tempSeed, $resolvedText, [System.Text.UTF8Encoding]::new($false))
    & $Cli import --endpoint $Endpoint --namespace $Namespace --database $Database --username $User --password $pass $tempSeed
    if ($LASTEXITCODE -ne 0) { throw "Failed to import $($_.Name)" }
  } finally {
    if (Test-Path -LiteralPath $tempSeed) { Remove-Item -LiteralPath $tempSeed -Force }
  }
}

[System.IO.Directory]::CreateDirectory($seedStateDir) | Out-Null
Set-Content -LiteralPath $seedMarker -Value (Get-Date -Format o) -Encoding ascii
