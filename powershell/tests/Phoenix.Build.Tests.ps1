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
# Exercise relative candidate probing inside an owned temporary directory.
$base = Join-Path ([IO.Path]::GetTempPath()) ("phoenix-ps-test-" + [guid]::NewGuid().ToString('N'))
$fixture = [IO.Directory]::CreateDirectory($base)
Push-Location -LiteralPath $fixture.FullName
try {
    $spaced = 'with space'
    $valid = 'valid-target'
    $resolved = Resolve-PhoenixBuildTargetDir -Candidates @($spaced, $valid)
    Assert-Equal $resolved $valid "spaced candidate skipped, valid candidate returned"
    Assert-Equal (Test-Path $spaced) $false 'skipped path was not created'
    Assert-Equal @(Get-ChildItem -LiteralPath $valid -Force).Count 0 'probe file cleaned up'
    $sentinel = Join-Path $valid '.phoenix-write-probe'
    Set-Content -LiteralPath $sentinel -Value 'operator'
    Assert-Equal (Resolve-PhoenixBuildTargetDir -Candidates @($valid)) $valid 'repeat probe'
    Assert-Equal (Get-Content -LiteralPath $sentinel) 'operator' 'preserves pre-existing file'
    $rejected = $false
    try { Get-PhoenixCargoTarget -Override $spaced } catch { $rejected = $_.Exception.Message -match 'space-free' }
    Assert-Equal $rejected $true 'explicit whitespace path rejected'
} finally {
    Pop-Location
    if ($fixture.Parent.FullName -ne (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName.TrimEnd('\','/')) {
        throw 'Unexpected fixture root'
    }
    Remove-Item -LiteralPath $fixture.FullName -Recurse -Force
}
Write-Host 'Phoenix.Build tests passed'
