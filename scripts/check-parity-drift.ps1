# Reports mirrored parity route files that have drifted from their source.
# Non-destructive: never edits or deletes either crate.
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
$source = Join-Path $root 'crates/hosts/phoenix-api/src/routes/parity'
$mirror = Join-Path $root 'crates/hosts/phoenix-api-parity/src/routes'

if (-not (Test-Path $source) -or -not (Test-Path $mirror)) {
  Write-Host 'Parity drift check: source or mirror directory missing'
  exit 0
}

$drifted = @()
$missing = @()
$sourceFiles = Get-ChildItem -Path $source -Filter '*.rs' -File
foreach ($file in $sourceFiles) {
  $target = Join-Path $mirror $file.Name
  if (-not (Test-Path $target)) { $missing += $file.Name; continue }
  $a = (Get-FileHash $file.FullName).Hash
  $b = (Get-FileHash $target).Hash
  if ($a -ne $b) { $drifted += $file.Name }
}

Write-Host "Parity drift check: $($drifted.Count) drifted, $($missing.Count) missing"
foreach ($name in $drifted) { Write-Host "  DRIFTED  $name" }
foreach ($name in $missing) { Write-Host "  MISSING  $name" }

if ($ReportOnly -or ($drifted.Count -eq 0 -and $missing.Count -eq 0)) { exit 0 }
exit 1
