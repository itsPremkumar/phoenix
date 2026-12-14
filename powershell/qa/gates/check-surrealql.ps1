# SurrealQL CLI validation gate.
#
# One blocking gate for the checked-in *.surql corpus:
#   1. Version pin - the SurrealDB database CLI must report the version pinned in
#      config/versions.json. The executable and command layout are resolved
#      through powershell/shared/Phoenix.Surreal.ps1 (which prefers the pinned
#      db component over a launcher's own CLI version).
#   2. Parse - delegates to powershell/qa/gates/qa-surrealql-validate.ps1, the
#      owner of the `surreal validate` run and of the explicit legacy allowlist
#      for already-applied migrations that the 4.0.1 parser rejects.
#      The same pinned parser also validates SurrealQL embedded in Rust sources
#      through scripts/qa/validate-rust-surrealql.mjs, ratcheted by
#      powershell/qa/rust-surrealql-allowlist.json (reviewed known-legacy
#      statements only; a statement the parser rejects must never be silently
#      accepted).
#   3. Format - runs `npx @surrealdb/surql-fmt --check` for every migration,
#      ratcheted by powershell/qa/surrealql-format-baseline.json. Applied
#      migrations are append-only and checksum-verified (see
#      crates/platform/storage/phoenix-storage-schema/src/migrations.rs), so a
#      formatter's pre-existing complaints are recorded in the baseline instead
#      of rewriting history. A file that is not baselined must be formatted.
#
# Fail closed: a missing or unparseable config/baseline, a missing SurrealDB
# CLI or npx, a version mismatch, or a filter that matches zero files exits 1.
# Nothing is silently skipped.
#
# Usage:
#   powershell -NoProfile -File powershell/qa/gates/check-surrealql.ps1
#
# Exit codes: 0 = pinned CLI, every file parses (or is known-legacy) and formats
#             (or is baselined); 1 = any failure or unavailable prerequisite.
param(
    [string]$Root,
    [string]$Migrations,
    [string]$FormatBaseline,
    [string]$RustAllowlist
)

$ErrorActionPreference = 'Stop'

# Pinned so CI and local runs classify files identically. Bump only together
# with a reviewed regeneration of the format baseline.
$FormatterPackage = '@surrealdb/surql-fmt@0.1.0-beta.3'

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $Migrations) { $Migrations = Join-Path $Root 'crates/platform/storage/phoenix-storage-schema/migrations' }
if (-not $FormatBaseline) { $FormatBaseline = Join-Path $Root 'powershell/qa/surrealql-format-baseline.json' }
if (-not $RustAllowlist) { $RustAllowlist = Join-Path $Root 'powershell/qa/rust-surrealql-allowlist.json' }

$failures = @()

function Add-Failure([string]$message) {
    $script:failures += $message
    Write-Host "  FAIL  $message"
}

