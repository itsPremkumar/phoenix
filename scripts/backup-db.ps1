# Compatibility shim - canonical home: powershell/runtime/backup-db.ps1
& (Join-Path $PSScriptRoot '..\powershell\runtime\backup-db.ps1') @args
exit $LASTEXITCODE
