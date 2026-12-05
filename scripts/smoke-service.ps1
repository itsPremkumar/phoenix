# Compatibility shim — canonical home: powershell/qa/smoke/smoke-service.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\smoke\smoke-service.ps1') @args
exit $LASTEXITCODE
