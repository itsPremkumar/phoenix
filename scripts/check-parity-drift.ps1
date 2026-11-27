# Reports parity route drift.
#
# Original layout: a single mirror crate at phoenix-api-parity/src/routes.
# Current layout: parity routes were split into phoenix-api-parity-* crates
# and `phoenix-api/src/routes/parity/mod.rs` re-exports them. When the old
# mirror is absent, verify that every re-export resolves to a real module
# instead of silently reporting success.
#
# Non-destructive: never edits or deletes either tree.
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
$source = Join-Path $root 'crates/hosts/phoenix-api/src/routes/parity'
$mirror = Join-Path $root 'crates/hosts/phoenix-api-parity/src/routes'
$hosts = Join-Path $root 'crates/hosts'

$drifted = @()
$missing = @()

if ((Test-Path $source) -and (Test-Path $mirror)) {
  $sourceFiles = Get-ChildItem -Path $source -Filter '*.rs' -File
  foreach ($file in $sourceFiles) {
    $target = Join-Path $mirror $file.Name
    if (-not (Test-Path $target)) { $missing += $file.Name; continue }
    $a = (Get-FileHash $file.FullName).Hash
    $b = (Get-FileHash $target).Hash
    if ($a -ne $b) { $drifted += $file.Name }
  }
  Write-Host "Parity drift check (mirror): $($drifted.Count) drifted, $($missing.Count) missing"
}
elseif (Test-Path (Join-Path $source 'mod.rs')) {
  # Split-crate mode: check every `pub use phoenix_api_parity_*::module;`.
  $content = Get-Content -LiteralPath (Join-Path $source 'mod.rs') -Raw
  $matches = [regex]::Matches($content, '(?m)^\s*pub\s+use\s+(phoenix_api_parity_[a-z0-9_]+)::([a-z0-9_]+)\s*;')
  foreach ($match in $matches) {
    $crate = $match.Groups[1].Value -replace '_', '-'
    $module = $match.Groups[2].Value
    $base = Join-Path (Join-Path $hosts $crate) 'src'
    $candidateFile = Join-Path $base "$module.rs"
    $candidateDir = Join-Path (Join-Path $base $module) 'mod.rs'
    # Some split crates declare modules with #[path = "peer/<name>.rs"].
    $candidateNested = Join-Path (Join-Path $base 'peer') "$module.rs"
    if (-not (Test-Path $candidateFile) -and -not (Test-Path $candidateDir) -and -not (Test-Path $candidateNested)) {
      $missing += "$($match.Groups[1].Value)::$module"
    }
  }
  Write-Host "Parity drift check (split crates): $($matches.Count) re-export(s), $($missing.Count) unresolved"
}
else {
  Write-Host 'Parity drift check: source directory missing'
  if (-not $ReportOnly) { exit 1 }
  exit 0
}

foreach ($name in $drifted) { Write-Host "  DRIFTED  $name" }
foreach ($name in $missing) { Write-Host "  MISSING  $name" }

if ($ReportOnly -or ($drifted.Count -eq 0 -and $missing.Count -eq 0)) { exit 0 }
exit 1
