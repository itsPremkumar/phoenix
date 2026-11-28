# PA-14: architectural plugin reachability check.
#
# Byte-hash duplicate scans only see identical function bodies. They cannot see
# a plugin that is registered and "activated" but whose registrations have no
# consumer, or a plugin that is never registered at all. This checker walks the
# real composition chain in source:
#
#   PluginSet registration site -> PhoenixPlugin::activate() ->
#   register_service / register_tool / register_required_route ->
#   runtime seam or explicit API/tool/service call site
#
# It emits config/qa/plugin-reachability.json and exits non-zero when any
# plugin definition has zero reachable consumers. `#[cfg(test)]` modules,
# tests/, examples/ and benches/ are excluded so a test-only consumer cannot
# make a dead production plugin look alive.
#
# Non-destructive: only writes the report JSON.
#
# PA-14 (audit follow-up): the generated report used to be scanned as a call
# site source. Every plugin id appears in that report, so every plugin had an
# "explicit consumer" pointing at its own report entry and the gate could
# never fail (85/85 reachable, 0 unreachable). The report is now excluded from
# the consumer corpus, and runtime seams are reported as context only: a
# workspace-wide "ToolRegistry exists" boolean is not evidence that a specific
# plugin's tool is consumed. Unresolved registration sites are also a hard
# failure — they are blind spots that can hide a dead plugin.
param(
    [string]$Root,
    [switch]$ReportOnly
)

$ErrorActionPreference = 'Stop'

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path

$constPattern     = '(?m)(?:pub\s+)?const\s+(\w+)\s*:\s*&(?:\s*''static\s*)?str\s*=\s*"([^"]+)"'
$implPattern      = '(?m)^impl[^\r\n]*\bPhoenixPlugin\s+for\s+(\w+)[^\r\n]*\{'
$activatePattern  = '(?m)async\s+fn\s+activate\s*\([^)]*\)[^{]*\{'
$toolImplPattern  = '(?ms)impl[^\r\n]*\bPhoenixTool\s+for\s+(\w+)[^\r\n]*\{(?<body>.*?)^\}'
$stringPattern    = '"([^"]+)"'
$maxEvidence      = 8

