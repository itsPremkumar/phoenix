# Compatibility shim — canonical home: powershell/entrypoints/start.ps1
& (Join-Path $PSScriptRoot 'powershell\entrypoints\start.ps1') @args
exit $LASTEXITCODE
