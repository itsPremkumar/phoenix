# Contract test for the PowerShell PSScriptAnalyzer gate.
# Usage:
#   powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/PSScriptAnalyzerGate.Tests.ps1
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$gate = Join-Path $root 'powershell/qa/gates/check-powershell-lint.ps1'
if (-not (Test-Path -LiteralPath $gate -PathType Leaf)) {
    throw "Missing gate script: $gate"
}

$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("phoenix-pslint-test-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null

try {
    $cleanDir = Join-Path $tempRoot 'clean'
    $badDir = Join-Path $tempRoot 'bad'
    $configDir = Join-Path $tempRoot 'config'
    New-Item -ItemType Directory -Path $cleanDir, $badDir, $configDir -Force | Out-Null

    @'
{
  "psscriptanalyzer": "1.25.0"
}
'@ | Set-Content -LiteralPath (Join-Path $configDir 'versions.json') -Encoding UTF8

    # Clean fixture: simple function with approved verb and no analyzer violations.
    @'
function Get-Greeting {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [string]$Name
    )
    return "Hello $Name"
}
'@ | Set-Content -LiteralPath (Join-Path $cleanDir 'Good.ps1') -Encoding UTF8

    # Bad fixture: assigns to an automatic variable (high-signal defect).
    @'
function Get-Broken {
    [CmdletBinding()]
    param()
    $Args = 'oops'
    return $Args
}
'@ | Set-Content -LiteralPath (Join-Path $badDir 'Bad.ps1') -Encoding UTF8

    $settingsPath = Join-Path $tempRoot 'settings.psd1'
    @'
@{
    Severity = @('Error', 'Warning', 'Information')
    ExcludeRules = @('PSAvoidUsingWriteHost', 'PSAvoidUsingPositionalParameters')
}
'@ | Set-Content -LiteralPath $settingsPath -Encoding UTF8

    $emptyBaseline = Join-Path $tempRoot 'baseline-empty.json'
    @'
{
  "schema_version": 1,
  "generated_at": "2026-12-24",
  "description": "Empty baseline for test fixture.",
  "entries": {}
}
'@ | Set-Content -LiteralPath $emptyBaseline -Encoding UTF8

    # Clean fixture should pass.
    $cleanOutput = & powershell -NoProfile -ExecutionPolicy Bypass -File $gate -Root $tempRoot -ScanPath $cleanDir -SettingsPath $settingsPath -BaselinePath $emptyBaseline 2>&1 | Out-String
    $cleanExit = $LASTEXITCODE
    if ($cleanExit -ne 0) {
        throw "Expected clean fixture to pass but gate exited $cleanExit.`n$cleanOutput"
    }
    if ($cleanOutput -notmatch 'PSScriptAnalyzer gate passed') {
        throw "Expected pass marker in clean output.`n$cleanOutput"
    }

    # Bad fixture should fail when not baselined.
    $badOutput = & powershell -NoProfile -ExecutionPolicy Bypass -File $gate -Root $tempRoot -ScanPath $badDir -SettingsPath $settingsPath -BaselinePath $emptyBaseline 2>&1 | Out-String
    $badExit = $LASTEXITCODE
    if ($badExit -eq 0) {
        throw "Expected bad fixture to fail but gate exited 0.`n$badOutput"
    }
    if ($badOutput -notmatch 'PSAvoidAssignmentToAutomaticVariable') {
        throw "Expected rule name in bad fixture output.`n$badOutput"
    }

    # Bad fixture should pass when the exact finding is baselined.
    $baselinePath = Join-Path $tempRoot 'baseline.json'
    Import-Module PSScriptAnalyzer -RequiredVersion 1.25.0 -ErrorAction Stop
    $badFile = Join-Path $badDir 'Bad.ps1'
    $findings = @(Invoke-ScriptAnalyzer -Path $badFile -Settings $settingsPath)
    $entries = @{}
    foreach ($f in $findings) {
        $rel = 'bad/Bad.ps1'
        if (-not $entries.ContainsKey($rel)) { $entries[$rel] = @{} }
        $rule = [string]$f.RuleName
        if (-not $entries[$rel].ContainsKey($rule)) { $entries[$rel][$rule] = 0 }
        $entries[$rel][$rule] = [int]$entries[$rel][$rule] + 1
    }
    $baselineObj = [ordered]@{
        schema_version = 1
        generated_at = '2026-12-24'
        description = 'Test baseline.'
        entries = $entries
    }
    $baselineObj | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $baselinePath -Encoding UTF8

    $baselinedOutput = & powershell -NoProfile -ExecutionPolicy Bypass -File $gate -Root $tempRoot -ScanPath $badDir -SettingsPath $settingsPath -BaselinePath $baselinePath 2>&1 | Out-String
    $baselinedExit = $LASTEXITCODE
    if ($baselinedExit -ne 0) {
        throw "Expected baselined bad fixture to pass but gate exited $baselinedExit.`n$baselinedOutput"
    }

    Write-Host 'PSScriptAnalyzerGate tests passed'
    exit 0
}
finally {
    if (Test-Path -LiteralPath $tempRoot) {
        Remove-Item -LiteralPath $tempRoot -Recurse -Force
    }
}
