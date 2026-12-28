<#
.SYNOPSIS
    Dot-sourceable source-scan helpers shared by the QA gates.

.DESCRIPTION
    Both plugin QA gates dot-source this library for one definition of
    "production text" (cfg(test) code removed) and balanced delimiter scanning.
    Braces and parentheses use the same scanner with different delimiter pairs.

        . (Join-Path $PSScriptRoot '..\lib\qa-source-scan.ps1')

.NOTES
    This file does not set $ErrorActionPreference, write output, or exit: it is
    safe to dot-source from any script scope.
#>

# One compiled regex per file (instead of a per-line loop) keeps the scan
# CI-friendly. Identical to the pattern used by both existing QA gates.
$script:QaSourceScanTestCodePattern = '(?ms)^#\s*\[cfg\(test\)\][^\r\n]*\r?\n(?:(?:pub\s+)?(?:async\s+)?(?:mod|impl|fn)\s+[^\r\n]*\{\r?\n)(?:(?!^\}).)*?^\}'
$script:QaSourceScanTestCodeRegex = [regex]::new($script:QaSourceScanTestCodePattern, [System.Text.RegularExpressions.RegexOptions]::Compiled)

function Resolve-QaRoot {
    param(
        [AllowEmptyString()][string]$Root,
        [Parameter(Mandatory)][string]$ScriptPath
    )
    if ([string]::IsNullOrWhiteSpace($Root)) {
        $Root = Split-Path -Parent $ScriptPath
        for ($parent = 0; $parent -lt 3; $parent++) {
            $Root = Split-Path -Parent $Root
        }
    }
    return (Resolve-Path -LiteralPath $Root).Path
}

# Remove `#[cfg(test)]`-gated modules/impls/functions. A plain file exclusion
# is not enough: many plugin crates keep their only consumer in a unit test,
# which must not count as production reachability.
function Get-ProductionText {
    param([string]$full)
    $raw = Get-Content -LiteralPath $full -Raw
    if (-not $raw) { return '' }
    return $script:QaSourceScanTestCodeRegex.Replace($raw, '')
}

# Return a balanced source block beginning at OpenIndex, skipping quoted
# strings so delimiter characters in format strings do not affect nesting.
function Get-BalancedSourceBlock {
    param(
        [string]$text,
        [int]$openIndex,
        [char]$openCharacter,
        [char]$closeCharacter
    )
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
        if ($c -eq $openCharacter) { $depth++ }
        elseif ($c -eq $closeCharacter) {
            $depth--
            if ($depth -eq 0) { return $text.Substring($openIndex, $i - $openIndex + 1) }
        }
    }
    return ''
}

function Get-QaPluginImplementationPattern {
    '(?m)^impl[^\r\n]*\bPhoenixPlugin\s+for\s+(\w+)[^\r\n]*\{'
}

function Get-QaPropertyValue {
    param([object]$Source, [string]$Name, $Default)
    if ($null -eq $Source) { return $Default }
    $property = $Source.PSObject.Properties[$Name]
    if ($null -eq $property -or $null -eq $property.Value) { return $Default }
    return $property.Value
}

