# W0 governance: plugin-format ledger gate.
#
# Snapshots the externally visible plugin surface from source (plugin IDs,
# required routes, tool names, service keys and health endpoints) using the same
# parsing style as scripts/qa-plugin-reachability.ps1. Compares the snapshot to
# the checked-in ledger; every removed item must have a migration entry in
# docs/PLUGIN_MIGRATIONS.md. A failing run retains the removed items in the
# emitted ledger with pending_migration = true so the gate cannot silently
# "forget" them.
#
# Also checks status doc consistency: docs/STATUS.md must be the generated
# document (banner) and, when config/qa/status.json exists, must carry its
# generated_utc. The ledger file itself is never scanned as a source artifact.
#
# Non-destructive: it only writes config/qa/plugin-format-ledger.json.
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

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $Baseline) { $Baseline = Join-Path $Root 'config/qa/plugin-format-ledger.json' }
if (-not $Out) { $Out = $Baseline }
if (-not $Migrations) { $Migrations = Join-Path $Root 'docs/PLUGIN_MIGRATIONS.md' }
if (-not $StatusDoc) { $StatusDoc = Join-Path $Root 'docs/STATUS.md' }
if (-not $StatusJson) { $StatusJson = Join-Path $Root 'config/qa/status.json' }

$constPattern    = '(?m)(?:pub\s+)?const\s+(\w+)\s*:\s*&(?:\s*''static\s*)?str\s*=\s*"([^"]+)"'
$implPattern     = '(?m)^impl[^\r\n]*\bPhoenixPlugin\s+for\s+(\w+)[^\r\n]*\{'
$activatePattern = '(?m)async\s+fn\s+activate\s*\([^)]*\)[^{]*\{'
$toolImplPattern = '(?ms)impl[^\r\n]*\bPhoenixTool\s+for\s+(\w+)[^\r\n]*\{(?<body>.*?)^\}'
$stringPattern   = '"([^"]+)"'
$testCodePattern = '(?ms)^#\s*\[cfg\(test\)\][^\r\n]*\r?\n(?:(?:pub\s+)?(?:async\s+)?(?:mod|impl|fn)\s+[^\r\n]*\{\r?\n)(?:(?!^\}).)*?^\}'
$testCodeRegex   = [regex]::new($testCodePattern, [System.Text.RegularExpressions.RegexOptions]::Compiled)

