# Compatibility shim — canonical home: powershell/qa/gates/qa-plugin-reachability.ps1
& (Join-Path $PSScriptRoot '..\..\powershell\qa\gates\qa-plugin-reachability.ps1') @args
exit $LASTEXITCODE
