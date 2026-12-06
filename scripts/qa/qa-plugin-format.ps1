# Compatibility shim — canonical home: powershell/qa/gates/qa-plugin-format.ps1
& (Join-Path $PSScriptRoot '..\..\powershell\qa\gates\qa-plugin-format.ps1') @args
exit $LASTEXITCODE
