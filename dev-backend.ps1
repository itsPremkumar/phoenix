# Compatibility shim — canonical home: powershell/entrypoints/dev-backend.ps1
& (Join-Path $PSScriptRoot 'powershell\entrypoints\dev-backend.ps1') @args
exit $LASTEXITCODE
