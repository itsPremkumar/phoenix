# Parse check for every Phoenix PowerShell file.
# Exits 1 and prints each file with parse errors; exits 0 when all parse.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$files = @()
$files += Get-ChildItem -LiteralPath $root -File -Filter *.ps1
$files += Get-ChildItem -LiteralPath (Join-Path $root 'scripts') -Recurse -File -Filter *.ps1
$files += Get-ChildItem -LiteralPath (Join-Path $root 'powershell') -Recurse -File -Filter *.ps1
$failures = @()
foreach ($file in $files) {
    $tokens = $null
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$errors)
    if ($errors -and $errors.Count -gt 0) {
        foreach ($error in $errors) {
            $failures += "{0}:{1}: {2}" -f $file.FullName.Replace("$root\", ''), $error.Extent.StartLineNumber, $error.Message
        }
    }
}
if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Host "PARSE FAIL: $_" }
    Write-Host "parsed $($files.Count) files, $($failures.Count) error(s)"
    exit 1
}
Write-Host "parsed $($files.Count) PowerShell files, 0 errors"
