# Compatibility shim — canonical home: powershell/qa/smoke/auth_smoke.ps1
& (Join-Path $PSScriptRoot '..\powershell\qa\smoke\auth_smoke.ps1') @args
exit $LASTEXITCODE
