# Plain-assertion tests for powershell/build/Enable-ParallelFrontend.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')

$scriptPath = Join-Path $root 'powershell/build/Enable-ParallelFrontend.ps1'


# Status mode is read-only and does not require nightly.
$hadRustflags = Test-Path Env:RUSTFLAGS
$previousRustflags = $env:RUSTFLAGS
$hadMarker = Test-Path Env:PHOENIX_PARALLEL_FRONTEND_THREADS
$previousMarker = $env:PHOENIX_PARALLEL_FRONTEND_THREADS
try {
    if (Test-Path Env:RUSTFLAGS) { Remove-Item Env:RUSTFLAGS }
    if (Test-Path Env:PHOENIX_PARALLEL_FRONTEND_THREADS) { Remove-Item Env:PHOENIX_PARALLEL_FRONTEND_THREADS }

    # Status should run without error when disabled.
    $null = & $scriptPath -Status
    Write-Host 'ok - status exits successfully when disabled'

    # Enable sets managed RUSTFLAGS for the current process only.
    . $scriptPath -Threads 4
    Assert-PhoenixEqual $env:PHOENIX_PARALLEL_FRONTEND_THREADS '4' 'enable sets managed marker'
    Assert-True ($env:RUSTFLAGS -match '--jobs-frontend=4') 'enable sets jobs-frontend flag'
    Assert-True ($env:RUSTFLAGS -match '-Zunstable-options') 'enable sets unstable options flag'

    # Disable removes managed flags.
    . $scriptPath -Disable
    Assert-False (Test-Path Env:PHOENIX_PARALLEL_FRONTEND_THREADS) 'disable clears managed marker'
    $rf = [string]$env:RUSTFLAGS
    Assert-False ($rf -match '--jobs-frontend=') 'disable removes jobs-frontend flag'
}
finally {
    if ($hadRustflags) { $env:RUSTFLAGS = $previousRustflags } elseif (Test-Path Env:RUSTFLAGS) { Remove-Item Env:RUSTFLAGS }
    if ($hadMarker) { $env:PHOENIX_PARALLEL_FRONTEND_THREADS = $previousMarker } elseif (Test-Path Env:PHOENIX_PARALLEL_FRONTEND_THREADS) { Remove-Item Env:PHOENIX_PARALLEL_FRONTEND_THREADS }
}

Write-Host 'Enable-ParallelFrontend tests passed'
