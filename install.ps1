# Compatibility shim ? canonical home: powershell/entrypoints/install.ps1
$ErrorActionPreference = 'Stop'
$global:LASTEXITCODE = 0
& (Join-Path $PSScriptRoot 'powershell\entrypoints\install.ps1') @args
exit $LASTEXITCODE
