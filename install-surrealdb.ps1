# Compatibility shim ? canonical home: powershell/entrypoints/install-surrealdb.ps1
$ErrorActionPreference = 'Stop'
$global:LASTEXITCODE = 0
& (Join-Path $PSScriptRoot 'powershell\entrypoints\install-surrealdb.ps1') @args
exit $LASTEXITCODE
