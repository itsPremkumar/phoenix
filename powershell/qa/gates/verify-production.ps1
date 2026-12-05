<#
.SYNOPSIS
Run a selected verification scope with one build/test job and preserved reports.
.DESCRIPTION
Does not start/stop the live backend, run legacy service smoke scripts, import user
data, or deploy. A passing scope is not a production certificate. Default scope
is a read-only inventory plus verification-tool tests. Frontend-unit explicitly
includes nested relay/extra suites, but not a production build or browser E2E.
.EXAMPLE
./powershell/qa/gates/verify-production.ps1 -Scope recovery
#>
[CmdletBinding()]
param(
    [ValidateSet('inventory', 'core', 'recovery', 'frontend-unit', 'workspace')]
    [string]$Scope = 'inventory',
    [string]$OutputRoot,
    [ValidateRange(1, 7200)]
    [int]$TimeoutSeconds = 3600,
    [switch]$List,
    [switch]$RequireReleaseReady
)

$ErrorActionPreference = 'Stop'
$arguments = @((Join-Path $PSScriptRoot '..\..\..\scripts\verify-production.mjs'), '--scope', $Scope, '--timeout-seconds', "$TimeoutSeconds")
if ($OutputRoot) { $arguments += @('--output-root', $OutputRoot) }
if ($List) { $arguments += '--list' }
if ($RequireReleaseReady) { $arguments += '--require-release-ready' }
& node @arguments
exit $LASTEXITCODE
