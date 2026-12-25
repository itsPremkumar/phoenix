# Compatibility shim - canonical home: powershell/share/share-opentunnel.ps1
& (Join-Path $PSScriptRoot '..\powershell\share\share-opentunnel.ps1') @args
exit $LASTEXITCODE
