# W0 governance: deterministic DELETE GATE evidence packet builder/checker.
#
# A candidate may be removed only with a signed evidence packet (see
# DUPLICATION_CONSOLIDATION_MASTER_PLAN.md section 2). This script never decides
# from a supplied "decision" field: it rebuilds the decision from evidence and
# fails closed when any mandatory field is missing, an capability row is
# UNCOVERED, equivalence is red, live references remain, smoke failed, or a
# plugin-format/route removal has no migration note and alias route.
#
# Operator evidence:  config/qa/delete-gate/<candidate>.evidence.json
# Generated packet:   config/qa/delete-gate/<candidate>.json
#
# Non-destructive with respect to source: only the two report JSON files above
# are written. An existing *.evidence.json is never modified.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File powershell/qa/gates/qa-delete-gate.ps1 -Candidate <id>
#   powershell -ExecutionPolicy Bypass -File powershell/qa/gates/qa-delete-gate.ps1 --check-all
param(
    [string]$Root,
    [string]$Candidate,
    [Alias('check-all')]
    [switch]$CheckAll,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Extra
)

$ErrorActionPreference = 'Stop'

# `--check-all` is the documented spelling; Windows PowerShell 5.1 collects
# double-dash tokens as the first positional argument (`$Root`) before they
# reach ValueFromRemainingArguments. Normalize that case before resolving the
# root so the CI invocation cannot try to resolve `--check-all` as a path.
if ($Root -match '^-{1,2}check[-_]?all$') {
    $CheckAll = $true
    $Root = $null
}
foreach ($argument in @($Extra)) {
    if ($argument -match '^-{0,2}check[-_]?all$') { $CheckAll = $true }
}

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
$gateDir = Join-Path $Root 'config/qa/delete-gate'
$summaryPath = Join-Path $Root 'config/qa/delete-gate-check-all.json'

if (-not (Test-Path -LiteralPath $gateDir)) {
    New-Item -ItemType Directory -Path $gateDir -Force | Out-Null
}

