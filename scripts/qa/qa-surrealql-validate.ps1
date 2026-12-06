# Compatibility shim - canonical home: powershell/qa/gates/qa-surrealql-validate.ps1
& (Join-Path $PSScriptRoot '..\..\powershell\qa\gates\qa-surrealql-validate.ps1') @args
exit $LASTEXITCODE
