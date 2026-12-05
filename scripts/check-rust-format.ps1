# Compatibility shim — canonical home: powershell/qa/gates/check-rust-format.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\gates\check-rust-format.ps1') @args
exit $LASTEXITCODE
