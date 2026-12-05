<#
.SYNOPSIS
    Dot-sourceable shared source-scan helpers extracted from the QA gates:
    Get-BracedBlock, Get-ParenBlock and Get-ProductionText.

.DESCRIPTION
    The three functions below are byte-for-byte the implementations currently
    duplicated in powershell/qa/gates/qa-plugin-format.ps1 and
    powershell/qa/gates/qa-plugin-reachability.ps1. Keeping them in one library gives the
    gates a single definition of "production text" (cfg(test) code removed) and
    of balanced brace/paren block extraction.

    WIRING IS PENDING AND INTENTIONAL: those two gate scripts are owned by
    another agent and are NOT edited here. Once ownership permits, each should
    dot-source this file near its parameter block:

        . (Join-Path $PSScriptRoot '..\lib\qa-source-scan.ps1')

    and delete its local copies of the three functions plus its local
    $testCodePattern/$testCodeRegex definitions. Until then this library is
    inert and neither gate's behavior changes.

.NOTES
    This file does not set $ErrorActionPreference, write output, or exit: it is
    safe to dot-source from any script scope.
#>

# One compiled regex per file (instead of a per-line loop) keeps the scan
# CI-friendly. Identical to the pattern used by both existing QA gates.
$script:QaSourceScanTestCodePattern = '(?ms)^#\s*\[cfg\(test\)\][^\r\n]*\r?\n(?:(?:pub\s+)?(?:async\s+)?(?:mod|impl|fn)\s+[^\r\n]*\{\r?\n)(?:(?!^\}).)*?^\}'
$script:QaSourceScanTestCodeRegex = [regex]::new($script:QaSourceScanTestCodePattern, [System.Text.RegularExpressions.RegexOptions]::Compiled)

# Remove `#[cfg(test)]`-gated modules/impls/functions. A plain file exclusion
# is not enough: many plugin crates keep their only consumer in a unit test,
# which must not count as production reachability.
function Get-ProductionText {
    param([string]$full)
    $raw = Get-Content -LiteralPath $full -Raw
    if (-not $raw) { return '' }
    return $script:QaSourceScanTestCodeRegex.Replace($raw, '')
}

# Return the text from an opening brace to its matching closing brace,
# skipping over quoted strings so braces in format strings do not unbalance it.
function Get-BracedBlock {
    param([string]$text, [int]$openIndex)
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

# Return the text from an opening parenthesis to its matching close, so a
# registration is resolved from its own arguments, not from unrelated code
# that happens to sit nearby.
function Get-ParenBlock {
    param([string]$text, [int]$openIndex)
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
