# W0 governance: mirror manifest (informational triage input) + M1-M5 triage.
#
# Hashes every tests/cfg/** mirror, resolves the source path recorded in its
# header, counts #[test]/#[tokio::test] attributes, and checks whether the
# source is owned by a wired [[test]] target, a #[path] module or an inline
#[cfg(test)] module. A mirror that holds test attributes with no wired owner is
# a non-loss risk: deleting it would lose the only copy of those tests.
#
# On top of the manifest this script emits a STRICT classification for every
# mirror (config/qa/mirror-triage.json):
#   M1 duplicate                 all its test function names exist in a wired target -> delete
#   M2 unique / source exists    port into a wired [[test]] target (exact path emitted)
#   M3 unique / stale source     port or retire with a coverage pointer
#   M4 zero tests                delete only after a symbol-usage check (command emitted)
#   M5 drift-allowlisted fixture keep; update the endpoint-drift allowlist in the same PR
# Precedence is M5 -> M4 -> M1 -> M2 -> M3, so a fixture named by the drift gate
# is never silently deleted and an empty mirror is never treated as a duplicate.
# The script is NON-DESTRUCTIVE: it emits a staged plan, never a deletion.
#
# The gate is informational by default (always exits 0). -Strict makes the
# same report blocking; it is used by tests/qa-gates/gate_self_test.ps1 as a
# negative control. It is deliberately not wired into CI as a blocking step.
param(
    [string]$Root,
    [string]$Out,
    [string]$TriageOut,
    [switch]$Strict
)

$ErrorActionPreference = 'Stop'

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $Out) { $Out = Join-Path $Root 'config/qa/mirror-manifest.json' }
if (-not $TriageOut) { $TriageOut = Join-Path $Root 'config/qa/mirror-triage.json' }

