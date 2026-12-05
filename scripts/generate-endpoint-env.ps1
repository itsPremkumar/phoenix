# Compatibility shim - canonical home: powershell/build/generate-endpoint-env.ps1
& (Join-Path $PSScriptRoot '..\powershell\build\generate-endpoint-env.ps1') @args
exit $LASTEXITCODE
