# Parse check for every Phoenix PowerShell file.
# Exits 1 and prints each file with parse errors; exits 0 when all parse.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$files = @(Get-ChildItem -LiteralPath $root -File -Filter *.ps1)
foreach ($folder in @('scripts','powershell','apps','seed','tests','.phoenix/tray')) {
    $directory = Join-Path $root $folder
    if (Test-Path -LiteralPath $directory -PathType Container) {
        $files += @(Get-ChildItem -LiteralPath $directory -Recurse -File -Filter *.ps1)
    }
}
if ($files.Count -eq 0) { throw 'PowerShell discovery found no files' }
$failures = @()
foreach ($file in $files) {
    $tokens = $null
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$errors)
    if ($errors -and $errors.Count -gt 0) {
        foreach ($parseError in $errors) {
            $failures += "{0}:{1}: {2}" -f $file.FullName.Replace("$root\", ''), $parseError.Extent.StartLineNumber, $parseError.Message
        }
    }
}
if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Host "PARSE FAIL: $_" }
    Write-Host "parsed $($files.Count) files, $($failures.Count) error(s)"
    exit 1
}
Write-Host "parsed $($files.Count) PowerShell files, 0 errors"