function Get-RelativePath([string]$full) {
    if ($full.StartsWith($Root, [System.StringComparison]::OrdinalIgnoreCase)) {
        return $full.Substring($Root.Length + 1).Replace('\', '/')
    }
    return $full.Replace('\', '/')
}

function Get-ProductionText([string]$full) {
    $raw = Get-Content -LiteralPath $full -Raw
    if (-not $raw) { return '' }
    return $testCodeRegex.Replace($raw, '')
}

function Get-BracedBlock([string]$text, [int]$openIndex) {
    $depth = 0
    for ($i = $openIndex; $i -lt $text.Length; $i++) {
        $c = $text[$i]
        if ($c -eq '"') {
            $i++
            while ($i -lt $text.Length) {
                if ($text[$i] -eq '\') { $i += 2; continue }
                if ($text[$i] -eq '"') { break }
                $i++
            }
            continue
        }
        if ($c -eq '{') { $depth++ }
        elseif ($c -eq '}') {
            $depth--
            if ($depth -eq 0) { return $text.Substring($openIndex, $i - $openIndex + 1) }
        }
    }
    return ''
}

function Get-ParenBlock([string]$text, [int]$openIndex) {
    $depth = 0
    for ($i = $openIndex; $i -lt $text.Length; $i++) {
        $c = $text[$i]
        if ($c -eq '"') {
            $i++
            while ($i -lt $text.Length) {
                if ($text[$i] -eq '\') { $i += 2; continue }
                if ($text[$i] -eq '"') { break }
                $i++
            }
            continue
        }
        if ($c -eq '(') { $depth++ }
        elseif ($c -eq ')') {
            $depth--
            if ($depth -eq 0) { return $text.Substring($openIndex, $i - $openIndex + 1) }
        }
    }
    return ''
}

function Resolve-Artifact([string]$expression, [hashtable]$constants) {
    $value = $expression.Trim()
    $string = [regex]::Match($value, $stringPattern)
    if ($string.Success) { return $string.Groups[1].Value }
    $ident = [regex]::Match($value, '(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)\s*$')
    if ($ident.Success -and $constants.ContainsKey($ident.Groups[1].Value)) {
        return $constants[$ident.Groups[1].Value]
    }
    return $null
}

function Get-PropertyValue([object]$source, [string]$name, $default) {
    if ($null -eq $source) { return $default }
    $property = $source.PSObject.Properties[$name]
    if ($null -eq $property -or $null -eq $property.Value) { return $default }
    return $property.Value
}

# ------------------------------------------------------------------ sources
$rustFiles = @(Get-ChildItem -LiteralPath (Join-Path $Root 'crates') -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\(tests?|examples|benches)(\\|$)' })
$rustSources = @()
foreach ($file in $rustFiles) {
    $rustSources += [pscustomobject]@{ Rel = Get-RelativePath $file.FullName; Text = Get-ProductionText $file.FullName }
}

$toolNameByType = @{}
foreach ($source in $rustSources) {
    foreach ($match in [regex]::Matches($source.Text, $toolImplPattern)) {
        $typeName = $match.Groups[1].Value
        if ($toolNameByType.ContainsKey($typeName)) { continue }
        $spec = [regex]::Match($match.Groups['body'].Value, 'ToolSpec::new\(\s*"([^"]+)"')
        if ($spec.Success) { $toolNameByType[$typeName] = $spec.Groups[1].Value }
    }
}

# ------------------------------------------------------ plugin surfaces
$currentItems = [System.Collections.Generic.List[object]]::new()
$pluginCount = 0
foreach ($source in $rustSources) {
    $constants = @{}
    foreach ($match in [regex]::Matches($source.Text, $constPattern)) {
        $constants[$match.Groups[1].Value] = $match.Groups[2].Value
    }
    foreach ($match in [regex]::Matches($source.Text, $implPattern)) {
        $typeName = $match.Groups[1].Value
        $open = $match.Index + $match.Length - 1
        $implBody = Get-BracedBlock $source.Text $open
        if (-not $implBody) { continue }

        $id = $null
        foreach ($definition in [regex]::Matches($source.Text, $constPattern)) {
            if ($definition.Groups[1].Value -eq 'ID') { $id = $definition.Groups[2].Value; break }
        }
        $manifestScopes = @($implBody)
        $inherent = [regex]::Match($source.Text, '(?m)^impl\s+' + [regex]::Escape($typeName) + '\s*\{')
        if ($inherent.Success) {
            $inherentBody = Get-BracedBlock $source.Text ($inherent.Index + $inherent.Length - 1)
            if ($inherentBody) { $manifestScopes += $inherentBody }
        }
        foreach ($scope in $manifestScopes) {
            if ($id) { break }
            $manifestCall = [regex]::Match($scope, 'PluginManifest::new\s*\(')
            if (-not $manifestCall.Success) { continue }
            $call = Get-ParenBlock $scope ($scope.IndexOf('(', $manifestCall.Index))
            $firstArg = [regex]::Match($call, '\(\s*([^,)]+)')
            if ($firstArg.Success) { $id = Resolve-Artifact $firstArg.Groups[1].Value $constants }
        }
        if (-not $id) { continue }
        $pluginCount++

        $activate = [regex]::Match($implBody, $activatePattern)
        $activateBody = ''
        if ($activate.Success) {
            $activateBody = Get-BracedBlock $implBody ($activate.Index + $activate.Length - 1)
        }

        $values = [System.Collections.Generic.List[string]]::new()
        $values.Add($id) | Out-Null

        foreach ($call in [regex]::Matches($activateBody, 'register_required_route\s*\(([^;]*)\)')) {
            $artifact = Resolve-Artifact $call.Groups[1].Value $constants
            if ($artifact) { $values.Add(($artifact -replace '\{\}', $id)) | Out-Null }
        }
        foreach ($call in [regex]::Matches($activateBody, 'register_tool\s*\(([^;]*)')) {
            $typeMatch = [regex]::Match($call.Groups[1].Value, 'Arc::new\s*\(\s*([A-Za-z_]\w*)')
            if (-not $typeMatch.Success) { continue }
            $toolType = $typeMatch.Groups[1].Value
            if ($toolNameByType.ContainsKey($toolType)) { $values.Add($toolNameByType[$toolType]) | Out-Null }
        }
        foreach ($call in [regex]::Matches($activateBody, 'register_service\s*\(([^,;)]*)')) {
            $artifact = Resolve-Artifact $call.Groups[1].Value $constants
            if ($artifact) { $values.Add($artifact) | Out-Null }
        }
        foreach ($call in [regex]::Matches($activateBody, 'register_health(?:_check|_probe)?\s*\(\s*"([^"]+)"')) {
            $values.Add($call.Groups[1].Value) | Out-Null
        }
        foreach ($call in [regex]::Matches($activateBody, '"(/[^"]*health[^"]*)"')) {
            $values.Add($call.Groups[1].Value) | Out-Null
        }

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
    $kind = [string](Get-PropertyValue $item 'kind' '')
    $value = [string](Get-PropertyValue $item 'value' '')
    if ([string]::IsNullOrWhiteSpace($kind) -or [string]::IsNullOrWhiteSpace($value)) { continue }
    if (-not $currentByKey.ContainsKey("$kind|$value")) {
        $removed += [pscustomobject][ordered]@{
            kind = $kind; value = $value
            plugin = [string](Get-PropertyValue $item 'plugin' '')
        }
    }
}

# ------------------------------------------------------------ migration doc
$migrationCells = @()
if (Test-Path -LiteralPath $Migrations) {
    foreach ($line in (Get-Content -LiteralPath $Migrations)) {
        if ($line -notmatch '^\s*\|') { continue }
        foreach ($cell in ($line -split '\|')) {
            $cellValue = $cell.Trim()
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
        ($_ -split '\s*->\s*')[0] -ieq $item.value
    }).Count -gt 0
    if (-not $found) {
        $failures += "removed $($item.kind) '$($item.value)' has no migration entry in $(Get-RelativePath $Migrations)"
    }
}

# Status doc consistency: the checked-in doc must be the generated one. When
# status.json exists its generated_utc must be present in the doc as well.
if (Test-Path -LiteralPath $StatusDoc) {
    $docText = Get-Content -LiteralPath $StatusDoc -Raw
    if ($docText -notmatch 'GENERATED by scripts/production-inventory\.mjs' -or
        $docText -notmatch 'DO NOT HAND-EDIT') {
        $failures += "$(Get-RelativePath $StatusDoc) is missing the generated banner"
    }
    if (Test-Path -LiteralPath $StatusJson) {
        try {
            $statusRaw = Get-Content -LiteralPath $StatusJson -Raw | ConvertFrom-Json
            $stamp = [string](Get-PropertyValue $statusRaw 'generated_utc' '')
            if ([string]::IsNullOrWhiteSpace($stamp) -or -not $docText.Contains($stamp)) {
                $failures += "$(Get-RelativePath $StatusDoc) does not match $(Get-RelativePath $StatusJson) generated_utc"
            }
        }
        catch {
            $failures += "$(Get-RelativePath $StatusJson) is unparseable JSON"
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
    baseline       = Get-RelativePath $Baseline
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

$ledgerRel = Get-RelativePath $Out
$outDir = Split-Path -Parent $Out
if (-not (Test-Path -LiteralPath $outDir)) { New-Item -ItemType Directory -Path $outDir -Force | Out-Null }
$ledger | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Out -Encoding utf8

Write-Host "Plugin format: $pluginCount plugin(s), $($currentItems.Count) surface item(s), $($removed.Count) removed item(s), $($failures.Count) failure(s)"
foreach ($failure in $failures) { Write-Host "  FAIL  $failure" }
Write-Host "  Ledger: $ledgerRel"
if ($ReportOnly) { exit 0 }
exit $(if ($failures.Count -gt 0) { 1 } else { 0 })