function Get-RelativePath([string]$full) {
    $normalized = $full.Replace('\', '/')
    $rootNormalized = $Root.Replace('\', '/').TrimEnd('/')
    if ($normalized.StartsWith($rootNormalized + '/', [System.StringComparison]::OrdinalIgnoreCase)) {
        return $normalized.Substring($rootNormalized.Length + 1)
    }
    return $normalized.TrimStart('/')
}

try {
    . (Join-Path $Root 'powershell/shared/Phoenix.Config.ps1')
    . (Join-Path $Root 'powershell/shared/Phoenix.Console.ps1')
    . (Join-Path $Root 'powershell/shared/Phoenix.Surreal.ps1')
}
catch {
    Write-Host "  FAIL  cannot read config/versions.json: $($_.Exception.Message)"
    exit 1
}

# ------------------------------------------------------------------ version pin
Write-Host "SurrealDB version pin (config/versions.json: $($script:SurrealVersion))"
$surrealExe = $null
$resolveError = $null
try {
    $surrealExe = Resolve-SurrealExe
}
catch {
    $resolveError = $_.Exception.Message
}
if ($resolveError) {
    Add-Failure "cannot resolve the SurrealDB CLI: $resolveError"
}
elseif (-not $surrealExe) {
    Add-Failure "SurrealDB CLI not found; install the pinned $($script:SurrealVersion) component (powershell/entrypoints/install-surrealdb.ps1)"
}
else {
    try {
        if (Test-SurrealVersion -SurrealExe $surrealExe -Version $script:SurrealVersion) {
            Write-Host "  OK    $surrealExe"
        }
        else {
            $prefix = @(Get-SurrealCommandPrefix -SurrealExe $surrealExe)
            $observed = (& $surrealExe @prefix --version 2>&1 | Out-String).Trim()
            Add-Failure "SurrealDB CLI version mismatch: config/versions.json pins $($script:SurrealVersion), but $surrealExe reports '$observed'"
        }
    }
    catch {
        Add-Failure "cannot determine the SurrealDB CLI version from $surrealExe`: $($_.Exception.Message)"
    }
}

# ------------------------------------------------------------------ file set
$files = @()
if (Test-Path -LiteralPath $Migrations -PathType Container) {
    $files = @(Get-ChildItem -LiteralPath $Migrations -Recurse -File -Filter '*.surql' | Sort-Object FullName)
}
if ($files.Count -eq 0) {
    Add-Failure "no *.surql files found under $(Get-RelativePath $Migrations); a filter that matches nothing is a failure, never a pass"
}
else {
    Write-Host "Files: $($files.Count) *.surql under $(Get-RelativePath $Migrations)"
}

# ------------------------------------------------------------------ parse gate
if ($files.Count -gt 0) {
    $validateGate = Join-Path $Root 'powershell/qa/gates/qa-surrealql-validate.ps1'
    if (-not (Test-Path -LiteralPath $validateGate -PathType Leaf)) {
        Add-Failure "parse gate missing: $(Get-RelativePath $validateGate)"
    }
    else {
        & $validateGate -Root $Root -Migrations $Migrations
        if ($LASTEXITCODE -ne 0) {
            Add-Failure "surreal validate failed (see the table above); exit $LASTEXITCODE"
        }
    }
}

# ------------------------------------------------------------------ Rust-embedded SurrealQL
$rustValidator = Join-Path $Root 'scripts/qa/validate-rust-surrealql.mjs'
if (-not (Test-Path -LiteralPath $rustValidator -PathType Leaf)) {
    Add-Failure "Rust-embedded SurrealQL validator missing: $(Get-RelativePath $rustValidator)"
}
else {
    $node = $ExecutionContext.InvokeCommand.GetCommand('node', 'Application')
    if (-not $node) {
        Add-Failure "node not found; SurrealQL embedded in Rust sources is unvalidated ($(Get-RelativePath $rustValidator))"
    }
    else {
        $previousPreference = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            & $node.Source $rustValidator --root $Root --allowlist $RustAllowlist
            $rustExit = $LASTEXITCODE
        }
        finally {
            $ErrorActionPreference = $previousPreference
        }
        if ($rustExit -ne 0) {
            Add-Failure "Rust-embedded SurrealQL validation failed (see the report above); exit $rustExit"
        }
    }
}

# ------------------------------------------------------------------ format gate
if ($files.Count -gt 0) {
    $baselineByFile = @{}
    $baselineReady = $false
    if (-not (Test-Path -LiteralPath $FormatBaseline -PathType Leaf)) {
        Add-Failure "format baseline missing: $(Get-RelativePath $FormatBaseline)"
    }
    else {
        try {
            $baselineDocument = Get-Content -LiteralPath $FormatBaseline -Raw | ConvertFrom-Json
            if ($null -eq $baselineDocument.PSObject.Properties['entries']) {
                throw 'the document has no "entries" array'
            }
            foreach ($entry in @($baselineDocument.entries)) {
                if ($null -eq $entry) { continue }
                $file = [string]$entry.file
                if ([string]::IsNullOrWhiteSpace($file)) { continue }
                $baselineByFile[(Get-RelativePath $file).ToLowerInvariant()] = [string]$entry.status
            }
            if ($baselineDocument.PSObject.Properties['formatter_version'] -and
                [string]$baselineDocument.formatter_version -ne ($FormatterPackage.Split('@')[-1])) {
                Add-Failure "format baseline was recorded with surqlfmt $($baselineDocument.formatter_version) but the gate pins $($FormatterPackage.Split('@')[-1]); regenerate it after review"
            }
            else {
                $baselineReady = $true
            }
        }
        catch {
            Add-Failure "format baseline is unparseable JSON ($(Get-RelativePath $FormatBaseline)): $($_.Exception.Message)"
        }
    }

    if ($baselineReady) {
        $npx = Get-Command npx -ErrorAction SilentlyContinue
        if (-not $npx) {
            Add-Failure "npx not found; unvalidated by @surrealdb/surql-fmt: $(@($files | ForEach-Object { Get-RelativePath $_.FullName }) -join ', ')"
        }
        else {
            $previousPreference = $ErrorActionPreference
            $ErrorActionPreference = 'Continue'
            try {
                $formattedCount = 0
                $baselinedCount = 0
                foreach ($file in $files) {
                    $rel = Get-RelativePath $file.FullName
                    $text = @(& npx --yes $FormatterPackage --check $file.FullName 2>&1 | ForEach-Object { $_.ToString() }) -join "`n"
                    $code = $LASTEXITCODE
                    if ($code -eq 0) {
                        Write-Host ("  {0,-12} {1}" -f 'OK', $rel)
                        $formattedCount++
                        continue
                    }
                    if ($text -match '(?i)npm error|ERR!') {
                        Add-Failure "@surrealdb/surql-fmt could not be run (npx/npm error) for $rel; the file is unvalidated"
                        continue
                    }
                    $status = if ($text -match 'Unable to parse') { 'unparseable' } elseif ($text -match 'not formatted') { 'unformatted' } else { '' }
                    if (-not $status) {
                        Add-Failure "could not classify @surrealdb/surql-fmt output for $rel (exit $code): $($text.Trim())"
                        continue
                    }
                    $key = $rel.ToLowerInvariant()
                    if ($baselineByFile.ContainsKey($key)) {
                        $recorded = $baselineByFile[$key]
                        if ($recorded -and $recorded -ne $status) {
                            Write-Host ("  {0,-12} {1} (baseline records '{2}', observed '{3}')" -f 'KNOWN-LEGACY', $rel, $recorded, $status)
                        }
                        else {
                            Write-Host ("  {0,-12} {1}" -f 'KNOWN-LEGACY', $rel)
                        }
                        $baselinedCount++
                    }
                    else {
                        Add-Failure "surqlfmt $status`: $rel"
                        if ($status -eq 'unparseable') { Write-Host $text.TrimEnd() }
                    }
                }
                Write-Host "Formatter: $formattedCount formatted, $baselinedCount known-legacy"
            }
            finally {
                $ErrorActionPreference = $previousPreference
            }
        }
    }
}

# ------------------------------------------------------------------ summary
Write-Host ''
if ($failures.Count -gt 0) {
    Write-Host "SurrealQL gate FAILED: $($failures.Count) failure(s)"
    exit 1
}
Write-Host 'SurrealQL gate passed.'
exit 0
