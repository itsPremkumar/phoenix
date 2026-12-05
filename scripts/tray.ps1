# Compatibility shim - canonical home: powershell/runtime/tray.ps1
& (Join-Path $PSScriptRoot '..\powershell\runtime\tray.ps1') @args
exit $LASTEXITCODE
