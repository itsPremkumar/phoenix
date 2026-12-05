# Adaptive Phoenix build helper. Non-destructive: existing scripts keep their
# conservative `--offline -j 1` behavior; this is an opt-in faster path.
param(
  [string]$Package = 'phoenix-cli',
  [string]$Binary = 'phoenix',
  [switch]$Release,
  [int]$Jobs = 0,
  [string]$TargetDir = '',
  [switch]$AllFeatures,
  [string[]]$ExtraArgs = @()
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
Set-Location $root

function Get-RamGb {
  try {
    $os = Get-CimInstance Win32_OperatingSystem -ErrorAction Stop
    return [math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
  } catch { return 0 }
}

# One rustc job per ~2 GB RAM, capped by logical cores and a safe ceiling.
# Low-RAM machines still get at least one job, matching the legacy `-j 1`.
if ($Jobs -le 0) {
  $cores = 1
  if ($env:NUMBER_OF_PROCESSORS) { $cores = [int]$env:NUMBER_OF_PROCESSORS }
  $ram = Get-RamGb
  $byRam = if ($ram -gt 0) { [math]::Max(1, [math]::Floor($ram / 2)) } else { 1 }
  $Jobs = [math]::Max(1, [math]::Min($cores, [math]::Min(8, $byRam)))
}

# An explicit -TargetDir still wins; otherwise use the shared target directory
# (PHOENIX_TARGET_DIR, or its TEMP-based default) from powershell/shared/Phoenix.Config.ps1.
$env:CARGO_TARGET_DIR = if ($TargetDir) { $TargetDir } else { $script:TargetDir }

# Use sccache when installed; never require it.
$wrapper = Get-Command sccache -ErrorAction SilentlyContinue
if ($wrapper) {
  $env:RUSTC_WRAPPER = $wrapper.Source
  Write-Host "sccache: $($wrapper.Source)" -ForegroundColor Cyan
} else {
  Remove-Item Env:RUSTC_WRAPPER -ErrorAction SilentlyContinue
  Write-Host 'sccache: not installed (building without cache)' -ForegroundColor Gray
}

$args = @('build', '-p', $Package, '--bin', $Binary, '-j', "$Jobs")
if ($Release) { $args += '--release' }
if ($AllFeatures) { $args += '--all-features' }
$args += $ExtraArgs

Write-Host "cargo $($args -join ' ')" -ForegroundColor Cyan
Write-Host "target: $env:CARGO_TARGET_DIR" -ForegroundColor Gray
& cargo @args
exit $LASTEXITCODE
