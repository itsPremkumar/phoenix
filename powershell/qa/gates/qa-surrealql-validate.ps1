# SurrealQL validation gate.
#
# Parses every checked-in *.surql file with `surreal validate` from the pinned
# SurrealDB CLI (resolved through powershell/shared/Phoenix.Surreal.ps1). The
# migrations directory is always scanned, and every other *.surql file in the
# repository is found with `rg --files -g '*.surql'`, excluding vendor and
# test-fixture trees. This gate needs no running database server and never
# writes to one.
#
# Two already-applied migrations do not parse under the 4.0.1 parser:
#   0001_base.surql            "Unexpected token `DEFINE`, expected the query to end"
#   0027_audit_unification.surql "Missing group idiom `owner_id` in statement selection"
# Applied migrations are append-only and checksum-verified, so they must never
# be edited to satisfy a newer parser. They are carried in the explicit legacy
# allowlist powershell/qa/surrealql-validate-allowlist.json. Any other invalid
# file is a failure and its CLI error is printed verbatim.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File powershell/qa/gates/qa-surrealql-validate.ps1
#   powershell -ExecutionPolicy Bypass -File powershell/qa/gates/qa-surrealql-validate.ps1 -ReportOnly
#
# Exit codes: 0 = every file valid or known-legacy (also -ReportOnly);
#             1 = a new invalid file, unusable CLI output, or the SurrealDB
#                 CLI could not be resolved.
param(
    [string]$Root,
    [string]$Migrations,
    [string]$Allowlist,
    [switch]$ReportOnly
)

$ErrorActionPreference = 'Stop'

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $Migrations) { $Migrations = Join-Path $Root 'crates/platform/storage/phoenix-storage-schema/migrations' }
if (-not $Allowlist) { $Allowlist = Join-Path $Root 'powershell/qa/surrealql-validate-allowlist.json' }

. (Join-Path $Root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $Root 'powershell/shared/Phoenix.Surreal.ps1')

