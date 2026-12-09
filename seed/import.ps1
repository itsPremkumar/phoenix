# Applies every seed .surql file to the running Phoenix SurrealDB.
# Manual, DEV/DEMO-only importer: nothing imports unless the operator opts in
# with -Seed or PHOENIX_SEED_IMPORT=1. No application code knows about these files.
param(
  [string]$Endpoint = "",
  [string]$Namespace = "phoenix",
  [string]$Database = "phoenix",
  [string]$User = "root",
  [string]$Cli = "",
  [string]$PassFile = "",
  [int]$StartupTimeoutSeconds = 0,
  [switch]$WaitOnly,
  [switch]$Seed
)

$ErrorActionPreference = "Stop"

. (Join-Path (Split-Path -Parent $PSScriptRoot) 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path (Split-Path -Parent $PSScriptRoot) 'powershell/shared/Phoenix.Surreal.ps1')

$seedDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($Endpoint)) { $Endpoint = Get-SurrealUrl }

# Seeds are unconditional UPSERTs that write demo/company/skill/config rows into
# whatever database the endpoint points at, so they are DEV/DEMO data and never
# a production step. Import only when the operator opts in explicitly, and still
# only once per user profile (the completion marker): re-applying overwrites
# operator edits to bundled skills/prompts (S-17). A production install
# therefore does nothing by default.
$seedStateDir = if ($env:APPDATA) { Join-Path $env:APPDATA 'phoenix' } else { Join-Path $HOME '.config/phoenix' }
$seedMarker = Join-Path $seedStateDir 'seed-import.done'
if ((Test-Path -LiteralPath $seedMarker) -and -not $env:PHOENIX_SEED_FORCE -and -not $WaitOnly) {
  Write-Host "Seeds already imported ($seedMarker); set PHOENIX_SEED_FORCE=1 to re-apply."
  exit 0
}
$seedOptIn = $Seed.IsPresent -or ($env:PHOENIX_SEED_IMPORT -and $env:PHOENIX_SEED_IMPORT -notin @('0', 'false', 'no', 'off'))
if (-not $seedOptIn -and -not $WaitOnly) {
  Write-Host "Seed import skipped: dev/demo seed data is opt-in; pass -Seed or set PHOENIX_SEED_IMPORT=1 to import into $Endpoint."
  exit 0
}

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

# A scheduled launcher can start SurrealDB well before it finishes opening a
# large SurrealKV store. Do not race the first import against a guessed sleep;
# wait for the configured endpoint's health check instead.
if ($StartupTimeoutSeconds -le 0 -and $env:PHOENIX_SURREAL_STARTUP_TIMEOUT_SECONDS) {
  $parsedTimeout = 0
  if (-not [int]::TryParse($env:PHOENIX_SURREAL_STARTUP_TIMEOUT_SECONDS, [ref]$parsedTimeout)) {
    throw "PHOENIX_SURREAL_STARTUP_TIMEOUT_SECONDS must be an integer."
  }
  $StartupTimeoutSeconds = $parsedTimeout
}
if ($StartupTimeoutSeconds -le 0) {
  $configPath = if ($env:PHOENIX_CONFIG) { $env:PHOENIX_CONFIG } else { Join-Path $script:RepoRoot 'phoenix.toml' }
  if (Test-Path -LiteralPath $configPath) {
    $configText = Get-Content -LiteralPath $configPath -Raw
    $storeSection = [regex]::Match($configText, '(?ms)^\[service\.store\]\s*(.*?)(?=^\[|\z)')
    if ($storeSection.Success) {
      $timeoutMatch = [regex]::Match($storeSection.Groups[1].Value, '(?m)^\s*startup_seconds\s*=\s*(\d+)\s*(?:#.*)?$')
      if ($timeoutMatch.Success) { $StartupTimeoutSeconds = [int]$timeoutMatch.Groups[1].Value }
    }
  }
}
if ($StartupTimeoutSeconds -le 0) {
  $defaultsPath = Join-Path $script:RepoRoot 'config/defaults/service.toml'
  $defaultsText = Get-Content -LiteralPath $defaultsPath -Raw
  $timeoutMatch = [regex]::Match($defaultsText, '(?m)^service_store_startup_seconds\s*=\s*(\d+)\s*(?:#.*)?$')
  if (-not $timeoutMatch.Success) { throw "service-store startup timeout is missing from $defaultsPath." }
  $StartupTimeoutSeconds = [int]$timeoutMatch.Groups[1].Value
}
if ($StartupTimeoutSeconds -lt 1 -or $StartupTimeoutSeconds -gt 600) {
  throw "SurrealDB startup timeout must be between 1 and 600 seconds; received $StartupTimeoutSeconds."
}