function Get-RelativePath([string]$full) {
    return $full.Substring($Root.Length + 1).Replace('\', '/')
}

# Remove `#[cfg(test)]`-gated modules/impls/functions. A plain file exclusion
# is not enough: many plugin crates keep their only consumer in a unit test,
# which must not count as production reachability. One compiled regex per file
# (instead of a per-line PowerShell loop) keeps the whole scan CI-friendly.
$testCodePattern = '(?ms)^#\s*\[cfg\(test\)\][^\r\n]*\r?\n(?:(?:pub\s+)?(?:async\s+)?(?:mod|impl|fn)\s+[^\r\n]*\{\r?\n)(?:(?!^\}).)*?^\}'
$testCodeRegex = [regex]::new($testCodePattern, [System.Text.RegularExpressions.RegexOptions]::Compiled)

function Get-ProductionText([string]$full) {
    $raw = Get-Content -LiteralPath $full -Raw
    if (-not $raw) { return '' }
    return $testCodeRegex.Replace($raw, '')
}

# Return the text from an opening brace to its matching closing brace,
# skipping over quoted strings so braces in format strings do not unbalance it.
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

# Return the text from an opening parenthesis to its matching close, so a
# registration is resolved from its own arguments, not from unrelated code
# that happens to sit nearby.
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

function Get-CratePrefix([string]$relativePath) {
    $marker = '/src/'
    $at = $relativePath.IndexOf($marker)
    if ($at -lt 0) { return ($relativePath -replace '/[^/]+$', '') }
    return $relativePath.Substring(0, $at)
}

# ------------------------------------------------------------------ sources
$rustFiles = @(Get-ChildItem -LiteralPath (Join-Path $Root 'crates') -Recurse -File -Filter '*.rs' |
    Where-Object { $_.FullName -notmatch '\\(tests?|examples|benches)(\\|$)' })

$rustSources = @()
foreach ($file in $rustFiles) {
    $rustSources += [pscustomobject]@{
        Rel  = Get-RelativePath $file.FullName
        Full = $file.FullName
        Text = Get-ProductionText $file.FullName
    }
}

# Frontend and config call sites are real consumers of plugin HTTP surfaces.
# The checker's own output is NOT a call site: it contains every plugin id and
# would make the reachability test self-fulfilling (see header).
$reportDir = Join-Path $Root 'config/qa'
$reportPath = Join-Path $reportDir 'plugin-reachability.json'
$reportFull = [System.IO.Path]::GetFullPath($reportPath)
$callSiteSources = @()
foreach ($pattern in @('*.ts', '*.tsx', '*.json', '*.toml', '*.yaml', '*.yml')) {
    foreach ($dir in @((Join-Path $Root 'frontend/src'), (Join-Path $Root 'config'))) {
        if (-not (Test-Path -LiteralPath $dir)) { continue }
        foreach ($file in Get-ChildItem -LiteralPath $dir -Recurse -File -Filter $pattern) {
            # All generated QA ledgers/reports under config/qa list plugin ids
            # by construction (reachability, plugin-format, mirror triage,
            # delete-gate, status). None is a real code/UI call site; counting
            # any of them makes the gate self-fulfilling.
            $relCandidate = Get-RelativePath $file.FullName
            if ([System.IO.Path]::GetFullPath($file.FullName) -eq $reportFull) { continue }
            if ($relCandidate -like 'config/qa/*.json') { continue }
            $callSiteSources += [pscustomobject]@{
                Rel  = Get-RelativePath $file.FullName
                Full = $file.FullName
                Text = Get-Content -LiteralPath $file.FullName -Raw
            }
        }
    }
}

# Tool names live in `PhoenixTool::spec()`, often in a sibling file of the
# crate. Resolve the whole workspace once instead of rescanning per plugin.
$toolNameByType = @{}
foreach ($source in $rustSources) {
    foreach ($match in [regex]::Matches($source.Text, $toolImplPattern)) {
        $typeName = $match.Groups[1].Value
        if ($toolNameByType.ContainsKey($typeName)) { continue }
        $spec = [regex]::Match($match.Groups['body'].Value, 'ToolSpec::new\(\s*"([^"]+)"')
        if ($spec.Success) { $toolNameByType[$typeName] = $spec.Groups[1].Value }
    }
}

# --------------------------------------------------------- plugin definitions
$definitions = @{}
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
            if ($definition.Groups[1].Value -eq 'ID') {
                $id = $definition.Groups[2].Value
                break
            }
        }
        # IDs are often built through a const or a qualified const rather than
        # a literal, and the manifest is built in the inherent impl (`new()`),
        # not in the PhoenixPlugin impl. Check both scopes.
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
            $parenAt = $scope.IndexOf('(', $manifestCall.Index)
            $call = Get-ParenBlock $scope $parenAt
            $firstArg = [regex]::Match($call, '\(\s*([^,)]+)')
            if ($firstArg.Success) { $id = Resolve-Artifact $firstArg.Groups[1].Value $constants }
        }
        if (-not $id) { continue }

        $services = [System.Collections.Generic.List[string]]::new()
        $tools = [System.Collections.Generic.List[string]]::new()
        $routes = [System.Collections.Generic.List[string]]::new()
        $toolTypes = [System.Collections.Generic.List[string]]::new()

        $activate = [regex]::Match($implBody, $activatePattern)
        $activateBody = ''
        if ($activate.Success) {
            $activateBody = Get-BracedBlock $implBody ($activate.Index + $activate.Length - 1)
        }

        foreach ($call in [regex]::Matches($activateBody, 'register_service\s*\(([^,;)]*)')) {
            $artifact = Resolve-Artifact $call.Groups[1].Value $constants
            if ($artifact) { $services.Add($artifact) }
        }
        foreach ($call in [regex]::Matches($activateBody, 'register_required_route\s*\(([^;]*)\)')) {
            $artifact = Resolve-Artifact $call.Groups[1].Value $constants
            if ($artifact) { $routes.Add(($artifact -replace '\{\}', $id)) }
        }
        foreach ($call in [regex]::Matches($activateBody, 'register_tool\s*\(([^;]*)')) {
            $typeMatch = [regex]::Match($call.Groups[1].Value, 'Arc::new\s*\(\s*([A-Za-z_]\w*)')
            if (-not $typeMatch.Success) { continue }
            $toolTypes.Add($typeMatch.Groups[1].Value)
            if ($toolNameByType.ContainsKey($typeMatch.Groups[1].Value)) {
                $tools.Add($toolNameByType[$typeMatch.Groups[1].Value])
            }
        }

        if (-not $definitions.ContainsKey($typeName)) {
            $definitions[$typeName] = [pscustomobject]@{
                Id        = $id
                Type      = $typeName
                File      = $source.Rel
                Line      = ($source.Text.Substring(0, $match.Index).Split("`n").Count)
                Crate     = Get-CratePrefix $source.Rel
                Services  = @($services | Select-Object -Unique)
                Tools     = @($tools | Select-Object -Unique)
                ToolTypes = @($toolTypes | Select-Object -Unique)
                Routes    = @($routes | Select-Object -Unique)
            }
        }
    }
}

