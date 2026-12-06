<#
.SYNOPSIS
  Build, package and verify a production Phoenix install.

.DESCRIPTION
  The release pipeline, in order:

    1. checks for a clean tool environment: no sccache wrapper, no
       cranelift/non-LLVM codegen flags, the pinned Node/Bun/Rust toolchain and
       no CARGO_TARGET_DIR that packaging cannot see;
    2. builds phoenix-cli with the requested profile, one cargo job at a time
       (the only step that takes the shared build lock);
    3. builds the frontend into a fresh, receipted verification artifact;
    4. stages only runtime material with scripts/packaging/package-production.mjs;
    5. runs scripts/production-build.test.mjs when it is present;
    6. verifies the package manifest and prints the output tree summary.

  It never installs, migrates data, deploys, stops a process or starts a
  service. Run from the repository root.

.PARAMETER Profile
  Cargo profile to build and package: release (default) or debug.

.PARAMETER SkipFrontend
  Reuse an existing receipted frontend artifact instead of building one.
  Requires -FrontendDist.

.PARAMETER FrontendDist
  Value of PHOENIX_FRONTEND_VERIFY_DIST: a dedicated .verification/verify-*
  directory under frontend/. By default a fresh one is built.

.PARAMETER OutputRoot
  Package parent directory. Defaults to target/production.

.PARAMETER Offline
  Pass --offline to cargo (all dependencies already cached).

.PARAMETER Jobs
  Cargo compile jobs. Defaults to 1 to bound compilation memory.

.PARAMETER Release
  Compatibility switch for the previous interface; selects -Profile release.

.EXAMPLE
  ./powershell/build/build-production.ps1

.EXAMPLE
  ./powershell/build/build-production.ps1 -Profile debug -SkipFrontend -FrontendDist .verification/verify-package-abc123
#>
[CmdletBinding()]
param(
  [ValidateSet('release', 'debug')]
  [string]$Profile = 'release',
  [switch]$SkipFrontend,
  [string]$FrontendDist = '',
  [string]$OutputRoot = '',
  [switch]$Offline,
  [ValidateRange(1, 64)]
  [int]$Jobs = 1,
  [switch]$Release
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Console.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Build.ps1')

if ($Release) { $Profile = 'release' }

function Assert-Tool([string]$Name) {
  if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
    throw "Required tool '$Name' is not on PATH."
  }
}

function Get-ToolVersion([string]$Name, [string[]]$Arguments = @('--version')) {
  $output = (& $Name @Arguments | Out-String).Trim()
  if ($LASTEXITCODE -ne 0) {
    throw "$Name $($Arguments -join ' ') failed with exit code $LASTEXITCODE"
  }
  return $output
}

function Assert-Version([string]$Label, [string]$Actual, [string]$Expected, [switch]$Exact) {
  $actualMatch = [regex]::Match($Actual, '(\d+)\.(\d+)\.(\d+)')
  $expectedMatch = [regex]::Match($Expected, '(\d+)\.(\d+)\.(\d+)')
  if (-not $actualMatch.Success -or -not $expectedMatch.Success) {
    throw "Cannot read the $Label version from '$Actual' (expected $Expected)."
  }
  $same = $actualMatch.Groups[1].Value -eq $expectedMatch.Groups[1].Value
  if ($same -and -not $Exact) {
    $same = $actualMatch.Groups[2].Value -eq $expectedMatch.Groups[2].Value
  }
  if ($Exact -and $same) { $same = $actualMatch.Value -eq $expectedMatch.Value }
  if (-not $same) { throw "$Label $Actual is not the pinned $Expected." }
}

