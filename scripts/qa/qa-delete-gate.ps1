# Compatibility shim — canonical home: powershell/qa/gates/qa-delete-gate.ps1
& (Join-Path $PSScriptRoot '..\..\powershell\qa\gates\qa-delete-gate.ps1') @args
exit $LASTEXITCODE