function Get-RelativePath([string]$full) {
    if ($full.StartsWith($Root, [System.StringComparison]::OrdinalIgnoreCase)) {
        return $full.Substring($Root.Length + 1).Replace('\', '/')
    }
    return $full.Replace('\', '/')
}

function Normalize-Relative([string]$value) {
    return $value.Replace('\', '/').TrimStart('.', '/')
}

function Test-Directory([string]$path) {
    return (Test-Path -LiteralPath $path)
}

# A test attribute may be followed by other attributes (ignore, should_panic),
# visibility and async/unsafe before the actual `fn`.
$testPattern = '#\s*\[(?:(?:[A-Za-z_]\w*)::)*test(?:\([^\]]*\))?\s*\]'
$testNamePattern = '(?ms)#\s*\[(?:(?:[A-Za-z_]\w*)::)*test(?:\([^\]]*\))?\s*\]\s*(?:#\s*\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([A-Za-z_]\w*)'
$symbolPattern = '(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|enum|const|static|trait|type|mod)\s+([A-Za-z_]\w*)'

function Add-TestNames([hashtable]$set, [string]$text) {
    foreach ($match in [regex]::Matches($text, $testNamePattern)) {
        $set[$match.Groups[1].Value] = $true
    }
}

function Get-Symbols([string]$text) {
    $set = @{}
    foreach ($match in [regex]::Matches($text, $symbolPattern)) {
        $set[$match.Groups[1].Value] = $true
    }
    return @($set.Keys | Sort-Object)
}

function Get-SymbolCheckCommand([string[]]$symbols, [string]$mirror) {
    $exclude = ":(exclude)$mirror"
    if ($symbols.Count -eq 0) {
        return "git grep -n -w -E '<no-top-level-symbol>' -- '*.rs' '$exclude'   # no exported symbols found; manual review required"
    }
    $joined = (@($symbols | ForEach-Object { [regex]::Escape($_) }) -join '|')
    return "git grep -n -w -E '$joined' -- '*.rs' '$exclude'   # expect 0 hits outside the mirror before deletion"
}

function Get-Crate([string]$rel) {
    $parts = @($rel -split '/')
    foreach ($part in $parts) { if ($part -like 'phoenix-*') { return $part } }
    if ($parts.Count -ge 3 -and $parts[0] -eq 'tests' -and $parts[1] -eq 'cfg') { return $parts[2] }
    return 'unattributed'
}

function Get-CrateManifest([string]$sourceRel, [string]$crate) {
    if (-not $sourceRel) { return "crates/$crate/Cargo.toml" }
    $parts = @($sourceRel -split '/')
    $idx = -1
    for ($i = 0; $i -lt $parts.Count; $i++) { if ($parts[$i] -eq $crate) { $idx = $i; break } }
    if ($idx -ge 0) { return (($parts[0..$idx] -join '/') + '/Cargo.toml') }
    return "crates/$crate/Cargo.toml"
}

# ----------------------------------------------------- wired ownership corpus
$cargoPaths = @()
foreach ($manifest in @(Get-ChildItem -LiteralPath $Root -Recurse -File -Filter 'Cargo.toml' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\(target|node_modules|\.git|hermes-agent)(\\|$)' })) {
    $inTestBlock = $false
    $baseDir = Split-Path -Parent $manifest.FullName
    foreach ($line in (Get-Content -LiteralPath $manifest.FullName)) {
        if ($line -match '^\s*\[\[test\]\]') { $inTestBlock = $true; continue }
        if ($line -match '^\s*\[') { $inTestBlock = $false; continue }
        if ($inTestBlock -and $line -match '^\s*path\s*=\s*"([^"]+)"') {
            $resolved = Normalize-Relative (Get-RelativePath (Join-Path $baseDir $Matches[1]))
            if ($resolved.StartsWith('crates/') -or $resolved.StartsWith('tests/') -or $resolved.StartsWith('tools/')) {
                $cargoPaths += $resolved
            }
        }
    }
}

$pathAttributes = @()
$wiredNames = @{}
foreach ($file in @(Get-ChildItem -LiteralPath (Join-Path $Root 'crates') -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\tests(\\|$)' })) {
    $text = Get-Content -LiteralPath $file.FullName -Raw
    if ($null -eq $text) { $text = '' }
    foreach ($match in [regex]::Matches([string]$text, '#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]')) {
        $resolved = Normalize-Relative (Get-RelativePath (Join-Path (Split-Path -Parent $file.FullName) $match.Groups[1].Value))
        $pathAttributes += $resolved
    }
    # The full suite is tested against source-inline tests: those are wired.
    Add-TestNames $wiredNames ([string]$text)
}

# Other wired source (tools + tests outside the mirror tree/fixtures).
foreach ($dir in @('tools', 'tests')) {
    $dirFull = Join-Path $Root $dir
    if (-not (Test-Directory $dirFull)) { continue }
    foreach ($file in @(Get-ChildItem -LiteralPath $dirFull -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -notmatch '\\(cfg|fixtures|qa-gates|target)(\\|$)' })) {
        $text = Get-Content -LiteralPath $file.FullName -Raw
        if ($null -eq $text) { $text = '' }
        Add-TestNames $wiredNames ([string]$text)
    }
}
# Targets named by [[test]] and #[path] are wired even when outside crates/.
foreach ($wiredRel in @($cargoPaths + $pathAttributes | Sort-Object -Unique)) {
    $full = Join-Path $Root $wiredRel
    if (Test-Path -LiteralPath $full) {
        $text = Get-Content -LiteralPath $full -Raw
        if ($null -eq $text) { $text = '' }
        Add-TestNames $wiredNames ([string]$text)
    }
}

# --------------------------------------------------- endpoint-drift allowlist
$driftScript = Join-Path $Root 'scripts/check-endpoint-drift.ps1'
$driftPatterns = @()
$driftLineByPattern = @{}
if (Test-Path -LiteralPath $driftScript) {
    $lineNo = 0
    foreach ($line in (Get-Content -LiteralPath $driftScript)) {
        $lineNo++
        foreach ($match in [regex]::Matches($line, "'(\^[^']+)'")) {
            $pattern = $match.Groups[1].Value
            if (-not $driftLineByPattern.ContainsKey($pattern)) { $driftLineByPattern[$pattern] = $lineNo }
            if ($driftPatterns -notcontains $pattern) { $driftPatterns += $pattern }
        }
    }
}

# --------------------------------------------------------------- mirror scan
$mirrorRoot = Join-Path $Root 'tests/cfg'
$mirrors = @()
$atRisk = @()
$decisions = @()

if (Test-Directory $mirrorRoot) {
    foreach ($file in (Get-ChildItem -LiteralPath $mirrorRoot -Recurse -File -Filter '*.rs' | Sort-Object FullName)) {
        $text = Get-Content -LiteralPath $file.FullName -Raw
        if ($null -eq $text) { $text = '' }
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $mirrorRel = Get-RelativePath $file.FullName

        $sourceHeader = [regex]::Match($text, '(?m)^\s*//\s*extracted from\s+(\S+)')
        $sourceRel = if ($sourceHeader.Success) { Normalize-Relative $sourceHeader.Groups[1].Value } else { '' }
        $sourceFull = if ($sourceRel) { Join-Path $Root $sourceRel } else { '' }
        $sourceExists = ($sourceRel -ne '') -and (Test-Path -LiteralPath $sourceFull)
        $inlineName = [regex]::Match($text, '(?m)^\s*//\s*original inline module name:\s*(\w+)')
        $moduleName = if ($inlineName.Success) { $inlineName.Groups[1].Value } else { 'tests' }

        $ownedByTarget = ($cargoPaths -contains $mirrorRel) -or ($sourceRel -ne '' -and $cargoPaths -contains $sourceRel)
        $ownedByPathAttr = $false
        foreach ($resolved in $pathAttributes) {
            if ($resolved -eq $mirrorRel -or ($sourceRel -ne '' -and $resolved -eq $sourceRel)) { $ownedByPathAttr = $true; break }
            if (($resolved -split '/')[-1] -eq ($mirrorRel -split '/')[-1]) { $ownedByPathAttr = $true; break }
        }
        $ownedByInline = $false
        if ($sourceExists) {
            $sourceText = Get-Content -LiteralPath $sourceFull -Raw
            if ($sourceText -match '#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]' -and
                $sourceText -match ('\bmod\s+' + [regex]::Escape($moduleName) + '\b')) {
                $ownedByInline = $true
            }
        }

        $testCount = [regex]::Matches($text, $testPattern).Count
        $owned = $ownedByTarget -or $ownedByPathAttr -or $ownedByInline

        # ---- strict M1-M5 classification inputs
        $mirrorNameSet = @{}
        Add-TestNames $mirrorNameSet ([string]$text)
        $allNames = @($mirrorNameSet.Keys | Sort-Object)
        $uniqueNames = @($allNames | Where-Object { -not $wiredNames.ContainsKey($_) })
        $duplicateNames = @($allNames | Where-Object { $wiredNames.ContainsKey($_) })
        $allowlistMatches = @()
        foreach ($pattern in $driftPatterns) {
            try { if ($mirrorRel -match $pattern) { $allowlistMatches += $pattern } } catch { }
        }
        $symbols = @(Get-Symbols ([string]$text))
        $atRiskFlag = ($testCount -gt 0) -and (-not $owned) -and ($uniqueNames.Count -gt 0)

        # Precedence: a drift fixture is never auto-deleted; an empty mirror is
        # never mistaken for a duplicate; then duplicate vs unique/source.
        if ($allowlistMatches.Count -gt 0) {
            $classification = 'M5'
            $action = 'keep; if this fixture is retired in the same PR, update scripts/check-endpoint-drift.ps1 and add a coverage-pointer row in docs/PLUGIN_MIGRATIONS.md'
            $reason = 'path is named by an endpoint-drift allowlist'
        }
        elseif ($testCount -eq 0) {
            $classification = 'M4'
            $action = 'run the symbol-usage check, then delete only if there are no call sites outside the mirror'
            $reason = 'zero #[test] attributes in the mirror'
        }
        elseif ($uniqueNames.Count -eq 0) {
            $classification = 'M1'
            $action = 'safe to delete: every test name is present in a wired target'
            $reason = "$($allNames.Count) test name(s), all found in source-inline / #[path] / [[test]] corpus"
        }
        elseif ($sourceExists) {
            $classification = 'M2'
            $action = "regenerate into a [[test]] target from $sourceRel, then re-run triage until the mirror is M1"
            $reason = "$($uniqueNames.Count) unique test name(s); header source still exists"
        }
        else {
            $classification = 'M3'
            $action = 'port the unique tests to source-inline tests or retire with a coverage pointer in docs/PLUGIN_MIGRATIONS.md'
            $reason = "$($uniqueNames.Count) unique test name(s); header source is stale or missing"
        }

        $crate = Get-Crate $mirrorRel
        $entry = [pscustomobject][ordered]@{
            mirror          = $mirrorRel
            sha256          = $hash
            header_source   = $sourceRel
            source_exists   = $sourceExists
            inline_module   = $moduleName
            test_attributes = $testCount
            ownership       = [pscustomobject][ordered]@{
                cargo_test_target = $ownedByTarget
                path_attribute    = $ownedByPathAttr
                inline_module     = $ownedByInline
            }
            owned           = $owned
            at_risk         = $atRiskFlag
        }
        $mirrors += $entry
        if ($atRiskFlag) {
            $atRisk += [pscustomobject]@{ mirror = $mirrorRel; test_attributes = $testCount; reason = 'unique tests with no wired [[test]] target, #[path] module or inline #[cfg(test)] owner' }
        }

        $decisions += [pscustomobject][ordered]@{
            mirror                  = $mirrorRel
            crate                   = $crate
            classification          = $classification
            action                  = $action
            reason                  = $reason
            drift_allowlist_matches = @($allowlistMatches)
            symbol_check_command    = if ($classification -eq 'M4' -or ($classification -eq 'M5' -and $testCount -eq 0)) { Get-SymbolCheckCommand $symbols $mirrorRel } else { '' }
            evidence                = [pscustomobject][ordered]@{
                test_attributes     = $testCount
                test_names          = @($allNames)
                unique_test_names   = @($uniqueNames)
                duplicate_test_names = @($duplicateNames)
                source_exists       = $sourceExists
                header_source       = $sourceRel
                owned_by            = @(@(
                    if ($ownedByTarget) { 'cargo_test_target' }
                    if ($ownedByPathAttr) { 'path_attribute' }
                    if ($ownedByInline) { 'inline_module' }
                ) | Where-Object { $_ })
                symbols             = @($symbols)
            }
        }
    }
}

$totalTests = 0
foreach ($mirror in $mirrors) { $totalTests += [int]$mirror.test_attributes }

$counts = @{ M1 = 0; M2 = 0; M3 = 0; M4 = 0; M5 = 0 }
foreach ($decision in $decisions) { $counts[$decision.classification] = $counts[$decision.classification] + 1 }
$staleSources = @($decisions | Where-Object { -not $_.evidence.source_exists }).Count
$blankHeaders = @($decisions | Where-Object { -not $_.evidence.header_source }).Count

# ------------------------------------------------------------- staged plan
$groupByCrate = @{}
foreach ($decision in $decisions) {
    if (-not $groupByCrate.ContainsKey($decision.crate)) {
        $groupByCrate[$decision.crate] = [System.Collections.Generic.List[object]]::new()
    }
    $groupByCrate[$decision.crate].Add($decision)
}

$batches = @()
$pr = 1
foreach ($crate in @($groupByCrate.Keys | Sort-Object)) {
    $items = $groupByCrate[$crate]
    $batchCounts = [ordered]@{ M1 = 0; M2 = 0; M3 = 0; M4 = 0; M5 = 0 }
    foreach ($item in $items) { $batchCounts[$item.classification] = $batchCounts[$item.classification] + 1 }
    $batches += [pscustomobject][ordered]@{
        pr                          = "PR-$pr"
        source_crate                = $crate
        counts                      = [pscustomobject]$batchCounts
        m1_delete                   = @($items | Where-Object { $_.classification -eq 'M1' } | ForEach-Object { $_.mirror })
        m2_regenerate               = @($items | Where-Object { $_.classification -eq 'M2' } | ForEach-Object { $_.mirror })
        m3_port_or_retire           = @($items | Where-Object { $_.classification -eq 'M3' } | ForEach-Object { $_.mirror })
        m4_symbol_check_then_delete = @($items | Where-Object { $_.classification -eq 'M4' } | ForEach-Object { $_.mirror })
        m5_allowlist_sync           = @($items | Where-Object { $_.classification -eq 'M5' } | ForEach-Object { $_.mirror })
    }
    $pr++
}

$m2Targets = @()
foreach ($decision in @($decisions | Where-Object { $_.classification -eq 'M2' })) {
    $stem = [System.IO.Path]::GetFileNameWithoutExtension(($decision.mirror -split '/')[-1])
    $manifest = Get-CrateManifest $decision.evidence.header_source $decision.crate
    $m2Targets += [pscustomobject][ordered]@{
        mirror            = $decision.mirror
        source            = $decision.evidence.header_source
        crate             = $decision.crate
        manifest          = $manifest
        name              = $stem
        path              = $decision.mirror
        snippet           = "[[test]]`nname = `"$stem`"`npath = `"$decision.mirror`""
        unique_test_names = @($decision.evidence.unique_test_names)
    }
}

$m5Updates = @()
foreach ($pattern in @($driftPatterns | Sort-Object)) {
    $matched = @($decisions | Where-Object {
        $_.classification -eq 'M5' -and $_.drift_allowlist_matches -contains $pattern
    } | ForEach-Object { $_.mirror })
    if ($matched.Count -gt 0) {
        $line = 0
        if ($driftLineByPattern.ContainsKey($pattern)) { $line = [int]$driftLineByPattern[$pattern] }
        $m5Updates += [pscustomobject][ordered]@{
            pattern         = $pattern
            drift_script_line = $line
            mirrors         = @($matched)
            action          = 'keep the allowlist entry while the fixture stays; if retired in this PR, remove the entry in scripts/check-endpoint-drift.ps1 in the SAME PR and add a coverage pointer in docs/PLUGIN_MIGRATIONS.md'
        }
    }
}

$m4Commands = @()
foreach ($decision in @($decisions | Where-Object { $_.classification -eq 'M4' })) {
    $m4Commands += [pscustomobject][ordered]@{
        mirror  = $decision.mirror
        symbols = @($decision.evidence.symbols)
        command = $decision.symbol_check_command
    }
}

$plan = [pscustomobject][ordered]@{
    status              = 'PLAN_ONLY'
    deletions_executed  = 0
    note                = 'No mirror is deleted by this script. Execute one PR batch at a time after the gates are green.'
    stages              = @(
        'S1 duplicates: delete M1 mirrors only when every test name is present in a wired target.',
        'S2 regeneration: add the exact [[test]] entries listed in m2_test_targets, regenerate from the header source, then re-run triage until those mirrors are M1.',
        'S3 port/retire: for M3, port unique tests to source-inline tests or retire with a coverage-pointer row in docs/PLUGIN_MIGRATIONS.md.',
        'S4 symbol check: run the M4 command; delete only when there are zero call sites outside the mirror.',
        'S5 allowlist sync: for every M5 deletion, update scripts/check-endpoint-drift.ps1 in the same PR.'
    )
    pr_batches              = @($batches)
    m2_target_template      = [pscustomobject][ordered]@{
        manifest = '<crate-root>/Cargo.toml'
        snippet  = "[[test]]`nname = `"<mirror-stem>`"`npath = `"tests/cfg/<crate>/<file>_tests.rs`""
        note     = "M2 count this run: $($counts['M2']). Regeneration targets are emitted only for mirrors with unique tests and an existing header source."
    }
    m2_test_targets         = @($m2Targets)
    m5_allowlist_updates    = @($m5Updates)
    m4_symbol_check_commands = @($m4Commands)
}

$report = [pscustomobject][ordered]@{
    schema_version            = 2
    checker                   = 'scripts/qa-mirror-manifest.ps1'
    generated_utc             = [DateTime]::UtcNow.ToString('o')
    informational             = $true
    non_destructive           = $true
    method                    = 'SHA-256 per tests/cfg file; header source resolved; #[test] attributes and test fn names extracted; wired corpus = source-inline #[cfg(test)] + #[path] + [[test]] targets; M5 from endpoint-drift allowlist regexes; precedence M5 > M4 > M1 > M2 > M3'
    classification_precedence = @('M5', 'M4', 'M1', 'M2', 'M3')
    data_notes                = @(
        "M2=$($counts['M2']): $staleSources mirror header source path(s) no longer resolve ($blankHeaders with no header); exact [[test]] targets are emitted only for mirrors whose header source still exists.",
        "M4 counts mirrors with zero test attributes of ANY kind (plain #[test] or #[tokio::test]); a file that merely lacks literal #[test] is not automatically M4."
    )
    summary                   = [pscustomobject][ordered]@{
        mirror_files            = $mirrors.Count
        test_attributes         = $totalTests
        owned_mirrors           = @($mirrors | Where-Object { $_.owned }).Count
        at_risk_mirrors         = $atRisk.Count
        cargo_test_paths        = $cargoPaths.Count
        path_attributes         = $pathAttributes.Count
        wired_test_names        = $wiredNames.Count
        drift_allowlist_patterns = $driftPatterns.Count
        triage_counts           = [pscustomobject][ordered]@{ M1 = $counts['M1']; M2 = $counts['M2']; M3 = $counts['M3']; M4 = $counts['M4']; M5 = $counts['M5'] }
    }
    at_risk                   = @($atRisk)
    mirrors                   = @($mirrors)
    decisions                 = @($decisions)
    staged_plan               = $plan
}

$outDir = Split-Path -Parent $Out
if (-not (Test-Path -LiteralPath $outDir)) { New-Item -ItemType Directory -Path $outDir -Force | Out-Null }
$report | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $Out -Encoding utf8

$triageDir = Split-Path -Parent $TriageOut
if (-not (Test-Path -LiteralPath $triageDir)) { New-Item -ItemType Directory -Path $triageDir -Force | Out-Null }
$report | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $TriageOut -Encoding utf8

Write-Host "Mirror manifest: $($mirrors.Count) file(s), $($report.summary.test_attributes) test attribute(s), $($atRisk.Count) at risk"
Write-Host "Triage: M1=$($counts['M1']) M2=$($counts['M2']) M3=$($counts['M3']) M4=$($counts['M4']) M5=$($counts['M5']) (plan only, 0 deletions)"
foreach ($entry in ($atRisk | Select-Object -First 20)) { Write-Host "  AT-RISK  $($entry.mirror) ($($entry.test_attributes) test(s))" }
Write-Host "  Reports: $(Get-RelativePath $Out), $(Get-RelativePath $TriageOut)"
if ($Strict -and ($atRisk.Count -gt 0 -or @($decisions | Where-Object { -not $_.classification }).Count -gt 0)) { exit 1 }
exit 0
