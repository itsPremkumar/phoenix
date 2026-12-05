# Plain-assertion tests for powershell/shared/Phoenix.Build.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Build.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}

# Job-count formula: floor((GB - 2) / 2.5) clamped to [1, 16], 0 RAM -> 1.
Assert-Equal (Get-SafeJobCount -RamBytesOverride 0) 1 "zero RAM falls back to 1"
Assert-Equal (Get-SafeJobCount -RamBytesOverride (4 * 1GB)) 1 "4 GB clamps to 1"
Assert-Equal (Get-SafeJobCount -RamBytesOverride (8 * 1GB)) 2 "8 GB gives 2"
Assert-Equal (Get-SafeJobCount -RamBytesOverride (64 * 1GB)) 16 "64 GB caps at 16"

# sccache neutralization empties both env vars.
$env:RUSTC_WRAPPER = 'sccache'
$env:CARGO_BUILD_RUSTC_WRAPPER = 'sccache'
Disable-PhoenixSccache
# Setting a PowerShell env var to "" removes it, so empty means null-or-empty here.
if (-not [string]::IsNullOrEmpty($env:RUSTC_WRAPPER)) { throw 'ASSERT FAIL [RUSTC_WRAPPER cleared]' }
Write-Host 'ok - RUSTC_WRAPPER cleared'
if (-not [string]::IsNullOrEmpty($env:CARGO_BUILD_RUSTC_WRAPPER)) { throw 'ASSERT FAIL [CARGO_BUILD_RUSTC_WRAPPER cleared]' }
Write-Host 'ok - CARGO_BUILD_RUSTC_WRAPPER cleared'

# Target-dir resolution skips candidates containing spaces and probes writability.
# The fixture must live on a space-free root: the profile TEMP path itself
# contains a space on this machine, which would invalidate every candidate.
$base = Join-Path $env:SystemDrive ("phoenix-ps-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$spaced = Join-Path $base 'with space'
$valid = Join-Path $base 'valid-target'
$null = New-Item -ItemType Directory -Force -Path $valid
try {
    $resolved = Resolve-PhoenixBuildTargetDir -Candidates @($spaced, $valid)
    Assert-Equal $resolved $valid "spaced candidate skipped, valid candidate returned"
    if (Test-Path (Join-Path $valid '.phoenix-write-probe')) { throw 'ASSERT FAIL [probe cleanup]: probe file left behind' }
    Write-Host 'ok - probe file cleaned up'
}
finally {
    Remove-Item -LiteralPath $base -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host 'Phoenix.Build tests passed'
