# W0 governance: mirror manifest (informational triage input).
#
# Hashes every tests/cfg/** mirror, resolves the source path recorded in its
# header, counts #[test]/#[tokio::test] attributes, and checks whether the
# source is owned by a wired [[test]] target, a #[path] module or an inline
#[cfg(test)] module. A mirror that holds test attributes with no wired owner is
# a non-loss risk: deleting it would lose the only copy of those tests.
#
# The gate is informational by default (always exits 0). -Strict makes the
# same report blocking; it is used by tests/qa-gates/gate_self_test.ps1 as a
# negative control. It is deliberately not wired into CI as a blocking step.
param(
    [string]$Root,
    [string]$Out,
    [switch]$Strict
)

$ErrorActionPreference = 'Stop'

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $Out) { $Out = Join-Path $Root 'config/qa/mirror-manifest.json' }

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
            $resolved = Normalize-Relative (Join-Path $baseDir $Matches[1])
            if ($resolved.StartsWith('crates/') -or $resolved.StartsWith('tests/') -or $resolved.StartsWith('tools/')) {
                $cargoPaths += $resolved
            }
        }
    }
}

$pathAttributes = @()
foreach ($file in @(Get-ChildItem -LiteralPath (Join-Path $Root 'crates') -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\tests(\\|$)' })) {
    $text = Get-Content -LiteralPath $file.FullName -Raw
    if ($null -eq $text) { $text = '' }
    foreach ($match in [regex]::Matches([string]$text, '#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]')) {
        $resolved = Normalize-Relative (Join-Path (Split-Path -Parent $file.FullName) $match.Groups[1].Value)
        $pathAttributes += $resolved
    }
}

# --------------------------------------------------------------- mirror scan
$mirrorRoot = Join-Path $Root 'tests/cfg'
$mirrors = @()
$atRisk = @()
$testPattern = '#\s*\[(?:(?:[A-Za-z_]\w*)::)*test(?:\([^\]]*\))?\s*\]'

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
        $atRiskFlag = ($testCount -gt 0) -and (-not $owned)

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
            $atRisk += [pscustomobject]@{ mirror = $mirrorRel; test_attributes = $testCount; reason = 'no wired [[test]] target, #[path] module or inline #[cfg(test)] owner' }
        }
    }
}

$totalTests = 0
foreach ($mirror in $mirrors) { $totalTests += [int]$mirror.test_attributes }

$report = [pscustomobject][ordered]@{
    schema_version   = 1
    checker          = 'scripts/qa-mirror-manifest.ps1'
    generated_utc    = [DateTime]::UtcNow.ToString('o')
    informational    = $true
    method           = 'SHA-256 per tests/cfg file; header source path resolved; #[test] attributes counted; ownership from [[test]] path, #[path] attribute or inline #[cfg(test)] module; at_risk means unique tests with no wired owner'
    summary          = [pscustomobject][ordered]@{
        mirror_files      = $mirrors.Count
        test_attributes   = $totalTests
        owned_mirrors     = @($mirrors | Where-Object { $_.owned }).Count
        at_risk_mirrors   = $atRisk.Count
        cargo_test_paths  = $cargoPaths.Count
        path_attributes   = $pathAttributes.Count
    }
    at_risk          = @($atRisk)
    mirrors          = @($mirrors)
}

$outDir = Split-Path -Parent $Out
if (-not (Test-Path -LiteralPath $outDir)) { New-Item -ItemType Directory -Path $outDir -Force | Out-Null }
$report | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Out -Encoding utf8

Write-Host "Mirror manifest: $($mirrors.Count) file(s), $($report.summary.test_attributes) test attribute(s), $($atRisk.Count) at risk"
foreach ($entry in ($atRisk | Select-Object -First 20)) { Write-Host "  AT-RISK  $($entry.mirror) ($($entry.test_attributes) test(s))" }
Write-Host "  Report: $(Get-RelativePath $Out)"
if ($Strict -and $atRisk.Count -gt 0) { exit 1 }
exit 0