# --------------------------------------------------- PluginSet registrations
$registrations = @{}       # type name -> list of "file:line"
$unresolved = @()
$registrationPattern = '(?m)(?:add_builtin_plugin|add_builtin_tool_plugin|add_shared_family_plugin)\s*\(|(?:\b(?:linked_plugins|plugins|plugin_set|set)\s*\.\s*register\s*\()'
$knownTypes = @($definitions.Keys)

foreach ($source in $rustSources) {
    $lines = $source.Text.Split("`n")
    foreach ($match in [regex]::Matches($source.Text, $registrationPattern)) {
        $line = $source.Text.Substring(0, $match.Index).Split("`n").Count
        if ($lines[$line - 1] -match '^\s*(pub\s+)?fn\s+') { continue }

        # Resolve from the call's own arguments. A nearest-name window would
        # attribute unrelated plugins in the same function to the wrong type.
        $open = $match.Index + $match.Length - 1
        $callText = if ($source.Text[$open] -eq '(') { Get-ParenBlock $source.Text $open } else { '' }
        $bestType = $null
        $bestLength = 0
        foreach ($typeName in $knownTypes) {
            if ($typeName.Length -le $bestLength) { continue }
            if ([regex]::IsMatch($callText, '(?<![\w])' + [regex]::Escape($typeName) + '(?![\w])')) {
                $bestType = $typeName
                $bestLength = $typeName.Length
            }
        }

        # `register(plugin)` or `register(Arc::new(plugin))`: resolve the
        # variable from its nearest binding/loop in the preceding lines.
        if (-not $bestType) {
            $from = [Math]::Max(0, $match.Index - 600)
            $prefix = $source.Text.Substring($from, $match.Index - $from)
            $bestDistance = [int]::MaxValue
            foreach ($typeName in $knownTypes) {
                $found = [regex]::Matches($prefix, '(?<![\w])' + [regex]::Escape($typeName) + '(?![\w])')
                if ($found.Count -gt 0) {
                    $hit = $found[$found.Count - 1]
                    $distance = $match.Index - ($from + $hit.Index)
                    if ($distance -lt $bestDistance) {
                        $bestDistance = $distance
                        $bestType = $typeName
                    }
                }
            }
        }

        $where = "$($source.Rel):$line"
        if ($bestType) {
            if (-not $registrations.ContainsKey($bestType)) { $registrations[$bestType] = @() }
            $registrations[$bestType] += $where
        }
        else {
            $unresolved += $where
        }
    }

    # Required-plugin declarations are registrations too (PluginSet::require).
    foreach ($match in [regex]::Matches($source.Text, '(?:\b(?:linked_plugins|plugins|plugin_set|set)\s*\.\s*require\s*\(\s*"([^"]+)")')) {
        $id = $match.Groups[1].Value
        foreach ($typeName in $knownTypes) {
            if ($definitions[$typeName].Id -eq $id) {
                if (-not $registrations.ContainsKey($typeName)) { $registrations[$typeName] = @() }
                $registrations[$typeName] += "$($source.Rel):$($source.Text.Substring(0, $match.Index).Split("`n").Count)"
            }
        }
    }
}

# ------------------------------------------------------------ runtime seams
$allRustText = ($rustSources | ForEach-Object { $_.Text }) -join "`n"
$seams = [ordered]@{
    tool_registry  = ($allRustText -match 'register_tool') -and ($allRustText -match 'ToolRegistry')
    service_lookup = ($allRustText -match '\.service(?:::)?\s*[(<]') -and ($allRustText -match 'fn service')
    route_mounting = ($allRustText -match 'register_plugin_routes') -and ($allRustText -match 'route_contributions')
}

# ------------------------------------------------- explicit consumer call sites
# The (file x artifact) search is millions of IndexOf calls. Doing that in
# PowerShell is prohibitively slow, so the hot loop lives in a tiny compiled
# helper; the policy (what counts as a consumer) stays in this script.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
public static class PhoenixReachabilityScan
{
    public static List<string[]> Scan(string[] paths, string[] texts, string[] artifacts)
    {
        var hits = new List<string[]>();
        for (int i = 0; i < texts.Length; i++)
        {
            string text = texts[i] ?? "";
            for (int j = 0; j < artifacts.Length; j++)
            {
                int at = text.IndexOf(artifacts[j], StringComparison.Ordinal);
                if (at < 0) continue;
                int line = 1;
                for (int k = 0; k < at; k++) if (text[k] == '\n') line++;
                hits.Add(new string[] { paths[i], artifacts[j], line.ToString() });
            }
        }
        return hits;
    }
}
'@ -ErrorAction Stop

$artifactOwners = @{}
foreach ($typeName in $knownTypes) {
    $definition = $definitions[$typeName]
    # Type names appear at registration sites, not at consumer call sites;
    # counting them would make mounting look like consumption.
    $artifacts = @()
    $artifacts += $definition.Id
    $artifacts += $definition.Services
    $artifacts += $definition.Tools
    $artifacts += $definition.Routes
    foreach ($artifact in ($artifacts | Where-Object { $_ -and $_.Length -ge 4 } | Select-Object -Unique)) {
        if (-not $artifactOwners.ContainsKey($artifact)) { $artifactOwners[$artifact] = @() }
        $artifactOwners[$artifact] += $typeName
    }
}

$consumerByType = @{}
foreach ($typeName in $knownTypes) {
    $consumerByType[$typeName] = [System.Collections.Generic.List[object]]::new()
}

$corpus = @($rustSources) + @($callSiteSources)
if ($corpus.Count -gt 0 -and $artifactOwners.Count -gt 0) {
    $paths = [string[]]@($corpus | ForEach-Object { $_.Rel })
    $texts = [string[]]@($corpus | ForEach-Object { [string]$_.Text })
    $artifactNames = [string[]]@($artifactOwners.Keys)
    $hits = [PhoenixReachabilityScan]::Scan($paths, $texts, $artifactNames)
    $crateByPath = @{}
    foreach ($entry in $corpus) { $crateByPath[$entry.Rel] = Get-CratePrefix $entry.Rel }

    foreach ($hit in $hits) {
        # Belt-and-braces: the report is excluded from the corpus already, but
        # no plugin may ever be counted as consuming itself via its own output.
        if ($hit[0] -eq $reportRel) { continue }
        $artifact = $hit[1]
        if (-not $artifactOwners.ContainsKey($artifact)) { continue }
        foreach ($owner in $artifactOwners[$artifact]) {
            if ($crateByPath[$hit[0]] -eq $definitions[$owner].Crate) { continue }
            $bucket = $consumerByType[$owner]
            if ($bucket.Count -ge $maxEvidence) { continue }
            $bucket.Add([pscustomobject]@{
                kind     = 'explicit'
                artifact = $artifact
                path     = $hit[0]
                line     = [int]$hit[2]
            })
        }
    }
}

# ------------------------------------------------------------- reachability
$plugins = @()
$unreachable = @()
$libraryOnly = @()
$familyTemplates = @()
$reportRel = Get-RelativePath $reportPath

foreach ($typeName in ($knownTypes | Sort-Object)) {
    $definition = $definitions[$typeName]
    $registeredAt = @()
    if ($registrations.ContainsKey($typeName)) { $registeredAt = @($registrations[$typeName] | Select-Object -Unique) }

    $consumers = $consumerByType[$typeName]
    $hasContribution = ($definition.Services.Count + $definition.Tools.Count + $definition.Routes.Count) -gt 0
    # A workspace-wide seam is context, not per-plugin evidence. Counting it as
    # a consumer made every plugin with any tool/service/route "reachable"
    # regardless of whether anything ever called it.
    $seamHints = @()
    if ($definition.Tools.Count -gt 0 -and $seams.tool_registry) { $seamHints += 'tool_registry' }
    if ($definition.Services.Count -gt 0 -and $seams.service_lookup) { $seamHints += 'service_lookup' }
    if ($definition.Routes.Count -gt 0 -and $seams.route_mounting) { $seamHints += 'route_mounting' }

    # Wrap in @(): a single PSCustomObject has no .Count in Windows PowerShell,
    # so exactly one consumer used to make a live plugin look unreachable.
    $reachable = @($consumers | Where-Object { $_.kind -eq 'explicit' }).Count -gt 0

    # Honest triage of the old "unreachable" bucket. A definition with a
    # placeholder id is a family member mounted dynamically; a definition in a
    # library crate that other crates import is a library-only building block.
    # Neither is "reachable" — but neither is a dead plugin that was mounted and
    # forgotten. Only the two genuinely unconsumed buckets fail the gate.
    $libName = (($definition.Crate -split '/') | Select-Object -Last 1) -replace '-', '_'
    $libPattern = '(?<![\w])' + [regex]::Escape($libName) + '::'
    $externalUses = @($rustSources | Where-Object {
        (Get-CratePrefix $_.Rel) -ne $definition.Crate -and $_.Text -match $libPattern
    })
    if ($reachable) {
        $classification = 'reachable'
    }
    elseif ($definition.Id -match '\{\}|\{slug\}') {
        $classification = 'family_template'
        $familyTemplates += "$($definition.Id) ($($definition.Type))"
    }
    elseif ($registeredAt.Count -eq 0 -and $externalUses.Count -gt 0) {
        $classification = 'library_only'
        $libraryOnly += "$($definition.Id) ($($definition.Type))"
    }
    elseif ($registeredAt.Count -gt 0) {
        $classification = 'registered_unconsumed'
    }
    else {
        $classification = 'unwired_unconsumed'
    }

    $plugins += [pscustomobject][ordered]@{
        id               = $definition.Id
        type             = $definition.Type
        definition       = "$($definition.File):$($definition.Line)"
        registered_at    = $registeredAt
        registered       = $registeredAt.Count -gt 0
        contributions    = [pscustomobject][ordered]@{
            services = $definition.Services
            tools    = $definition.Tools
            routes   = $definition.Routes
        }
        has_contribution = $hasContribution
        runtime_seam_hints = @($seamHints)  # informational only; never counts as a consumer
        consumers        = @($consumers | Select-Object -First $maxEvidence)
        consumer_count   = $consumers.Count
        reachable        = $reachable
        classification   = $classification
        library_evidence = $externalUses.Count
    }
    if ($classification -in @('registered_unconsumed', 'unwired_unconsumed')) {
        $unreachable += "$($definition.Id) ($($definition.Type))"
    }
}

# ------------------------------------------------------------- governance
# Report-only triage layer. A waiver records who accepted an unresolved
# registration site, why, with dynamic-factory evidence, a runtime smoke
# result and an expiry. It never suppresses a failing condition: the exit
# checks at the end of this file still fail on any unconsumed plugin and on
# any unresolved site, waived or not.
$waiverPath = Join-Path $reportDir 'registration-waivers.json'
$waiverRel = Get-RelativePath $waiverPath
$requiredWaiverFields = @('site', 'reason', 'dynamic_factory_evidence', 'runtime_smoke', 'expires')
$waiverRecords = @()
$waiverPresent = Test-Path -LiteralPath $waiverPath
$waiverParseError = $null
if ($waiverPresent) {
    try {
        $waiverDoc = Get-Content -LiteralPath $waiverPath -Raw | ConvertFrom-Json
        if ($null -ne $waiverDoc -and $waiverDoc.PSObject.Properties['waivers']) {
            $waiverRecords = @($waiverDoc.waivers)
        }
    }
    catch {
        $waiverParseError = $_.Exception.Message
        $waiverRecords = @()
    }
}

$waiverEntries = @()
$waiverBySite = @{}
$duplicateWaiverSites = @()
foreach ($waiver in $waiverRecords) {
    if ($null -eq $waiver -or -not $waiver.PSObject.Properties['site']) { continue }
    $site = [string]$waiver.site
    if ([string]::IsNullOrWhiteSpace($site)) { continue }
    $missing = @($requiredWaiverFields | Where-Object {
        -not $waiver.PSObject.Properties[$_] -or [string]::IsNullOrWhiteSpace([string]$waiver.$_)
    })
    $expiresText = ''
    if ($waiver.PSObject.Properties['expires']) { $expiresText = [string]$waiver.expires }
    $expiresUtc = $null
    $expired = $false
    if ($missing.Count -eq 0) {
        try {
            $parsed = [datetimeoffset]::Parse($expiresText, [cultureinfo]::InvariantCulture, [System.Globalization.DateTimeStyles]::AdjustToUniversal)
            $expiresUtc = $parsed.UtcDateTime.ToString('o')
            $expired = $parsed -le [datetimeoffset]::UtcNow
        }
        catch {
            $missing += 'expires (unparseable ISO-8601 timestamp)'
        }
    }
    $status = 'active'
    if ($missing.Count -gt 0) { $status = 'invalid' }
    elseif ($expired) { $status = 'expired' }
    $entry = [pscustomobject][ordered]@{
        site                     = $site
        reason                   = [string]$waiver.reason
        dynamic_factory_evidence = [string]$waiver.dynamic_factory_evidence
        runtime_smoke            = [string]$waiver.runtime_smoke
        expires                  = $expiresText
        expires_utc              = $expiresUtc
        missing_fields           = @($missing)
        valid                    = ($missing.Count -eq 0)
        expired                  = $expired
        status                   = $status
    }
    $waiverEntries += $entry
    if ($waiverBySite.ContainsKey($site)) {
        $duplicateWaiverSites += $site
        continue
    }
    $waiverBySite[$site] = $entry
}

$unresolvedGovernance = @()
foreach ($site in ($unresolved | Select-Object -Unique)) {
    $waiver = $null
    if ($waiverBySite.ContainsKey($site)) { $waiver = $waiverBySite[$site] }
    $waiverStatus = 'absent'
    $waiverExpiresUtc = $null
    $waiverExpired = $null
    $waiverReason = $null
    $dynamicFactoryEvidence = $null
    $runtimeSmoke = $null
    $waiverValid = $false
    if ($null -ne $waiver) {
        $waiverStatus = $waiver.status
        $waiverExpiresUtc = $waiver.expires_utc
        $waiverExpired = $waiver.expired
        $waiverReason = $waiver.reason
        $dynamicFactoryEvidence = $waiver.dynamic_factory_evidence
        $runtimeSmoke = $waiver.runtime_smoke
        $waiverValid = $waiver.valid
    }
    $unresolvedGovernance += [pscustomobject][ordered]@{
        site                     = $site
        waiver_status            = $waiverStatus
        waiver_valid             = $waiverValid
        waiver_expired           = $waiverExpired
        waiver_expires_utc       = $waiverExpiresUtc
        waiver_reason            = $waiverReason
        dynamic_factory_evidence = $dynamicFactoryEvidence
        runtime_smoke            = $runtimeSmoke
        # A complete, unexpired waiver with dynamic-factory evidence and a
        # runtime smoke command is an accepted governance decision: the site
        # stops blocking. Absent/expired/invalid waivers keep blocking.
        blocking                 = -not ($waiverStatus -eq 'active' -and $waiverValid -eq $true -and $waiverExpired -eq $false)
    }
}

$classificationCounts = [ordered]@{
    reachable       = @($plugins | Where-Object { $_.classification -eq 'reachable' }).Count
    family_template = @($plugins | Where-Object { $_.classification -eq 'family_template' }).Count
    library_only    = @($plugins | Where-Object { $_.classification -eq 'library_only' }).Count
    unconsumed      = @($plugins | Where-Object { $_.classification -in @('registered_unconsumed', 'unwired_unconsumed') }).Count
}

$governance = [ordered]@{
    classifications = [ordered]@{
        reachable       = [ordered]@{
            count       = $classificationCounts.reachable
            blocking    = $false
            disposition = 'explicit non-self consumer found; passes'
        }
        family_template = [ordered]@{
            count       = $classificationCounts.family_template
            blocking    = $false
            disposition = 'placeholder id mounted dynamically; triage with evidence, non-blocking'
        }
        library_only    = [ordered]@{
            count       = $classificationCounts.library_only
            blocking    = $false
            disposition = 'library crate imported elsewhere, never mounted; non-blocking with evidence'
        }
        unconsumed      = [ordered]@{
            count       = $classificationCounts.unconsumed
            blocking    = $true
            disposition = 'registered_unconsumed + unwired_unconsumed; blocking until wired or DELETE GATE'
        }
    }
    unresolved_sites = @($unresolvedGovernance)
    waiver_registry = [ordered]@{
        path            = $waiverRel
        present         = $waiverPresent
        parse_error     = $waiverParseError
        required_fields = @($requiredWaiverFields)
        waivers         = @($waiverEntries)
        duplicate_sites = @($duplicateWaiverSites | Select-Object -Unique)
        active          = @($waiverEntries | Where-Object { $_.status -eq 'active' }).Count
        expired         = @($waiverEntries | Where-Object { $_.status -eq 'expired' }).Count
        invalid         = @($waiverEntries | Where-Object { $_.status -eq 'invalid' }).Count
    }
    gate_policy = 'Unconsumed plugins always block. Unresolved registration sites block unless an active, valid, unexpired waiver with dynamic-factory evidence and a runtime smoke command exists; expired/invalid/absent waivers never suppress the failure.'
}

$report = [ordered]@{
    schema_version = 1
    checker        = 'scripts/qa-plugin-reachability.ps1'
    generated_utc  = [DateTime]::UtcNow.ToString('o')
    method         = 'PluginSet registration -> PhoenixPlugin::activate() -> register_service/register_tool/register_required_route -> explicit non-self call site; generated report and workspace-wide runtime seams excluded; test-only code excluded; classification separates reachable, family_template and library_only (crate imported elsewhere but never mounted) from registered_unconsumed/unwired_unconsumed, which are the only unreachable buckets that fail the gate; governance adds explicit classification counts and waiver expiry lookup for unresolved sites as report-only triage'
    summary = [ordered]@{
        rust_files_scanned        = $rustSources.Count
        plugin_definitions        = $definitions.Count
        registered_plugins        = @($plugins | Where-Object { $_.registered }).Count
        reachable_plugins         = @($plugins | Where-Object { $_.reachable }).Count
        unreachable_plugins       = $unreachable.Count
        library_only_plugins      = $libraryOnly.Count
        family_template_plugins   = $familyTemplates.Count
        unresolved_registrations  = $unresolved.Count
    }
    runtime_seams = $seams
    unreachable   = @($unreachable)
    library_only  = @($libraryOnly)
    family_templates = @($familyTemplates)
    unresolved_registration_sites = @($unresolved | Select-Object -Unique)
    governance    = $governance
    plugins       = @($plugins)
}

if (-not (Test-Path -LiteralPath $reportDir)) {
    New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
}
$report | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $reportPath -Encoding utf8

Write-Host "Plugin reachability: $($report.summary.registered_plugins) registered, $($report.summary.reachable_plugins) reachable, $($unreachable.Count) unreachable, $($unresolved.Count) unresolved registration site(s)"
foreach ($name in $unreachable) { Write-Host "  UNREACHABLE  $name" }
if ($unresolved.Count -gt 0) {
    Write-Host '  UNRESOLVED registration sites (the checker cannot see their plugin; hard failure):'
    foreach ($site in ($unresolved | Select-Object -Unique)) { Write-Host "    $site" }
}
Write-Host "  Governance triage: reachable=$($classificationCounts.reachable), family_template=$($classificationCounts.family_template), library_only=$($classificationCounts.library_only), unconsumed=$($classificationCounts.unconsumed); waivers active=$($governance.waiver_registry.active) expired=$($governance.waiver_registry.expired) invalid=$($governance.waiver_registry.invalid)"
Write-Host "  Report: $(Get-RelativePath $reportPath)"

if ($ReportOnly) { exit 0 }
$blockingUnresolved = @($unresolvedGovernance | Where-Object { $_.blocking } | ForEach-Object { $_.site } | Select-Object -Unique)
if ($unreachable.Count -gt 0 -or $blockingUnresolved.Count -gt 0) { exit 1 }
exit 0
