# Compatibility shim - canonical home: powershell/runtime/container-engine.ps1
& (Join-Path $PSScriptRoot '..\powershell\runtime\container-engine.ps1') @args
exit $LASTEXITCODE
