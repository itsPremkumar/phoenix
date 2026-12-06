# Plain-assertion tests for powershell/build/Enable-RustOptimization.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/build/Enable-RustOptimization.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}

function Assert-Contains($Haystack, $Needle, $Label) {
    # Literal substring: -like would treat [profile.dev] as a wildcard class.
    if (-not ([string]$Haystack).Contains([string]$Needle)) { throw "ASSERT FAIL [$Label]: '$Needle' not found in output" }
    Write-Host "ok - $Label"
}

# The tool table names every tool the optimization plan adopts, each with a
# purpose and an install command when absent.
$toolOutput = Show-RustOptimizationTools | Out-String
$expectedTools = @(
    'cargo-nextest', 'sccache', 'cargo-machete', 'cargo-udeps', 'cargo-bloat',
    'cargo-llvm-lines', 'cargo-deny', 'cargo-audit', 'flamegraph', 'samply',
    'cargo-criterion', 'tokio-console'
)
foreach ($name in $expectedTools) {
    Assert-Contains $toolOutput $name "tools table lists $name"
}
Assert-Contains $toolOutput 'Purpose' 'tools table has a Purpose column'
Assert-Contains $toolOutput 'Status' 'tools table has a Status column'

# Profile check is read-only and distinguishes present from absent settings.
$fixture = Join-Path $env:TEMP ("phoenix-rustopt-" + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.toml')
try {
    Set-Content -LiteralPath $fixture -Value @"
[profile.dev]
debug = 0

[profile.test]
debug = 0
"@
    $configured = Show-RustOptimizationProfile -ConfigPath $fixture | Out-String
    Assert-Contains $configured '[profile.dev] debug = 0' 'profile output names the recommended setting'
    Assert-Contains $configured 'present' 'profile marks configured settings present'
    Assert-Contains $configured 'absent' 'profile marks missing settings absent'

    $before = Get-Content -Raw -LiteralPath $fixture
    $null = Show-RustOptimizationProfile -ConfigPath $fixture
    Assert-Equal (Get-Content -Raw -LiteralPath $fixture) $before 'profile check does not modify the TOML file'
}
finally {
    Remove-Item -LiteralPath $fixture -Force -ErrorAction SilentlyContinue
}

# Without -Cache, Enable-RustOptimization must not touch RUSTC_WRAPPER.
$hadWrapper = Test-Path Env:RUSTC_WRAPPER
$previousWrapper = $env:RUSTC_WRAPPER
try {
    $env:RUSTC_WRAPPER = 'phoenix-test-sentinel'
    $null = Enable-RustOptimization 6>$null
    Assert-Equal $env:RUSTC_WRAPPER 'phoenix-test-sentinel' 'RUSTC_WRAPPER unchanged without -Cache'
}
finally {
    if ($hadWrapper) { $env:RUSTC_WRAPPER = $previousWrapper }
    else { Remove-Item Env:RUSTC_WRAPPER -ErrorAction SilentlyContinue }
}

Write-Host 'Enable-RustOptimization tests passed'
