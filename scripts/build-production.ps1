# Compatibility shim - canonical home: powershell/build/build-production.ps1
& (Join-Path $PSScriptRoot '..\powershell\build\build-production.ps1') @args
exit $LASTEXITCODE
