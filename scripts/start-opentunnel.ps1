# Compatibility shim - canonical home: powershell/share/start-opentunnel.ps1
& (Join-Path $PSScriptRoot '..\powershell\share\start-opentunnel.ps1') @args
exit $LASTEXITCODE