function Get-QaRelativePath {
    param([string]$Root, [string]$FullPath, [switch]$TrimOutsideRoot)
    $normalizedRoot = $Root.Replace('\', '/').TrimEnd('/')
    $normalizedFullPath = $FullPath.Replace('\', '/')
    if ($normalizedFullPath.StartsWith($normalizedRoot + '/', [System.StringComparison]::OrdinalIgnoreCase)) {
        return $normalizedFullPath.Substring($normalizedRoot.Length + 1)
    }
    if ($TrimOutsideRoot) { return $normalizedFullPath.TrimStart('/') }
    return $normalizedFullPath
}

function Get-QaPluginRustSource {
    param([Parameter(Mandatory)][string]$Root)
    $rustFiles = @(Get-ChildItem -LiteralPath (Join-Path $Root 'crates') -Recurse -File -Filter '*.rs' |
        Where-Object { $_.FullName -notmatch '[\\/](tests?|examples|benches)([\\/]|$)' })
    $rustSources = [System.Collections.Generic.List[object]]::new()
    foreach ($file in $rustFiles) {
        $rustSources.Add([pscustomobject]@{
            Rel  = Get-QaRelativePath -Root $Root -FullPath $file.FullName
            Full = $file.FullName
            Text = Get-ProductionText $file.FullName
        })
    }
    return $rustSources.ToArray()
}

function Resolve-QaArtifact {
    param([string]$Expression, [hashtable]$Constants)
    $value = $Expression.Trim()
    $string = [regex]::Match($value, '"([^"]+)"')
    if ($string.Success) { return $string.Groups[1].Value }
    $ident = [regex]::Match($value, '(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)\s*$')
    if ($ident.Success -and $Constants.ContainsKey($ident.Groups[1].Value)) {
        return $Constants[$ident.Groups[1].Value]
    }
    return $null
}

function Get-QaPluginManifestId {
    param(
        [string]$SourceText,
        [string]$TypeName,
        [string]$PluginImplBody,
        [hashtable]$Constants,
        [string]$ConstantPattern
    )
    $id = $null
    foreach ($definition in [regex]::Matches($SourceText, $ConstantPattern)) {
        if ($definition.Groups[1].Value -eq 'ID') {
            $id = $definition.Groups[2].Value
            break
        }
    }
    $manifestScopes = @($PluginImplBody)
    $inherent = [regex]::Match($SourceText, '(?m)^impl\s+' + [regex]::Escape($TypeName) + '\s*\{')
    if ($inherent.Success) {
        $inherentBody = Get-BalancedSourceBlock $SourceText ($inherent.Index + $inherent.Length - 1) '{' '}'
        if ($inherentBody) { $manifestScopes += $inherentBody }
    }
    foreach ($scope in $manifestScopes) {
        if ($id) { break }
        $manifestCall = [regex]::Match($scope, 'PluginManifest::new\s*\(')
        if (-not $manifestCall.Success) { continue }
        $call = Get-BalancedSourceBlock $scope ($scope.IndexOf('(', $manifestCall.Index)) '(' ')'
        $firstArg = [regex]::Match($call, '\(\s*([^,)]+)')
        if ($firstArg.Success) { $id = Resolve-QaArtifact $firstArg.Groups[1].Value $Constants }
    }
    return $id
}

function Get-QaPluginActivationBody {
    param([string]$PluginImplBody)
    $activate = [regex]::Match($PluginImplBody, '(?m)async\s+fn\s+activate\s*\([^)]*\)[^{]*\{')
    if (-not $activate.Success) { return '' }
    return Get-BalancedSourceBlock $PluginImplBody ($activate.Index + $activate.Length - 1) '{' '}'
}

function Get-QaPluginImplementation {
    param(
        [Parameter(Mandatory)][object[]]$Sources,
        [Parameter(Mandatory)][string]$ImplementationPattern,
        [Parameter(Mandatory)][string]$ConstantPattern
    )
    $implementations = [System.Collections.Generic.List[object]]::new()
    foreach ($source in $Sources) {
        $constants = @{}
        foreach ($match in [regex]::Matches($source.Text, $ConstantPattern)) {
            $constants[$match.Groups[1].Value] = $match.Groups[2].Value
        }
        foreach ($match in [regex]::Matches($source.Text, $ImplementationPattern)) {
            $typeName = $match.Groups[1].Value
            $open = $match.Index + $match.Length - 1
            $implementationBody = Get-BalancedSourceBlock $source.Text $open '{' '}'
            if (-not $implementationBody) { continue }
            $id = Get-QaPluginManifestId -SourceText $source.Text -TypeName $typeName `
                -PluginImplBody $implementationBody -Constants $constants -ConstantPattern $ConstantPattern
            if (-not $id) { continue }
            $implementations.Add([pscustomobject]@{
                Source         = $source
                TypeName       = $typeName
                Id             = $id
                Line           = 1 + $source.Text.Substring(0, $match.Index).Split("`n").Count
                Constants      = $constants
                ActivationBody = Get-QaPluginActivationBody -PluginImplBody $implementationBody
            })
        }
    }
    return $implementations.ToArray()
}

function Get-QaPluginToolNamesByType {
    param(
        [Parameter(Mandatory)][object[]]$Sources,
        [Parameter(Mandatory)][string]$ToolImplementationPattern
    )
    $toolNames = @{}
    foreach ($source in $Sources) {
        foreach ($match in [regex]::Matches($source.Text, $ToolImplementationPattern)) {
            $typeName = $match.Groups[1].Value
            if ($toolNames.ContainsKey($typeName)) { continue }
            $spec = [regex]::Match($match.Groups['body'].Value, 'ToolSpec::new\(\s*"([^"]+)"')
            if ($spec.Success) { $toolNames[$typeName] = $spec.Groups[1].Value }
        }
    }
    return $toolNames
}

function Get-QaPluginRegistration {
    param(
        [Parameter(Mandatory)][string]$ActivationBody,
        [Parameter(Mandatory)][hashtable]$Constants,
        [Parameter(Mandatory)][string]$PluginId,
        [Parameter(Mandatory)][hashtable]$ToolNameByType
    )
    $services = [System.Collections.Generic.List[string]]::new()
    $tools = [System.Collections.Generic.List[string]]::new()
    $toolTypes = [System.Collections.Generic.List[string]]::new()
    $routes = [System.Collections.Generic.List[string]]::new()
    $health = [System.Collections.Generic.List[string]]::new()

    foreach ($call in [regex]::Matches($ActivationBody, 'register_required_route\s*\(([^;]*)\)')) {
        $artifact = Resolve-QaArtifact $call.Groups[1].Value $Constants
        if ($artifact) { $routes.Add(($artifact -replace '\{\}', $PluginId)) }
    }
    foreach ($call in [regex]::Matches($ActivationBody, 'register_tool\s*\(([^;]*)')) {
        $typeMatch = [regex]::Match($call.Groups[1].Value, 'Arc::new\s*\(\s*([A-Za-z_]\w*)')
        if (-not $typeMatch.Success) { continue }
        $toolType = $typeMatch.Groups[1].Value
        $toolTypes.Add($toolType)
        if ($ToolNameByType.ContainsKey($toolType)) { $tools.Add($ToolNameByType[$toolType]) }
    }
    foreach ($call in [regex]::Matches($ActivationBody, 'register_service\s*\(([^,;)]*)')) {
        $artifact = Resolve-QaArtifact $call.Groups[1].Value $Constants
        if ($artifact) { $services.Add($artifact) }
    }
    foreach ($call in [regex]::Matches($ActivationBody, 'register_health(?:_check|_probe)?\s*\(\s*"([^"]+)"')) {
        $health.Add($call.Groups[1].Value)
    }
    foreach ($call in [regex]::Matches($ActivationBody, '"(/[^"]*health[^"]*)"')) {
        $health.Add($call.Groups[1].Value)
    }

    return [pscustomobject]@{
        Services = $services.ToArray()
        Tools    = $tools.ToArray()
        ToolTypes = $toolTypes.ToArray()
        Routes   = $routes.ToArray()
        Health   = $health.ToArray()
    }
}
