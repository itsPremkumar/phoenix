# Run every plain assertion suite in a fresh instance of the current shell.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$engine = (Get-Process -Id $PID).Path
$suites = @(Get-ChildItem -LiteralPath $PSScriptRoot -File -Filter '*.Tests.ps1' | Sort-Object Name)
if ($suites.Count -eq 0) { throw 'No PowerShell suites discovered.' }
$failures = @()
foreach ($suite in $suites) {
    Write-Host "Running $($suite.Name)"
    & $engine -NoProfile -NonInteractive -File $suite.FullName
    $code = $LASTEXITCODE
    if ($code -ne 0) { $failures += "$($suite.Name) (exit $code)" }
}
Write-Host "$($suites.Count - $failures.Count)/$($suites.Count) PowerShell suites passed."
if ($failures.Count) { throw "Failed suites: $($failures -join ', ')" }
