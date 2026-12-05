# Compatibility shim — canonical home: powershell/qa/gates/check-endpoint-drift.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\gates\check-endpoint-drift.ps1') @args
exit $LASTEXITCODE
