# Compatibility shim ? canonical home: powershell/entrypoints/start.ps1
$ErrorActionPreference = 'Stop'
$global:LASTEXITCODE = 0
& (Join-Path $PSScriptRoot 'powershell\entrypoints\start.ps1') @args
exit $LASTEXITCODE
