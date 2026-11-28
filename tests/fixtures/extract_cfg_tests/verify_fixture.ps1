# Cargo-free fixture check for extract_cfg_tests.
#
# Verifies the fixture stays a balanced #[cfg(test)] module with >=1 #[test]
# despite braces inside strings, char literals, raw strings and comments.
# The Rust unit tests in src/main.rs exercise the real extractor; this script
# lets the same fixture be checked on machines where cargo is unavailable.
# Run: powershell -ExecutionPolicy Bypass -File tests/fixtures/extract_cfg_tests/verify_fixture.ps1
$ErrorActionPreference = 'Stop'
$fixture = Split-Path -Parent $MyInvocation.MyCommand.Path
$fixture = Join-Path $fixture 'fixtures/balanced_module.rs'
$text = Get-Content -LiteralPath $fixture -Raw
$failures = @()

function Assert-Check([string]$name, [bool]$ok, [string]$detail) {
    if ($ok) { Write-Output "PASS  $name" }
    else { $script:failures += "$name : $detail"; Write-Output "FAIL  $name : $detail" }
}

function Get-MatchingBrace([string]$source, [int]$open) {
    $depth = 0
    $inLine = $false
    $inBlock = $false
    $inString = $false
    $inRaw = $false
    for ($i = $open; $i -lt $source.Length; $i++) {
        $c = $source[$i]
        $next = if ($i + 1 -lt $source.Length) { $source[$i + 1] } else { [char]0 }
        if ($inBlock) {
            if ($c -eq '*' -and $next -eq '/') { $inBlock = $false; $i++; continue }
            continue
        }
        if ($inLine) {
            if ($c -eq "`n") { $inLine = $false }
            continue
        }
        if ($inRaw) {
            if ($c -eq '"' -and $next -eq '#') { $inRaw = $false; $i++; continue }
            continue
        }
        if ($inString) {
            if ($c -eq '\') { $i++; continue }
            if ($c -eq '"') { $inString = $false; continue }
            continue
        }
        if ($c -eq '/' -and $next -eq '/') { $inLine = $true; $i++; continue }
        if ($c -eq '/' -and $next -eq '*') { $inBlock = $true; $i++; continue }
        if ($c -eq 'r' -and $next -eq '#' -and $i + 2 -lt $source.Length -and $source[$i + 2] -eq '"') {
            $inRaw = $true
            $i += 2
            continue
        }
        if ($c -eq '"') { $inString = $true; continue }
        if ($c -eq "'") { $i += 2; continue }
        if ($c -eq '{') { $depth++; continue }
        if ($c -eq '}') {
            $depth--
            if ($depth -eq 0) { return $i }
            continue
        }
    }
    return -1
}

$moduleAt = $text.IndexOf('mod tests')
Assert-Check 'fixture has an inline tests module' ($moduleAt -ge 0) 'missing "mod tests"'
if ($moduleAt -ge 0) {
    $open = $text.IndexOf('{', $moduleAt)
    $close = Get-MatchingBrace $text $open
    Assert-Check 'fixture module braces balance past string/comment braces' ($close -gt $open) "open=$open close=$close"
    if ($close -gt $open) {
        $body = $text.Substring($open + 1, $close - $open - 1)
        $testCount = [regex]::Matches($body, '#\s*\[test\]').Count
        Assert-Check 'extracted module contains >=1 #[test]' ($testCount -ge 1) "found $testCount"
        Assert-Check 'both tests survive extraction' ($testCount -eq 2 -and $body.Contains('fn second_test_is_not_truncated')) 'second test was truncated'
        Assert-Check 'tricky literals are present in the fixture' ($body.Contains("contains('{')") -and $body.Contains('raw } brace {') -and $body.Contains('block comment with { and } braces')) 'fixture lost its string/raw-string/comment braces'
    }
}

if ($failures.Count -gt 0) { Write-Output "FIXTURE CHECK FAILED: $($failures.Count)"; exit 1 }
Write-Output 'FIXTURE CHECK PASSED'
exit 0