$endpointUri = [Uri]$Endpoint
$healthUriBuilder = [UriBuilder]$endpointUri
$healthUriBuilder.Scheme = if ($endpointUri.Scheme -eq 'wss') { 'https' } else { 'http' }
$healthUriBuilder.Path = '/health'
$healthUriBuilder.Query = ''
$healthUriBuilder.Fragment = ''
$healthUrl = $healthUriBuilder.Uri.AbsoluteUri

function Wait-ForSurrealHealth([string]$Url, [DateTime]$Deadline) {
  $delayMs = 250
  while ([DateTime]::UtcNow -lt $Deadline) {
    try {
      $remainingSeconds = [Math]::Max(1, [int][Math]::Ceiling(($Deadline - [DateTime]::UtcNow).TotalSeconds))
      $requestTimeout = [Math]::Min(3, $remainingSeconds)
      $health = Invoke-WebRequest -Uri $Url -UseBasicParsing -TimeoutSec $requestTimeout -ErrorAction Stop
      if ($health.StatusCode -ge 200 -and $health.StatusCode -lt 300) { return $true }
    } catch {
      # Keep polling until the bounded deadline; transient startup failures are expected.
    }
    $remainingMilliseconds = [int][Math]::Max(1, ($Deadline - [DateTime]::UtcNow).TotalMilliseconds)
    Start-Sleep -Milliseconds ([Math]::Min($delayMs, $remainingMilliseconds))
    $delayMs = [Math]::Min(2000, [int]($delayMs * 1.5))
  }
  return $false
}

# SurrealDB's CLI `import` operation uses the HTTP `/import` endpoint. Phoenix
# storage clients use ws(s):// for RPC, but passing that scheme to `surreal
# import` selects an RPC path that cannot run imports against SurrealKV.
$importUriBuilder = [UriBuilder]$endpointUri
$importUriBuilder.Scheme = switch ($endpointUri.Scheme) {
  'ws' { 'http' }
  'wss' { 'https' }
  default { $endpointUri.Scheme }
}
$importUriBuilder.Path = ''
$importUriBuilder.Query = ''
$importUriBuilder.Fragment = ''
$importEndpoint = $importUriBuilder.Uri.AbsoluteUri.TrimEnd('/')
$deadline = [DateTime]::UtcNow.AddSeconds($StartupTimeoutSeconds)
if (-not (Wait-ForSurrealHealth -Url $healthUrl -Deadline $deadline)) {
  throw "SurrealDB health endpoint $healthUrl did not become ready within $StartupTimeoutSeconds seconds; no seed files were imported."
}
if ($WaitOnly) {
  Write-Host "SurrealDB health check passed at $healthUrl."
  exit 0
}

