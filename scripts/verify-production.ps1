# Compatibility shim — canonical home: powershell/qa/gates/verify-production.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\gates\verify-production.ps1') @args
exit $LASTEXITCODE
