# Run the public wrappers against disposable entry points only.
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$fixture = New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Phoenix wrappers $([guid]::NewGuid())")
try {
    $targets = New-Item -ItemType Directory -Path (Join-Path $fixture.FullName 'powershell/entrypoints')
    foreach ($name in 'dev-backend','install-surrealdb','install','package-windows','setup','start') {
        $wrapper = Join-Path $fixture.FullName "$name.ps1"
        Copy-Item -LiteralPath (Join-Path $repo "$name.ps1") -Destination $wrapper
        $target = Join-Path $targets.FullName "$name.ps1"
        Set-Content -LiteralPath $target -Value @'
param([switch]$Preview, [string]$Label)
if (!$Preview -or $Label -ne 'two words') { throw 'Arguments lost' }
'accepted'
'@
        $global:LASTEXITCODE = 37
        $result = & $wrapper -Preview -Label 'two words'
        if ($LASTEXITCODE -ne 0 -or $result -ne 'accepted') { throw "$name inherited an unrelated failure or lost output" }
        Set-Content -LiteralPath $target -Value 'exit 23'
        & $wrapper
        if ($LASTEXITCODE -ne 23) { throw "$name lost the entry point exit code" }
        Remove-Item -LiteralPath $target
        $failed = $false
        try { & $wrapper } catch [System.Management.Automation.CommandNotFoundException] { $failed = $true }
        if (!$failed) { throw "$name accepted a missing entry point" }
    }
} finally {
    Remove-Item -LiteralPath $fixture.FullName -Recurse
}
Write-Host 'Six root wrappers passed success, failure and missing-target checks.'
