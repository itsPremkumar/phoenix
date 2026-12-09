# SurrealKit static-analysis gate (read-only).
#
# Runs `surrealkit check` over Phoenix's schema module. This gate is static
# analysis only: it never runs sync, rollout (or rollout baseline), seed, setup
# or apply. Phoenix's migration runner
# (crates/platform/storage/phoenix-storage-schema/src/migrations.rs) is the only
# schema authority; SurrealKit reads the same files and reports contract
# violations without contacting a database.
#
# Fail closed: a missing surrealkit binary, a binary without the `check`
# command, a missing/empty config, a config declaring a database target or
# seed/rollout/snapshot/setup section, a schema filter matching zero files, or
# any check finding exits 1. Nothing is silently skipped.
#
# Usage:
#   powershell -NoProfile -File powershell/qa/gates/check-surrealkit.ps1
#   powershell -NoProfile -File powershell/qa/gates/check-surrealkit.ps1 -SurrealKitExe C:\tools\surrealkit.exe
#
# Exit codes: 0 = check ran with no findings; 1 = a failure or an unavailable
# prerequisite.
param(
    [string]$SchemaProject,
    [string]$SchemaDir,
    [string]$Config,
    [string]$SurrealKitExe
)

$ErrorActionPreference = 'Stop'

function Fail([string]$message) {
    Write-Host "  FAIL  $message"
    exit 1
}

$repoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
if (-not $SchemaProject) { $SchemaProject = Join-Path $repoRoot 'crates/platform/storage/phoenix-storage-schema' }
if (-not (Test-Path -LiteralPath $SchemaProject -PathType Container)) {
    Fail "schema project not found: $SchemaProject"
}
$SchemaProject = (Resolve-Path -LiteralPath $SchemaProject).Path
if (-not $SchemaDir) { $SchemaDir = Join-Path $SchemaProject 'migrations' }
if (-not $Config) { $Config = Join-Path $SchemaProject 'surrealkit.toml' }

# ------------------------------------------------------------------ tool
if (-not $SurrealKitExe) {
    $command = Get-Command surrealkit -ErrorAction SilentlyContinue
    if ($command) { $SurrealKitExe = $command.Source }
}
if (-not $SurrealKitExe -or -not (Test-Path -LiteralPath $SurrealKitExe -PathType Leaf)) {
    Fail 'surrealkit not found. Install a pinned release (GitHub release asset for v<version>) or pass -SurrealKitExe.'
}
$SurrealKitExe = (Resolve-Path -LiteralPath $SurrealKitExe).Path

# Native stderr becomes a PowerShell error record; capture it as text instead of
# letting the host render it, so the gate can print one actionable message.
$previousPreference = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    $versionOutput = (@(& $SurrealKitExe --version 2>&1 | ForEach-Object { $_.ToString() }) -join "`n").Trim()
    $versionExit = $LASTEXITCODE

    # The `check` command existed in SurrealKit 1.0.0-beta.3 but was removed from
    # released builds by 1.0.0-beta.5 (the current release ships `compile`
    # instead). Probe the installed binary instead of assuming it exists.
    $checkHelp = (@(& $SurrealKitExe check --help 2>&1 | ForEach-Object { $_.ToString() }) -join "`n").Trim()
    $checkHelpExit = $LASTEXITCODE
}
finally {
    $ErrorActionPreference = $previousPreference
}
if ($versionExit -ne 0) {
    Fail "surrealkit --version failed at $SurrealKitExe`: $versionOutput"
}
if ($checkHelpExit -ne 0) {
    Fail "surrealkit ($versionOutput) does not provide the ``check`` static-analysis command. Pin a build that has it. Output: $checkHelp"
}

# ------------------------------------------------------------------ config
if (-not (Test-Path -LiteralPath $Config -PathType Leaf)) {
    Fail "surrealkit config not found: $Config"
}
try {
    $configText = Get-Content -LiteralPath $Config -Raw
}
catch {
    Fail "cannot read surrealkit config $Config`: $($_.Exception.Message)"
}
if ([string]::IsNullOrWhiteSpace($configText)) {
    Fail "surrealkit config is empty: $Config"
}

# Static analysis only: a target or a seed/rollout/snapshot/setup section would
# invite database writes. Reject them before the tool ever reads the file.
$lineNumber = 0
foreach ($rawLine in ($configText -split "`r?`n")) {
    $lineNumber++
    $line = ($rawLine -replace '#.*$', '').Trim()
    if (-not $line) { continue }
    if ($line -match '^\[target\.') {
        Fail "config declares a database target at line ${lineNumber}: '$rawLine'. SurrealKit is static-analysis only here; remove [target.*]."
    }
    if ($line -match '^\[[^\]]*(seed|rollout|snapshot|setup)[^\]]*\]') {
        Fail "config declares a seed/rollout/snapshot/setup section at line ${lineNumber}: '$rawLine'. SurrealKit is static-analysis only here."
    }
    if ($line -match '^(seed|rollout|snapshot|setup)\s*=') {
        Fail "config sets a seed/rollout/snapshot/setup option at line ${lineNumber}: '$rawLine'. SurrealKit is static-analysis only here."
    }
}

# ------------------------------------------------------------------ file set
$files = @()
if (Test-Path -LiteralPath $SchemaDir -PathType Container) {
    $files = @(Get-ChildItem -LiteralPath $SchemaDir -Recurse -File -Filter '*.surql' | Sort-Object FullName)
}
if ($files.Count -eq 0) {
    Fail "no *.surql files found under $SchemaDir; a filter that matches nothing is a failure, never a pass"
}

# ------------------------------------------------------------------ check
Write-Host "SurrealKit $versionOutput static analysis ($($files.Count) *.surql under $SchemaDir)"
$previousPreference = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    Push-Location -LiteralPath $SchemaProject
    try {
        $output = @(& $SurrealKitExe --folder . check 2>&1 | ForEach-Object { $_.ToString() })
        $checkExit = $LASTEXITCODE
    }
    finally {
        Pop-Location
    }
}
finally {
    $ErrorActionPreference = $previousPreference
}
$output | ForEach-Object { Write-Host $_ }
if ($checkExit -ne 0) {
    Fail "surrealkit check reported findings (exit $checkExit)"
}

Write-Host 'SurrealKit check passed.'
exit 0
