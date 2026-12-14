# Compatibility shim ? canonical home: powershell/entrypoints/dev-backend.ps1
$ErrorActionPreference = 'Stop'
$global:LASTEXITCODE = 0
& (Join-Path $PSScriptRoot 'powershell\entrypoints\dev-backend.ps1') @args
exit $LASTEXITCODE
