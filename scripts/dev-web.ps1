# Compatibility shim - canonical home: powershell/dev/dev-web.ps1
& (Join-Path $PSScriptRoot '..\powershell\dev\dev-web.ps1') @args
exit $LASTEXITCODE
