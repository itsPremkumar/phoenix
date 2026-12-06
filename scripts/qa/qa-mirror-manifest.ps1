# Compatibility shim — canonical home: powershell/qa/gates/qa-mirror-manifest.ps1
& (Join-Path $PSScriptRoot '..\..\powershell\qa\gates\qa-mirror-manifest.ps1') @args
exit $LASTEXITCODE
