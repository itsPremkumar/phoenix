# Compatibility shim — canonical home: powershell/entrypoints/package-windows.ps1
& (Join-Path $PSScriptRoot 'powershell\entrypoints\package-windows.ps1') @args
exit $LASTEXITCODE
