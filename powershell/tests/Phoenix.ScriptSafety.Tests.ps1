# Static source scan for failure-hiding patterns in the repository scripts.
#
# Rules:
#   out-null-native   `| Out-Null` on a statement that invokes a native command
#                     (call operator or a known executable), or on
#                     `Start-Process ... -Wait` (the process exit code is lost).
#   silently-continue `SilentlyContinue`, for example
#                     `-ErrorAction SilentlyContinue`. A must-succeed step must
#                     use `-ErrorAction Stop` (inside try/catch) instead.
#                     `$ProgressPreference` only controls progress records and
#                     is excluded from this rule.
#
# Every accepted hit must be listed with a reason in
# script-safety-allowlist.json next to this file. New hits fail the test.
# Usage:
#   powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Phoenix.ScriptSafety.Tests.ps1
#   ... -List   (print every hit as JSON; used to regenerate the allowlist)
param([switch]$List)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$allowlistPath = Join-Path $PSScriptRoot 'script-safety-allowlist.json'

function Get-RelativeRepoPath([string]$full) {
    return $full.Substring($root.Length + 1).Replace('\', '/')
}

# Join PowerShell continuation lines (trailing backtick or pipe, or a leading
# pipe) so a native command split across lines is judged as one statement.
function Get-LogicalStatements([string[]]$lines) {
    $statements = [System.Collections.Generic.List[object]]::new()
    $current = ''
    $startLine = 0
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $line = $lines[$i]
        if ([string]::IsNullOrWhiteSpace($current)) {
            $current = $line.Trim()
            $startLine = $i + 1
        }
        else {
            $current = "$current $($line.Trim())"
        }
        $trimmed = $line.TrimEnd()
        $next = if ($i + 1 -lt $lines.Count) { $lines[$i + 1].TrimStart() } else { '' }
        $continues = $trimmed.EndsWith('`') -or $trimmed.EndsWith('|') -or $next.StartsWith('|')
        if (-not $continues) {
            # Both rules require one of these literals. Keep scanning every
            # continuation line, but allocate objects only for candidate statements.
            if ($current -match 'SilentlyContinue|Out-Null') {
                $statements.Add([pscustomobject]@{ Line = $startLine; Text = $current })
            }
            $current = ''
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($current)) {
        $statements.Add([pscustomobject]@{ Line = $startLine; Text = $current })
    }
    return $statements
}

# Executables the repository scripts invoke directly. `&` covers the rest
# (`& $Exe ...`, `& $Cli ...`).
$nativeCommandPattern = '(?i)(?:^|[|;({]\s*)(cargo|git|node|bun|npm|npx|pnpm|yarn|rustup|rustc|docker|podman|wsl|sccache|powershell|pwsh|surreal[\w-]*|phoenix|dotnet|taskkill|cmd)(\.exe)?\b'

$files = @()
$files += @(Get-ChildItem -LiteralPath (Join-Path $root 'powershell') -Recurse -File -Filter '*.ps1')
$files += @(Get-ChildItem -LiteralPath (Join-Path $root 'scripts') -Recurse -File |
    Where-Object { $_.Extension -in @('.ps1', '.mjs', '.js') })
# This scanner is exempt from its own rules: its pattern definitions and
# allowlist documentation necessarily contain the text it looks for.
$files = @($files | Where-Object { $_.FullName -ne $PSCommandPath } | Sort-Object FullName)

$hits = @()
foreach ($file in $files) {
    $lines = [System.IO.File]::ReadAllLines($file.FullName)
    $rel = Get-RelativeRepoPath $file.FullName
    foreach ($statement in (Get-LogicalStatements $lines)) {
        $first = $lines[$statement.Line - 1].Trim()
        # Skip whole-line comments: prose about a pattern is not the pattern.
        if ($first.StartsWith('#')) { continue }
        if ($statement.Text -match '\|\s*Out-Null') {
            $isNative = $statement.Text -match '&\s*(\$|\(|[''"]?[A-Za-z])' -or $statement.Text -match $nativeCommandPattern
            $waits = $statement.Text -match 'Start-Process\b' -and $statement.Text -match '-Wait\b'
            if ($isNative -or $waits) {
                $hits += [pscustomobject]@{ rule = 'out-null-native'; file = $rel; line = $statement.Line; text = $first }
            }
        }
        $progressOnly = $statement.Text -match '^\$ProgressPreference\s*='
        if ($first -match 'SilentlyContinue' -and -not $progressOnly) {
            $hits += [pscustomobject]@{ rule = 'silently-continue'; file = $rel; line = $statement.Line; text = $first }
        }
    }
}

if ($List) {
    $hits | ConvertTo-Json -Depth 4
    return
}

if (-not (Test-Path -LiteralPath $allowlistPath)) {
    throw "Missing allowlist: $allowlistPath"
}
$data = Get-Content -LiteralPath $allowlistPath -Raw | ConvertFrom-Json
$entries = @($data.entries)
$allow = @{}
foreach ($entry in $entries) {
    if (-not $entry.rule -or -not $entry.file -or -not $entry.text) {
        throw "Allowlist entry is missing rule/file/text: $($entry | ConvertTo-Json -Compress)"
    }
    if ([string]::IsNullOrWhiteSpace([string]$entry.reason)) {
        throw "Allowlist entry has no reason: $($entry.file): $($entry.text)"
    }
    $key = "$($entry.rule)|$($entry.file)|$($entry.text)"
    if ($allow.ContainsKey($key)) { throw "Duplicate allowlist entry: $key" }
    $allow[$key] = $entry.reason
}

$newHits = @()
$allowed = 0
$used = @{}
foreach ($hit in $hits) {
    $key = "$($hit.rule)|$($hit.file)|$($hit.text)"
    if ($allow.ContainsKey($key)) {
        $allowed++
        $used[$key] = $true
    }
    else {
        $newHits += "$($hit.file):$($hit.line) [$($hit.rule)] $($hit.text)"
    }
}

Write-Host "Script safety: $($files.Count) file(s) scanned, $($hits.Count) hit(s), $allowed allowlisted, $($newHits.Count) new"
foreach ($stale in ($allow.Keys | Where-Object { -not $used.ContainsKey($_) })) {
    Write-Host "note: allowlist entry no longer matches any hit (prune it): $stale" -ForegroundColor DarkGray
}
if ($newHits.Count -gt 0) {
    foreach ($hit in $newHits) { Write-Host "NEW HIT: $hit" -ForegroundColor Red }
    Write-Host 'Fix the hit, or add an entry with a reason to powershell/tests/script-safety-allowlist.json.' -ForegroundColor Red
    exit 1
}
Write-Host 'Phoenix.ScriptSafety tests passed'