Push-Location $root
$previousDist = $env:PHOENIX_FRONTEND_VERIFY_DIST
try {
  if ($SkipFrontend -and -not $FrontendDist) {
    throw '-SkipFrontend needs -FrontendDist: an existing receipted .verification/verify-* frontend artifact.'
  }
  if (-not $SkipFrontend -and $FrontendDist) {
    throw 'Choose either a fresh frontend build or -FrontendDist, not both.'
  }
  Write-Step 'checking the tool environment'
  # The release artifact is built by the pinned LLVM toolchain, never by a
  # developer cache or an alternate codegen backend.
  Disable-PhoenixSccache
  if ($env:RUSTFLAGS -match 'cranelift|codegen-backend') {
    throw "RUSTFLAGS selects a non-LLVM codegen backend: $env:RUSTFLAGS"
  }
  # package-production.mjs reads target/<profile>/<binary>; a different target
  # directory would silently package a stale or missing binary.
  if ($env:CARGO_TARGET_DIR) {
    $configuredTarget = [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)
    $repoTarget = [System.IO.Path]::GetFullPath((Join-Path $root 'target'))
    if ($configuredTarget -ne $repoTarget) {
      throw "CARGO_TARGET_DIR is '$configuredTarget' but packaging reads '$repoTarget'. Unset it for a production build."
    }
  }
  foreach ($tool in @('cargo', 'rustc', 'node')) { Assert-Tool $tool }
  if (-not $SkipFrontend) { Assert-Tool 'bun' }
  $rustcVersion = Get-ToolVersion 'rustc'
  Assert-Version 'Rust' $rustcVersion $script:RustVersion
  Write-Info $rustcVersion
  $cargoVersion = Get-ToolVersion 'cargo'
  Write-Info $cargoVersion
  $nodeVersion = Get-ToolVersion 'node'
  Assert-Version 'Node' $nodeVersion $script:NodeVersion
  Write-Info "node $nodeVersion"
  if (-not $SkipFrontend) {
    $bunVersion = Get-ToolVersion 'bun'
    $packageManager = (Get-Content -LiteralPath (Join-Path $root 'frontend/package.json') -Raw | ConvertFrom-Json).packageManager
    $expectedBun = if ($packageManager -match '^bun@(.+)$') { $Matches[1] } else { $script:BunVersion }
    Assert-Version 'Bun' $bunVersion $expectedBun -Exact
    Write-Info "bun $bunVersion"
  }
  Write-Ok 'the tool environment is clean'

  Write-Step "building phoenix-cli ($Profile)"
  $cargoArguments = @('build', '-p', 'phoenix-cli')
  if ($Profile -eq 'release') { $cargoArguments += '--release' }
  $cargoArguments += @('--locked', '-j', "$Jobs")
  if ($Offline) { $cargoArguments += '--offline' }
  Write-Info "cargo $($cargoArguments -join ' ')"
  & cargo @cargoArguments
  if ($LASTEXITCODE -ne 0) {
    throw "cargo build failed with exit code $LASTEXITCODE; the production pipeline is aborted"
  }
  Write-Ok "the $Profile phoenix-cli build finished"

  if ($SkipFrontend) {
    $receipt = Join-Path $root "frontend/$FrontendDist/artifact.json"
    if (-not (Test-Path -LiteralPath $receipt -PathType Leaf)) {
      throw "No verified frontend artifact at $receipt; build one without -SkipFrontend first."
    }
    Write-Note "reusing the verified frontend artifact $FrontendDist"
  } else {
    $FrontendDist = '.verification/verify-package-' + [Guid]::NewGuid().ToString('N')
    $env:PHOENIX_FRONTEND_VERIFY_DIST = $FrontendDist
    Write-Step 'building the frontend'
    # vite.config.ts writes a receipted artifact to the dedicated directory;
    # an ordinary frontend/dist is never adopted by packaging.
    Write-Info "bun --cwd frontend run build -> frontend/$FrontendDist"
    & bun --cwd frontend run build
    if ($LASTEXITCODE -ne 0) {
      throw "the frontend build failed with exit code $LASTEXITCODE"
    }
  }

  Write-Step 'packaging runtime material'
  $packageArguments = @('scripts/packaging/package-production.mjs', '--profile', $Profile, '--frontend-dist', $FrontendDist)
  if ($OutputRoot) { $packageArguments += @('--output-root', $OutputRoot) }
  $packageOutput = (& node @packageArguments | Out-String).Trim()
  if ($LASTEXITCODE -ne 0) {
    throw "packaging failed with exit code $LASTEXITCODE"
  }
  $package = $packageOutput | ConvertFrom-Json
  if (-not $package.directory) {
    throw "packaging did not report an output directory: $packageOutput"
  }
  Write-Info "package: $($package.directory)"

  $sourceChecks = Join-Path $root 'scripts/packaging/production-build.test.mjs'
  if (Test-Path -LiteralPath $sourceChecks -PathType Leaf) {
    Write-Step 'running the packaging source checks'
    & node $sourceChecks
    if ($LASTEXITCODE -ne 0) {
      throw "scripts/packaging/production-build.test.mjs failed with exit code $LASTEXITCODE"
    }
  } else {
    Write-Note 'scripts/packaging/production-build.test.mjs is absent; skipping the source checks'
  }

  Write-Step 'verifying the package manifest'
  & node scripts/packaging/package-production.mjs --verify $package.directory
  if ($LASTEXITCODE -ne 0) {
    throw "package verification failed with exit code $LASTEXITCODE"
  }

  Write-Step 'package tree'
  $files = @(Get-ChildItem -LiteralPath $package.directory -Recurse -File | Sort-Object FullName)
  $totalBytes = ($files | Measure-Object -Property Length -Sum).Sum
  foreach ($file in $files) {
    $relative = $file.FullName.Substring($package.directory.Length).TrimStart('\', '/').Replace('\', '/')
    Write-Info ('{0,10:N0}  {1}' -f $file.Length, $relative)
  }
  Write-Ok ('{0} files, {1:N1} MB staged at {2}' -f $files.Count, ($totalBytes / 1MB), $package.directory)
}
finally {
  $env:PHOENIX_FRONTEND_VERIFY_DIST = $previousDist
  Pop-Location
}