function Get-RelativePath([string]$full) {
    $normalized = $full.Replace('\', '/')
    $rootNormalized = $Root.Replace('\', '/').TrimEnd('/')
    if ($normalized.StartsWith($rootNormalized + '/', [System.StringComparison]::OrdinalIgnoreCase)) {
        return $normalized.Substring($rootNormalized.Length + 1)
    }
    return $normalized.TrimStart('/')
}

# Vendor drops and test fixtures are not production SurrealQL; everything else
# in the working tree is validated.
$excludePattern = '(^|/)(vendor|node_modules)/|(^|/)(tests?|testdata|fixtures)/fixtures/|(^|/)fixtures/'

# ------------------------------------------------------------------ file set
$filesByKey = @{}
if (Test-Path -LiteralPath $Migrations) {
    foreach ($item in (Get-ChildItem -LiteralPath $Migrations -Recurse -File -Filter '*.surql')) {
        $rel = Get-RelativePath $item.FullName
        $filesByKey[$rel.ToLowerInvariant()] = $rel
    }
}
else {
    Write-Host "  NOTE  migrations directory not found: $(Get-RelativePath $Migrations)"
}

# Every other checked-in *.surql file. rg is preferred because it honours
# .gitignore; when it is absent, git's tracked+untracked (not ignored) list is
# the same file set. Having neither tool is a hard failure, never an empty scan
# that would read as a pass.
$rgLines = @()
$rg = Get-Command rg -ErrorAction SilentlyContinue
if ($rg) {
    & rg --files -g '*.surql' $Root 2>&1 | ForEach-Object { $rgLines += $_.ToString() }
    $rgExit = $LASTEXITCODE
    if ($rgExit -gt 1) {
        Write-Host '  FAIL  rg --files -g ''*.surql'' failed'
        $rgLines | ForEach-Object { Write-Host $_ }
        exit 1
    }
}
else {
    $git = Get-Command git -ErrorAction SilentlyContinue
    if (-not $git) {
        Write-Host '  FAIL  neither ripgrep (rg) nor git is available to enumerate *.surql files'
        exit 1
    }
    & git -C $Root ls-files -co --exclude-standard -- '*.surql' 2>&1 | ForEach-Object { $rgLines += $_.ToString() }
    if ($LASTEXITCODE -ne 0) {
        Write-Host '  FAIL  git ls-files -- ''*.surql'' failed'
        $rgLines | ForEach-Object { Write-Host $_ }
        exit 1
    }
}
foreach ($line in $rgLines) {
    $rel = Get-RelativePath $line.Trim()
    if ([string]::IsNullOrWhiteSpace($rel)) { continue }
    if ($rel -match $excludePattern) { continue }
    $filesByKey[$rel.ToLowerInvariant()] = $rel
}
$files = @($filesByKey.Values | Sort-Object)

if ($files.Count -eq 0) {
    Write-Host '  FAIL  no *.surql files found to validate'
    exit 1
}

# ------------------------------------------------------------------ allowlist
$allowEntries = @()
$allowProblem = $null
if (Test-Path -LiteralPath $Allowlist) {
    try {
        $allowRaw = Get-Content -LiteralPath $Allowlist -Raw | ConvertFrom-Json
        if ($null -ne $allowRaw.PSObject.Properties['entries']) { $allowEntries = @($allowRaw.entries) }
        else { $allowEntries = @($allowRaw) }
    }
    catch {
        $allowProblem = "allowlist is unparseable JSON: $(Get-RelativePath $Allowlist)"
    }
}
else {
    Write-Host "  NOTE  no allowlist at $(Get-RelativePath $Allowlist)"
}

$allowByFile = @{}
foreach ($entry in $allowEntries) {
    if ($null -eq $entry) { continue }
    $file = [string]$entry.file
    if ([string]::IsNullOrWhiteSpace($file)) { continue }
    $allowByFile[(Get-RelativePath $file).ToLowerInvariant()] = $entry
}

# ------------------------------------------------------------------ validate
$surrealExe = Resolve-SurrealExe
if (-not $surrealExe) {
    Write-Host "  FAIL  SurrealDB CLI not found; install the pinned $($script:SurrealVersion) component"
    exit 1
}
try {
    $prefix = @(Get-SurrealCommandPrefix -SurrealExe $surrealExe)
}
catch {
    Write-Host "  FAIL  $($_.Exception.Message)"
    exit 1
}

# Report the CLI that actually runs, not the pin. A different parser can accept
# or reject files the pinned one does not, so a mismatch is a failure rather
# than a silently different validation result.
$resolvedVersionOutput = (& $surrealExe @prefix --version 2>&1 | Out-String).Trim()
$resolvedVersionExit = $LASTEXITCODE
$resolvedVersion = if ($resolvedVersionExit -eq 0 -and -not [string]::IsNullOrWhiteSpace($resolvedVersionOutput)) {
    $resolvedVersionOutput
}
else {
    "unknown (--version exited $resolvedVersionExit)"
}
if ($resolvedVersionExit -ne 0 -or $resolvedVersion -notmatch [regex]::Escape($script:SurrealVersion)) {
    Write-Host "  FAIL  resolved SurrealDB CLI is not the pinned $($script:SurrealVersion): $resolvedVersion ($(Get-RelativePath $surrealExe))"
    exit 1
}

$previousPreference = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    $patterns = @($files | ForEach-Object { $Root.Replace('\', '/').TrimEnd('/') + '/' + $_ })
    $rawLines = @(& $surrealExe @prefix validate --json @patterns 2>&1 | ForEach-Object { $_.ToString() })
    $validateExit = $LASTEXITCODE
}
finally {
    $ErrorActionPreference = $previousPreference
}
$rawText = $rawLines -join "`n"

$document = $null
$start = $rawText.IndexOf('{')
$end = $rawText.LastIndexOf('}')
if ($start -ge 0 -and $end -gt $start) {
    try { $document = $rawText.Substring($start, $end - $start + 1) | ConvertFrom-Json }
    catch { $document = $null }
}
if ($null -eq $document -or $null -eq $document.PSObject.Properties['files']) {
    Write-Host "  FAIL  surreal validate produced no parseable result (exit $validateExit)"
    Write-Host $rawText
    exit 1
}

$resultsByPath = @{}
foreach ($result in @($document.files)) {
    if ($null -eq $result) { continue }
    $rel = Get-RelativePath ([string]$result.path).Trim()
    $resultsByPath[$rel.ToLowerInvariant()] = $result
}

# ------------------------------------------------------------------ report
Write-Host "SurrealQL validation (SurrealDB $resolvedVersion, pinned $($script:SurrealVersion), $(Get-RelativePath $surrealExe))"
$validCount = 0
$legacyCount = 0
$failures = @()
$allowSeen = @{}
foreach ($rel in $files) {
    $key = $rel.ToLowerInvariant()
    $result = $resultsByPath[$key]
    if ($null -eq $result) {
        $failures += "validator returned no result for $rel"
        Write-Host ("  {0,-12} {1}" -f 'FAIL', $rel)
        continue
    }
    if ($result.valid -eq $true) {
        $validCount++
        Write-Host ("  {0,-12} {1}" -f 'OK', $rel)
        continue
    }
    if ($allowByFile.ContainsKey($key)) {
        $legacyCount++
        $allowSeen[$key] = $true
        Write-Host ("  {0,-12} {1}" -f 'KNOWN-LEGACY', $rel)
        continue
    }
    $failures += "new invalid SurrealQL file: $rel"
    Write-Host ("  {0,-12} {1}" -f 'FAIL', $rel)
    Write-Host ([string]$result.error).TrimEnd()
}

foreach ($key in @($allowByFile.Keys | Sort-Object)) {
    if (-not $allowSeen.ContainsKey($key)) {
        Write-Host "  NOTE  allowlist entry no longer matches an invalid file; prune it: $($allowByFile[$key].file)"
    }
}

Write-Host "Summary: $($files.Count) file(s): $validCount valid, $legacyCount known-legacy, $($failures.Count) failure(s)"
if ($legacyCount -gt 0) {
    Write-Host 'Known-legacy allowlist (applied append-only migrations, never edited):'
    foreach ($key in @($allowSeen.Keys | Sort-Object)) {
        $entry = $allowByFile[$key]
        Write-Host "  $($entry.file) (since $($entry.since))"
        Write-Host "    $($entry.reason)"
    }
}
if ($allowProblem) {
    Write-Host "  FAIL  $allowProblem"
    $failures += $allowProblem
}
foreach ($failure in $failures) { Write-Host "  FAIL  $failure" }
Write-Host "  Allowlist: $(Get-RelativePath $Allowlist)"
if ($ReportOnly) { exit 0 }
exit $(if ($failures.Count -gt 0) { 1 } else { 0 })
