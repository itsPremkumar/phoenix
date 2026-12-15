# Focused, locked Cargo build. Configure optional caching with Enable-Sccache.ps1.
param(
  [string]$Package = 'phoenix-cli',
  [string]$Binary = 'phoenix',
  [switch]$Release,
  [ValidateRange(1,1)][int]$Jobs = 1,
  [Alias('TargetDir')][string]$BuildTarget = '',
  [switch]$AllFeatures,
  [string[]]$ExtraArgs = @()
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
if ($ExtraArgs -match '^(-j|--jobs|--target-dir|--config)') {
    throw 'Use the shared target and serial job settings.'
}
$previousTarget = $env:CARGO_TARGET_DIR
Push-Location -LiteralPath $script:RepoRoot
try {
    $env:CARGO_TARGET_DIR = Resolve-PhoenixBuildTargetDir -Candidates @((Get-PhoenixCargoTarget -Override $BuildTarget))
    $arguments = @('build','--locked','-p',$Package,'--bin',$Binary,'-j',"$Jobs")
    if ($Release) { $arguments += '--release' }
    if ($AllFeatures) { $arguments += '--all-features' }
    Invoke-PhoenixDevBuild { & cargo @arguments @ExtraArgs }
    $code = $LASTEXITCODE
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    Pop-Location
}
exit $code
