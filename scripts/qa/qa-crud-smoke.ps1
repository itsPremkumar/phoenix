# Compatibility shim — canonical home: powershell/qa/smoke/qa-crud-smoke.ps1
& (Join-Path $PSScriptRoot '..\..\powershell\qa\smoke\qa-crud-smoke.ps1') @args
exit $LASTEXITCODE
