# Check for cargo-nextest and print the exact command for this workspace.
#
# Dot-source it (or run it) to see whether nextest is available:
#   . .\powershell\build\Enable-Nextest.ps1
#
# This script installs nothing and changes no environment variables.

[CmdletBinding()]
param(
    # Extra arguments appended to the nextest command, e.g. '-p phoenix-documents'.
    [string]$ExtraArgs = ''
)

$ErrorActionPreference = 'Stop'

$nextest = Get-Command cargo-nextest -ErrorAction SilentlyContinue
if (-not $nextest) {
    Write-Host 'cargo-nextest is not installed; nothing was enabled.' -ForegroundColor Yellow
    Write-Host 'Install it, then run this script again:'
    Write-Host '  cargo install cargo-nextest --locked'
    return
}

Write-Host "cargo-nextest: $($nextest.Source)" -ForegroundColor Cyan
Write-Host 'Run the workspace test suite with:' -ForegroundColor Gray
$command = 'cargo nextest run --workspace --no-fail-fast'
if ($ExtraArgs) {
    $command = "$command $ExtraArgs"
}
Write-Host "  $command"
Write-Host ''
Write-Host 'List the test binaries without running them:' -ForegroundColor Gray
Write-Host '  cargo nextest list --workspace'
