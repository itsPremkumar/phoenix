# Compatibility shim — canonical home: powershell/entrypoints/install.ps1
& (Join-Path $PSScriptRoot 'powershell\entrypoints\install.ps1') @args
exit $LASTEXITCODE
