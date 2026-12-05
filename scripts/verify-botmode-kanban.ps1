# Compatibility shim — canonical home: powershell/qa/smoke/verify-botmode-kanban.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\smoke\verify-botmode-kanban.ps1') @args
exit $LASTEXITCODE
