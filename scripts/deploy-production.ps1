# Compatibility shim - canonical home: powershell/build/deploy-production.ps1
& (Join-Path $PSScriptRoot '..\powershell\build\deploy-production.ps1') @args
exit $LASTEXITCODE
