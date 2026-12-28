# W0 governance: plugin-format ledger gate.
#
# Snapshots the externally visible plugin surface from source (plugin IDs,
# required routes, tool names, service keys and health endpoints) using the same
# parsing style as powershell/qa/gates/qa-plugin-reachability.ps1. Compares the snapshot to
# the checked-in ledger; every removed item must have a migration entry in
# docs/PLUGIN_MIGRATIONS.md. A failing run retains the removed items in the
# emitted ledger with pending_migration = true so the gate cannot silently
# "forget" them.
#
# Also checks status doc consistency: docs/STATUS.md must be the generated
# document (banner) and, when qa/status.json exists, must carry its
# generated_utc. The ledger file itself is never scanned as a source artifact.
#
# Non-destructive: it only writes qa/plugin-format-ledger.json.
# No source file is changed.
param(
    [string]$Root,
    [string]$Baseline,
    [string]$Out,
    [string]$Migrations,
    [string]$StatusDoc,
    [string]$StatusJson,
    [switch]$ReportOnly
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\lib\qa-source-scan.ps1')
$Root = Resolve-QaRoot -Root $Root -ScriptPath $MyInvocation.MyCommand.Path
if (-not $Baseline) { $Baseline = Join-Path $Root 'qa/plugin-format-ledger.json' }
if (-not $Out) { $Out = $Baseline }
if (-not $Migrations) { $Migrations = Join-Path $Root 'docs/PLUGIN_MIGRATIONS.md' }
if (-not $StatusDoc) { $StatusDoc = Join-Path $Root 'docs/STATUS.md' }
if (-not $StatusJson) { $StatusJson = Join-Path $Root 'qa/status.json' }

$constPattern    = '(?m)(?:pub\s+)?const\s+(\w+)\s*:\s*&(?:\s*''static\s*)?str\s*=\s*"([^"]+)"'
$toolImplPattern = '(?ms)impl[^\r\n]*\bPhoenixTool\s+for\s+(\w+)[^\r\n]*\{(?<body>.*?)^\}'

$implPattern = Get-QaPluginImplementationPattern

# ------------------------------------------------------------------ sources
$rustSources = @(Get-QaPluginRustSource -Root $Root)

$toolNameByType = Get-QaPluginToolNamesByType -Sources $rustSources `
    -ToolImplementationPattern $toolImplPattern

# ------------------------------------------------------ plugin surfaces
$currentItems = [System.Collections.Generic.List[object]]::new()
$pluginImplementations = @(Get-QaPluginImplementation -Sources $rustSources `
    -ImplementationPattern $implPattern -ConstantPattern $constPattern)
