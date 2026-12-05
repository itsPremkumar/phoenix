# Compatibility shim — canonical home: powershell/qa/gates/verify-hardcodes.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\gates\verify-hardcodes.ps1') @args
exit $LASTEXITCODE