# Resolve operator-specific locations only when imports are actually needed.
# Explicit parameters and environment overrides win over the discovered paths.
if ([string]::IsNullOrWhiteSpace($PassFile)) {
  if ($env:APPDATA) {
    $PassFile = Join-Path $env:APPDATA "phoenix\store.pass"
  } else {
    $PassFile = Join-Path $HOME ".config\phoenix\store.pass"
  }
}
# Resolve the pinned component, never the newest directory or whatever is on
# PATH: seeds written by a different SurrealDB version may not import cleanly.
if ([string]::IsNullOrWhiteSpace($Cli)) { $Cli = $env:SURREAL_CLI }
$Cli = Assert-SurrealExe -SurrealExe $Cli
if ([string]::IsNullOrWhiteSpace($PassFile) -or -not (Test-Path -LiteralPath $PassFile)) {
  throw "SurrealDB credentials file was not found at $PassFile."
}
$pass = (Get-Content -LiteralPath $PassFile -Raw).Trim()

# The import credential reaches the child through SURREAL_PASS, never argv:
# the process command line is readable by every local user.
$savedSurrealPass = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
[Environment]::SetEnvironmentVariable('SURREAL_PASS', $pass)
try {
  Get-ChildItem -Path $seedDir -Filter "*.surql" -File | Sort-Object Name | ForEach-Object {
    Write-Host "Importing $($_.Name)"
    $sourceText = Get-Content -LiteralPath $_.FullName -Raw
    # The CLI import endpoint requires OPTION IMPORT as the first statement.
    # Seed files contain UPSERTs only, so suppressing live side effects is safe.
    $resolvedText = "OPTION IMPORT;`n" + $sourceText.Replace("'local-user'", "'$localOwner'").Replace("'__legacy__'", "'$legacyOwner'")
    $tempSeed = Join-Path $env:TEMP "phoenix-seed-$($_.Name)"
    try {
      [System.IO.File]::WriteAllText($tempSeed, $resolvedText, [System.Text.UTF8Encoding]::new($false))
      $attempt = 0
      $retryDelayMs = 250
      $retryDeadline = [DateTime]::UtcNow.AddSeconds([Math]::Min($StartupTimeoutSeconds, 120))
      while ($true) {
        $attempt++
        $importOutput = & $Cli import --endpoint $importEndpoint --namespace $Namespace --database $Database --username $User $tempSeed 2>&1
        $exitCode = $LASTEXITCODE
        if ($exitCode -eq 0) {
          $importOutput | ForEach-Object { Write-Output $_ }
          break
        }

        $diagnostic = ($importOutput | ForEach-Object { [string]$_ }) -join "`n"
        $transientConnectionFailure = $diagnostic -match '(?i)(10061|actively refused|connection refused|connection reset|timed out|websocket.*(?:connect|error)|could not connect)'
        if (-not $transientConnectionFailure) {
          $safeDiagnostic = $diagnostic.Replace($pass, '<redacted>')
          throw "Failed to import $($_.Name) (exit code $exitCode): $safeDiagnostic"
        }
        if ([DateTime]::UtcNow -ge $retryDeadline) {
          throw "Failed to import $($_.Name) after $attempt attempts because SurrealDB kept refusing or closing the connection. Health endpoint: $healthUrl."
        }

        Write-Warning "SurrealDB connection dropped while importing $($_.Name); waiting for health and retrying (attempt $attempt)."
        Start-Sleep -Milliseconds $retryDelayMs
        if (-not (Wait-ForSurrealHealth -Url $healthUrl -Deadline $retryDeadline)) {
          throw "SurrealDB health endpoint $healthUrl did not recover while importing $($_.Name); no completion marker was written."
        }
        $retryDelayMs = [Math]::Min(2000, [int]($retryDelayMs * 1.5))
      }
    } finally {
      if (Test-Path -LiteralPath $tempSeed) { Remove-Item -LiteralPath $tempSeed -Force }
    }
  }
} finally {
  [Environment]::SetEnvironmentVariable('SURREAL_PASS', $savedSurrealPass)
}

[System.IO.Directory]::CreateDirectory($seedStateDir) | Out-Null
Set-Content -LiteralPath $seedMarker -Value (Get-Date -Format o) -Encoding ascii