function Get-RelativePath([string]$full) {
    if ($full.StartsWith($Root, [System.StringComparison]::OrdinalIgnoreCase)) {
        return $full.Substring($Root.Length + 1).Replace('\', '/')
    }
    return $full.Replace('\', '/')
}

function Get-Property([object]$source, [string]$name, $default) {
    if ($null -eq $source) { return $default }
    $property = $source.PSObject.Properties[$name]
    if ($null -eq $property -or $null -eq $property.Value) { return $default }
    return $property.Value
}

function As-Array($value) {
    if ($null -eq $value) { return @() }
    return @($value)
}

function Test-NonEmpty([string]$value) {
    return (-not [string]::IsNullOrWhiteSpace($value)) -and ($value -notmatch '^(unknown|TBD|N/?A)$')
}

function New-Packet([string]$id, [object]$evidence, [string]$evidenceRel, [string[]]$missing) {
    $reasons = @()
    foreach ($field in $missing) { $reasons += "missing evidence field: $field" }

    $classification = [string](Get-Property $evidence 'classification' 'UNKNOWN')
    $replacement = [string](Get-Property $evidence 'replacement' 'unknown')
    $matrixRaw = As-Array (Get-Property $evidence 'capability_matrix' $null)
    $signatures = Get-Property $evidence 'signatures' $null
    $equivalence = Get-Property $evidence 'equivalence' $null
    $callSites = @(As-Array (Get-Property $evidence 'call_sites' $null) | ForEach-Object { [string]$_ })
    $registrations = @(As-Array (Get-Property $evidence 'registrations' $null) | ForEach-Object { [string]$_ })
    $reverseDeps = @(As-Array (Get-Property $evidence 'reverse_dependencies' $null) | ForEach-Object { [string]$_ })
    $testWiring = Get-Property $evidence 'test_wiring' $null
    $symbolUsage = Get-Property $evidence 'symbol_usage' $null
    $routeDiff = Get-Property $evidence 'route_diff' $null
    $smoke = Get-Property $evidence 'runtime_smoke' $null
    $formatDelta = Get-Property $evidence 'plugin_format_delta' $null
    $stages = @(As-Array (Get-Property $evidence 'stages' $null) | ForEach-Object { [string]$_ })
    $rollbackTag = [string](Get-Property $evidence 'rollback_tag' '')

    $validClasses = @('LIVE', 'LIBRARY_ONLY', 'FAMILY_TEMPLATE', 'DORMANT', 'MIRROR')
    if ($missing -notcontains 'classification' -and $validClasses -notcontains $classification) {
        $reasons += "classification '$classification' is not in LIVE|LIBRARY_ONLY|FAMILY_TEMPLATE|DORMANT|MIRROR"
    }

    # A packet is always self-describing: when the operator has not supplied a
    # matrix yet, the placeholder row is explicitly UNCOVERED, never assumed
    # to be covered.
    if ($matrixRaw.Count -eq 0) {
        $matrixRaw = @([pscustomobject][ordered]@{
            capability = 'UNSPECIFIED'
            status     = 'UNCOVERED'
            evidence   = ''
        })
    }
    $matrix = @()
    foreach ($row in $matrixRaw) {
        $status = [string](Get-Property $row 'status' 'UNCOVERED')
        $matrix += [pscustomobject][ordered]@{
            capability       = [string](Get-Property $row 'capability' 'unknown')
            status           = $status
            evidence         = [string](Get-Property $row 'evidence' '')
            candidate_owner  = [string](Get-Property $row 'candidate_owner' '')
            replacement_owner = [string](Get-Property $row 'replacement_owner' '')
            gate_maintainer  = [string](Get-Property $row 'gate_maintainer' '')
        }
        if ($status -ne 'COVERED') {
            $reasons += "capability row '$($matrix[$matrix.Count - 1].capability)' is $status"
        }
    }
    if ($missing -notcontains 'capability_matrix' -and $matrix.Count -eq 0) {
        $reasons += 'capability matrix has no rows (evidence of equivalence is absent)'
    }

    foreach ($signer in @('candidate_owner', 'replacement_owner', 'gate_maintainer')) {
        $value = [string](Get-Property $signatures $signer '')
        if (-not (Test-NonEmpty $value)) { $reasons += "capability matrix is not signed by $signer" }
    }

    $equivalenceCommand = [string](Get-Property $equivalence 'command' '')
    $equivalenceExit = Get-Property $equivalence 'exit_code' $null
    if (-not (Test-NonEmpty $equivalenceCommand)) { $reasons += 'equivalence command is absent' }
    if ($null -eq $equivalenceExit -or [int]$equivalenceExit -ne 0) {
        $reasons += "equivalence exit code is '$equivalenceExit' (must be 0)"
    }

    if ($callSites.Count -gt 0) { $reasons += "$($callSites.Count) live call site(s) remain" }
    if ($registrations.Count -gt 0) { $reasons += "$($registrations.Count) registration(s) remain" }
    if ($reverseDeps.Count -gt 0) { $reasons += "$($reverseDeps.Count) reverse dependency edge(s) remain" }

    $wired = Get-Property $testWiring 'wired' $false
    $wiredTargets = @(As-Array (Get-Property $testWiring 'targets' $null) | ForEach-Object { [string]$_ })
    if ($true -ne $wired) { $reasons += 'test wiring is absent (wired=false)' }
    elseif ($wiredTargets.Count -eq 0) { $reasons += 'test wiring has no named targets' }

    $symbolProd = Get-Property $symbolUsage 'production' $null
    $symbolTests = Get-Property $symbolUsage 'tests' 0
    $symbolMirrors = Get-Property $symbolUsage 'mirrors' 0
    if ($null -eq $symbolProd) { $reasons += 'production symbol usage count is absent' }
    elseif ([int]$symbolProd -ne 0) { $reasons += "production symbol usage count is $symbolProd (must be 0)" }

    $routeBefore = @(As-Array (Get-Property $routeDiff 'before' $null) | ForEach-Object { [string]$_ })
    $routeAfter = @(As-Array (Get-Property $routeDiff 'after' $null) | ForEach-Object { [string]$_ })
    $routeMigration = [string](Get-Property $routeDiff 'migration_note' '')
    $routeAlias = [string](Get-Property $routeDiff 'alias_route' '')
    $routeRemovals = @($routeBefore | Where-Object { $routeAfter -notcontains $_ })
    if ($routeRemovals.Count -gt 0) {
        if (-not (Test-NonEmpty $routeMigration)) { $reasons += 'route removal has no migration_note' }
        if (-not (Test-NonEmpty $routeAlias)) { $reasons += 'route removal has no alias_route' }
    }

    $smokePassed = Get-Property $smoke 'passed' $false
    $smokeEvidence = [string](Get-Property $smoke 'evidence' '')
    if ($true -ne $smokePassed) { $reasons += 'runtime smoke did not pass' }
    if (-not (Test-NonEmpty $smokeEvidence)) { $reasons += 'runtime smoke evidence is absent' }

    $formatRemoved = @(As-Array (Get-Property $formatDelta 'removed_ids' $null) | ForEach-Object { [string]$_ })
    $formatMigrations = @(As-Array (Get-Property $formatDelta 'migration_entries' $null) | ForEach-Object { [string]$_ })
    $formatAliases = @(As-Array (Get-Property $formatDelta 'alias_routes' $null) | ForEach-Object { [string]$_ })
    if ($formatRemoved.Count -gt 0) {
        if ($formatMigrations.Count -lt $formatRemoved.Count) { $reasons += 'plugin-format removal has no migration entry' }
        if ($formatAliases.Count -eq 0) { $reasons += 'plugin-format removal has no alias route' }
    }

    if ($stages.Count -eq 0) { $reasons += 'staged removal plan is absent' }
    foreach ($stage in @('S1', 'S2', 'S3', 'S4', 'S5')) {
        $found = @($stages | Where-Object { $_ -match $stage }).Count -gt 0
        if (-not $found) { $reasons += "staged removal plan is missing $stage" }
    }
    if (-not (Test-NonEmpty $rollbackTag)) { $reasons += 'rollback tag is absent' }

    if ($reasons.Count -gt 0) {
        $decision = 'KEEP'
    }
    elseif ($formatRemoved.Count -gt 0 -or $routeRemovals.Count -gt 0) {
        $decision = 'DELETE_STAGED'
    }
    elseif ($classification -in @('DORMANT', 'LIBRARY_ONLY')) {
        $decision = 'DELETE'
    }
    elseif ($classification -eq 'MIRROR') {
        $decision = 'REGENERATE'
    }
    else {
        $decision = 'KEEP'
    }

    $blindSpots = @()
    if ($reasons.Count -gt 0) { $blindSpots += 'evidence incomplete; deletion is blocked until a signed packet is complete' }

    return [pscustomobject][ordered]@{
        schema_version   = 1
        checker          = 'scripts/qa-delete-gate.ps1'
        generated_utc    = [DateTime]::UtcNow.ToString('o')
        candidate        = $id
        evidence_source  = $evidenceRel
        classification   = $classification
        replacement      = $replacement
        capability_matrix = @($matrix)
        signatures       = [pscustomobject][ordered]@{
            candidate_owner   = [string](Get-Property $signatures 'candidate_owner' '')
            replacement_owner = [string](Get-Property $signatures 'replacement_owner' '')
            gate_maintainer   = [string](Get-Property $signatures 'gate_maintainer' '')
        }
        equivalence      = [pscustomobject][ordered]@{
            command   = $equivalenceCommand
            exit_code = $equivalenceExit
        }
        call_sites           = @($callSites)
        registrations        = @($registrations)
        reverse_dependencies = @($reverseDeps)
        test_wiring          = [pscustomobject][ordered]@{ wired = [bool]$wired; targets = @($wiredTargets) }
        symbol_usage         = [pscustomobject][ordered]@{
            production = $symbolProd
            tests      = $symbolTests
            mirrors    = $symbolMirrors
        }
        route_diff = [pscustomobject][ordered]@{
            before         = @($routeBefore)
            after          = @($routeAfter)
            removed        = @($routeRemovals)
            migration_note = $routeMigration
            alias_route    = $routeAlias
        }
        runtime_smoke = [pscustomobject][ordered]@{ passed = [bool]$smokePassed; evidence = $smokeEvidence }
        plugin_format_delta = [pscustomobject][ordered]@{
            removed_ids      = @($formatRemoved)
            migration_entries = @($formatMigrations)
            alias_routes     = @($formatAliases)
        }
        stages       = @($stages)
        rollback_tag = $rollbackTag
        decision     = $decision
        reasons      = @($reasons)
        blind_spots  = @($blindSpots)
        failed       = $reasons.Count -gt 0
    }
}

function Invoke-Candidate([string]$id) {
    $safeId = [regex]::Replace($id, '[^A-Za-z0-9._-]', '_')
    $evidencePath = Join-Path $gateDir "$safeId.evidence.json"
    $packetPath = Join-Path $gateDir "$safeId.json"
    $evidenceRel = Get-RelativePath $evidencePath
    $evidence = $null
    $missing = @()

    if (-not (Test-Path -LiteralPath $evidencePath)) {
        $missing += 'evidence file'
    }
    else {
        try {
            $evidence = Get-Content -LiteralPath $evidencePath -Raw | ConvertFrom-Json
        }
        catch {
            $missing += 'evidence file (unparseable JSON)'
            $evidence = $null
        }
    }

    $required = @('classification', 'replacement', 'capability_matrix', 'signatures', 'equivalence',
        'call_sites', 'registrations', 'reverse_dependencies', 'test_wiring', 'symbol_usage',
        'route_diff', 'runtime_smoke', 'plugin_format_delta', 'stages', 'rollback_tag')
    foreach ($field in $required) {
        if ($null -eq $evidence -or $null -eq $evidence.PSObject.Properties[$field]) {
            $missing += $field
        }
    }

    $packet = New-Packet $safeId $evidence $evidenceRel $missing
    $packet | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $packetPath -Encoding utf8
    return $packet
}

if ($CheckAll) {
    $evidenceFiles = @(Get-ChildItem -LiteralPath $gateDir -File -Filter '*.evidence.json' | Sort-Object Name)
    $results = @()
    foreach ($file in $evidenceFiles) {
        $id = $file.Name -replace '\.evidence\.json$', ''
        $packet = Invoke-Candidate $id
        $results += [pscustomobject]@{
            candidate = $packet.candidate
            decision  = $packet.decision
            failed    = $packet.failed
            reasons   = @($packet.reasons)
        }
    }
    $summary = [pscustomobject][ordered]@{
        schema_version   = 1
        checker          = 'scripts/qa-delete-gate.ps1 -CheckAll'
        generated_utc    = [DateTime]::UtcNow.ToString('o')
        candidates       = $results.Count
        failed_candidates = @($results | Where-Object { $_.failed }).Count
        results          = @($results)
    }
    $summary | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $summaryPath -Encoding utf8
    Write-Host "DELETE GATE check-all: $($results.Count) candidate(s), $($summary.failed_candidates) failed"
    foreach ($result in $results) {
        Write-Host "  $($result.candidate): $($result.decision)$(if ($result.failed) { ' (FAILED)' })"
        foreach ($reason in $result.reasons) { Write-Host "    - $reason" }
    }
    if ($evidenceFiles.Count -eq 0) {
        Write-Host '  No evidence packets are registered; nothing may be deleted.'
    }
    exit $(if ($summary.failed_candidates -gt 0) { 1 } else { 0 })
}

if (-not $Candidate -or [string]::IsNullOrWhiteSpace($Candidate)) {
    [Console]::Error.WriteLine('qa-delete-gate.ps1: provide -Candidate <id> or --check-all')
    exit 2
}

$packet = Invoke-Candidate $Candidate
Write-Host "DELETE GATE $($packet.candidate): $($packet.decision)"
foreach ($reason in $packet.reasons) { Write-Host "  - $reason" }
Write-Host "  Packet: $(Get-RelativePath (Join-Path $gateDir "$($packet.candidate).json"))"
exit $(if ($packet.failed) { 1 } else { 0 })