$pluginCount = $pluginImplementations.Count
foreach ($plugin in $pluginImplementations) {
    $source = $plugin.Source
    $id = $plugin.Id
    $registrations = Get-QaPluginRegistration -ActivationBody $plugin.ActivationBody `
        -Constants $plugin.Constants -PluginId $id -ToolNameByType $toolNameByType
    $values = [System.Collections.Generic.List[string]]::new()
    $values.Add($id) | Out-Null
    foreach ($value in $registrations.Routes) { $values.Add($value) | Out-Null }
    foreach ($value in $registrations.Tools) { $values.Add($value) | Out-Null }
    foreach ($value in $registrations.Services) { $values.Add($value) | Out-Null }
    foreach ($value in $registrations.Health) { $values.Add($value) | Out-Null }

    $kinds = @('plugin_id', 'route', 'tool', 'service', 'health_endpoint')
    foreach ($kind in $kinds) {
        foreach ($value in ($values | Select-Object -Unique)) {
            $isRoute = $value -match '^/'
            $isHealth = $value -match 'health'
            $kindMatches = switch ($kind) {
                'plugin_id'      { $value -match '^phoenix\.' }
                'route'          { $isRoute -and -not $isHealth }
                'health_endpoint' { $isRoute -and $isHealth }
                'tool'           { (-not $isRoute) -and $toolNameByType.Values -contains $value }
                'service'        { (-not $isRoute) -and $value -notmatch '^phoenix\.' -and $toolNameByType.Values -notcontains $value }
            }
            if ($kindMatches) {
                $currentItems.Add([pscustomobject][ordered]@{
                    kind = $kind; value = $value; plugin = $id; source = $source.Rel
                }) | Out-Null
            }
        }
    }
}

$currentByKey = @{}
foreach ($item in $currentItems) {
    $currentByKey["$($item.kind)|$($item.value)"] = $item
}

# ------------------------------------------------------------------ baseline
$baselineItems = @()
$baselineProblem = $null
if (Test-Path -LiteralPath $Baseline) {
    try {
        $baselineRaw = Get-Content -LiteralPath $Baseline -Raw | ConvertFrom-Json
        if ($null -ne $baselineRaw.PSObject.Properties['items']) { $baselineItems = @($baselineRaw.items) }
        else { $baselineItems = @($baselineRaw) }
    }
    catch {
        $baselineProblem = 'baseline ledger is unparseable JSON'
    }
}

$removed = @()
foreach ($item in $baselineItems) {
    if ($null -eq $item) { continue }
    $kind = [string](Get-QaPropertyValue -Source $item -Name 'kind' -Default '')
    $value = [string](Get-QaPropertyValue -Source $item -Name 'value' -Default '')
    if ([string]::IsNullOrWhiteSpace($kind) -or [string]::IsNullOrWhiteSpace($value)) { continue }
    if (-not $currentByKey.ContainsKey("$kind|$value")) {
        $removed += [pscustomobject][ordered]@{
            kind = $kind; value = $value
            plugin = [string](Get-QaPropertyValue -Source $item -Name 'plugin' -Default '')
        }
    }
}

# ------------------------------------------------------------ migration doc
$migrationCells = @()
if (Test-Path -LiteralPath $Migrations) {
    foreach ($line in (Get-Content -LiteralPath $Migrations)) {
        if ($line -notmatch '^\s*\|') { continue }
        foreach ($cell in ($line -split '\|')) {
            # Markdown code spans in a cell are formatting, not part of the
            # value: strip leading/trailing backticks before comparing.
            $cellValue = $cell.Trim().Trim([char]0x60)
            if ($cellValue -and $cellValue -notmatch '^[-:]+$' -and $cellValue -ne 'Kind') {
                $migrationCells += $cellValue
            }
        }
    }
}

$failures = @()
if ($baselineProblem) { $failures += $baselineProblem }
foreach ($item in $removed) {
    $found = @($migrationCells | Where-Object {
        $_ -ieq $item.value -or $_ -ieq "$($item.kind):$($item.value)" -or $_ -ieq $item.plugin -or
        (($_ -split '\s*->\s*')[0].Trim([char]0x60)) -ieq $item.value
    }).Count -gt 0
    if (-not $found) {
        $failures += "removed $($item.kind) '$($item.value)' has no migration entry in $(Get-QaRelativePath -Root $Root -FullPath $Migrations)"
    }
}

# Status doc consistency: the checked-in doc must be the generated one. When
# status.json exists its generated_utc must be present in the doc as well.
if (Test-Path -LiteralPath $StatusDoc) {
    $docText = Get-Content -LiteralPath $StatusDoc -Raw
    if ($docText -notmatch 'GENERATED by scripts/production-inventory\.mjs' -or
        $docText -notmatch 'DO NOT HAND-EDIT') {
        $failures += "$(Get-QaRelativePath -Root $Root -FullPath $StatusDoc) is missing the generated banner"
    }
    if (Test-Path -LiteralPath $StatusJson) {
        try {
            $statusRaw = Get-Content -LiteralPath $StatusJson -Raw | ConvertFrom-Json
            $stamp = [string](Get-QaPropertyValue -Source $statusRaw -Name 'generated_utc' -Default '')
            if ([string]::IsNullOrWhiteSpace($stamp) -or -not $docText.Contains($stamp)) {
                $failures += "$(Get-QaRelativePath -Root $Root -FullPath $StatusDoc) does not match $(Get-QaRelativePath -Root $Root -FullPath $StatusJson) generated_utc"
            }
        }
        catch {
            $failures += "$(Get-QaRelativePath -Root $Root -FullPath $StatusJson) is unparseable JSON"
        }
    }
}

# On a failing run the removed items are retained in the emitted ledger with
# pending_migration = true. The gate therefore keeps failing on the next run
# until a migration row exists; it cannot "forget" a removal by rewriting the
# baseline.
$ledgerItems = @($currentItems | Sort-Object kind, value, source)
if ($failures.Count -gt 0) {
    foreach ($item in $removed) {
        $ledgerItems += [pscustomobject][ordered]@{
            kind              = $item.kind
            value             = $item.value
            plugin            = $item.plugin
            source            = 'baseline'
            pending_migration = $true
        }
    }
    $ledgerItems = @($ledgerItems | Sort-Object kind, value, source)
}

$ledger = [pscustomobject][ordered]@{
    schema_version = 1
    checker        = 'scripts/qa-plugin-format.ps1'
    generated_utc  = [DateTime]::UtcNow.ToString('o')
    method         = 'Source snapshot of PhoenixPlugin IDs, register_required_route/register_tool/register_service, health endpoints and ToolSpec names; cfg(test) code excluded; removals compared to the previous ledger and required to have a docs/PLUGIN_MIGRATIONS.md entry'
    baseline       = Get-QaRelativePath -Root $Root -FullPath $Baseline
    summary        = [pscustomobject][ordered]@{
        rust_files_scanned = $rustSources.Count
        plugin_definitions = $pluginCount
        snapshot_items     = $currentItems.Count
        baseline_items     = $baselineItems.Count
        removed_items      = $removed.Count
        failures           = $failures.Count
    }
    removed  = @($removed)
    failures = @($failures)
    items    = @($ledgerItems)
}

$ledgerRel = Get-QaRelativePath -Root $Root -FullPath $Out
$outDir = Split-Path -Parent $Out
if (-not (Test-Path -LiteralPath $outDir)) { New-Item -ItemType Directory -Path $outDir -Force | Out-Null }
$ledger | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Out -Encoding utf8

Write-Host "Plugin format: $pluginCount plugin(s), $($currentItems.Count) surface item(s), $($removed.Count) removed item(s), $($failures.Count) failure(s)"
foreach ($failure in $failures) { Write-Host "  FAIL  $failure" }
Write-Host "  Ledger: $ledgerRel"
if ($ReportOnly) { exit 0 }
exit $(if ($failures.Count -gt 0) { 1 } else { 0 })
