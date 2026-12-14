# Compatibility shim ? canonical home: powershell/entrypoints/setup.ps1
$ErrorActionPreference = 'Stop'
$global:LASTEXITCODE = 0
& (Join-Path $PSScriptRoot 'powershell\entrypoints\setup.ps1') @args
exit $LASTEXITCODE
