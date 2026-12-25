# Compatibility shim - canonical home: powershell/share/share-tunnel.ps1
& (Join-Path $PSScriptRoot '..\powershell\share\share-tunnel.ps1') @args
exit $LASTEXITCODE
