<#
.SYNOPSIS
  Build and package Phoenix: verified Vite assets + the actual Rust executable.

.DESCRIPTION
  Uses locked dependencies, checks the frontend, builds in a fresh verification
  directory, and creates a new checksummed install under target/production.
  Never overwrites frontend/dist or installs, migrates data, or deploys.

  Run from the repository root.
#>
[CmdletBinding()]
param(
  [switch]$Release,
  [string]$OutputRoot,
  [switch]$Offline,
  [ValidateRange(1, 64)]
  [int]$Jobs = 1
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
# Build and verify the binary from the same shared target directory.
$env:CARGO_TARGET_DIR = $script:TargetDir
function Invoke-Checked {
  param([string]$Program, [string[]]$Arguments)
  & $Program @Arguments
  if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}
$previousDist = $env:PHOENIX_FRONTEND_VERIFY_DIST
Push-Location $root
try {
  Invoke-Checked -Program 'node' -Arguments @('--test', '--test-concurrency=1', 'scripts/package-production.test.mjs', 'scripts/production-build.test.mjs')
  $frontend = Join-Path $root 'frontend'
  $package = Get-Content -LiteralPath (Join-Path $frontend 'package.json') -Raw | ConvertFrom-Json
  $expectedBun = $package.packageManager -replace '^bun@', ''
  if ($package.packageManager -notmatch '^bun@\d+\.\d+\.\d+$') { throw "frontend/package.json must pin Bun exactly; found '$($package.packageManager)'" }
  # A parent directory can declare another package manager. Resolve Bun only
  # inside this app, including the version probe, rather than inheriting it.
  Push-Location $frontend
  try {
    $actualBun = (& bun --version | Out-String).Trim()
    $bunCode = $LASTEXITCODE
  } finally { Pop-Location }
  if ($bunCode -ne 0 -or $actualBun -ne $expectedBun) {
    throw "Use Bun $expectedBun (package.json packageManager); found '$actualBun'."
  }
  $nodeVersion = (& node --version | Out-String).Trim()
  if ($LASTEXITCODE -ne 0 -or $nodeVersion -notmatch '^v24\.') { throw "Use Node 24; found '$nodeVersion'." }
  Push-Location $frontend
  try {
    Write-Host 'Building frontend with locked dependencies' -ForegroundColor Cyan
    $install = @('install', '--frozen-lockfile')
    if ($Offline) { $install += '--offline' }
    Invoke-Checked -Program 'bun' -Arguments $install
    Invoke-Checked -Program 'bun' -Arguments @('run', 'typecheck')
  } finally { Pop-Location }
  Invoke-Checked -Program 'node' -Arguments @('scripts/verify-production.mjs', '--scope', 'frontend-unit')
  $dist = '.verification/verify-package-' + [Guid]::NewGuid().ToString('N')
  $env:PHOENIX_FRONTEND_VERIFY_DIST = $dist
  Push-Location $frontend
  try { Invoke-Checked -Program 'bun' -Arguments @('run', 'build') } finally { Pop-Location }
  $profile = if ($Release) { 'release' } else { 'debug' }
  $cargo = @('build', '--locked', '-p', 'phoenix-cli', '--bin', 'phoenix', '-j', "$Jobs")
  if ($Release) { $cargo += '--release' }
  if ($Offline) { $cargo += '--offline' }
  Write-Host "Building the phoenix executable ($profile)" -ForegroundColor Cyan
  Invoke-Checked -Program 'cargo' -Arguments $cargo
  $binaryName = if ([System.Environment]::OSVersion.Platform -eq [System.PlatformID]::Win32NT) { 'phoenix.exe' } else { 'phoenix' }
  Invoke-Checked -Program (Join-Path $script:TargetDir "$profile/$binaryName") -Arguments @('--version')
  $arguments = @('scripts/package-production.mjs', '--profile', $profile, '--frontend-dist', $dist, '--bun-version', $actualBun)
  if ($OutputRoot) { $arguments += @('--output-root', $OutputRoot) }
  Invoke-Checked -Program 'node' -Arguments $arguments
} finally {
  $env:PHOENIX_FRONTEND_VERIFY_DIST = $previousDist
  Pop-Location
}
