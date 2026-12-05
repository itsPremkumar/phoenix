# Reports parity route drift.
#
# Original layout: a single mirror crate at phoenix-api-parity/src/routes.
# Current layout: parity routes were split into phoenix-api-parity-* crates
# and `phoenix-api/src/routes/parity/mod.rs` re-exports them. When the old
# mirror is absent, verify that every re-export resolves to a real module
# instead of silently reporting success.
#
# Non-destructive: never edits or deletes either tree.
#
# CI (production-verification.yml) invokes this script with `-ReportOnly`.
# Historically that flag swallowed *all* failures, so the "Report parity
# mirror drift (non-blocking)" step could never turn red. It now only changes
# the detail printed on stdout; use -AllowDrift for a deliberate local waiver.
param([switch]$ReportOnly, [switch]$AllowDrift, [string]$Root)

$ErrorActionPreference = 'Stop'
$root = if ([string]::IsNullOrWhiteSpace($Root)) {
    Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
} else {
    (Resolve-Path -LiteralPath $Root).Path
}
$source = Join-Path $root 'crates/hosts/phoenix-api/src/routes/parity'
$mirror = Join-Path $root 'crates/hosts/phoenix-api-parity/src/routes'
$hosts = Join-Path $root 'crates/hosts'

$drifted = @()
$missing = @()

# A file that exists but contains only comments/blank lines is not a module:
# an emptied parity route file must be drift, not a resolved re-export.
$codePattern = '(?m)^\s*(?:#\[[^\]]*\]|pub(?:\([^)]*\))?\s+)?(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:fn|mod|struct|enum|trait|impl|use|const|static|type|macro_rules!)\b'

function Test-RustModule([string]$path) {
  if (-not (Test-Path -LiteralPath $path)) { return $false }
  $raw = Get-Content -LiteralPath $path -Raw
  if ([string]::IsNullOrWhiteSpace($raw)) { return $false }
  return [regex]::IsMatch($raw, $codePattern)
}

if ((Test-Path $source) -and (Test-Path $mirror)) {
  $sourceFiles = @(Get-ChildItem -Path $source -Filter '*.rs' -File)
  if ($sourceFiles.Count -eq 0) {
    $missing += '<no source parity files found>'
  }
  foreach ($file in $sourceFiles) {
    $target = Join-Path $mirror $file.Name
    if (-not (Test-Path $target)) { $missing += $file.Name; continue }
    $a = (Get-FileHash $file.FullName).Hash
    $b = (Get-FileHash $target).Hash
    if ($a -ne $b) { $drifted += $file.Name }
    elseif (-not (Test-RustModule $target)) { $missing += "$($file.Name) (empty/stub module)" }
  }
  Write-Host "Parity drift check (mirror): $($drifted.Count) drifted, $($missing.Count) missing"
}
elseif (Test-Path (Join-Path $source 'mod.rs')) {
  # Split-crate mode: check every `pub use phoenix_api_parity_*::module;`.
  $content = Get-Content -LiteralPath (Join-Path $source 'mod.rs') -Raw
  $matches = [regex]::Matches($content, '(?m)^\s*pub\s+use\s+(phoenix_api_parity_[a-z0-9_]+)::([a-z0-9_]+)\s*;')
  # Zero re-exports means the checker has no visibility into the split crates.
  # That is not success: fail closed instead of reporting an empty green run.
  if ($matches.Count -eq 0) {
    $missing += '<no parity re-exports found in mod.rs>'
  }
  foreach ($match in $matches) {
    $crate = $match.Groups[1].Value -replace '_', '-'
    $module = $match.Groups[2].Value
    $base = Join-Path (Join-Path $hosts $crate) 'src'
    $candidateFile = Join-Path $base "$module.rs"
    $candidateDir = Join-Path (Join-Path $base $module) 'mod.rs'
    # Some split crates declare modules with #[path = "peer/<name>.rs"].
    $candidateNested = Join-Path (Join-Path $base 'peer') "$module.rs"
    $candidates = @($candidateFile, $candidateDir, $candidateNested)
    $resolved = @($candidates | Where-Object { Test-RustModule $_ })
    if ($resolved.Count -eq 0) {
      $missing += "$($match.Groups[1].Value)::$module"
    }
  }
  Write-Host "Parity drift check (split crates): $($matches.Count) re-export(s), $($missing.Count) unresolved"
}
else {
  Write-Host 'Parity drift check: source directory missing'
  $missing += '<parity source directory missing>'
}

foreach ($name in $drifted) { Write-Host "  DRIFTED  $name" }
foreach ($name in $missing) { Write-Host "  MISSING  $name" }

if ($ReportOnly) {
  Write-Host "Report-only: printing the full drift report ($($drifted.Count) drifted, $($missing.Count) missing)."
}
if ($AllowDrift) {
  Write-Host 'AllowDrift: an explicit waiver was supplied; drift is not failing this run.'
  exit 0
}
if ($drifted.Count -gt 0 -or $missing.Count -gt 0) { exit 1 }
exit 0
