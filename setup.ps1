# Compatibility shim — canonical home: powershell/entrypoints/setup.ps1
& (Join-Path $PSScriptRoot 'powershell\entrypoints\setup.ps1') @args
exit $LASTEXITCODE
