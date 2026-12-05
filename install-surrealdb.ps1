# Compatibility shim — canonical home: powershell/entrypoints/install-surrealdb.ps1
& (Join-Path $PSScriptRoot 'powershell\entrypoints\install-surrealdb.ps1') @args
exit $LASTEXITCODE
