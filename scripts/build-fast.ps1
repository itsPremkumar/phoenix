# Compatibility shim - canonical home: powershell/build/build-fast.ps1
& (Join-Path $PSScriptRoot '..\powershell\build\build-fast.ps1') @args
exit $LASTEXITCODE
