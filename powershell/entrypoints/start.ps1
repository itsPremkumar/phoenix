<#
.SYNOPSIS
    Run the Phoenix backend RELEASE build with the repository's build settings.

.DESCRIPTION
    Builds with:

        cargo build --locked --release -p phoenix-cli --bin phoenix -j 1

    with two environment corrections:

      1. A short, space-free CARGO_TARGET_DIR from PHOENIX_TARGET_DIR (or a
         phoenix-target directory under TEMP). A checkout path that contains
         spaces can push rustc's command line past the Windows limit and fail
         with "filename or extension is too long (os error 206)".

      2. No sccache wrapper (it can overflow the Windows command line for this
         workspace). The env vars below neutralise it if a config re-enables it.

    The build is launched through WMI so it is NOT a child of this shell's
    process tree. A harness/session restart would otherwise kill it silently
    after 13-30 minutes with no error in the log. The real cargo process ends
    up parented by WmiPrvSE.exe -> cmd.exe -> rustup.exe -> cargo.exe.

.PARAMETER LogPrefix
    Prefix for the output logs. Default "build" -> .tmp\build.out.log and
    .tmp\build.err.log. Use a different prefix for each attempt to keep logs.

.PARAMETER NoBuild
    Skip building; only print the exact command and the log locations.

.EXAMPLE
    .\powershell\entrypoints\start.ps1
    .\powershell\entrypoints\start.ps1 -LogPrefix build13
    .\powershell\entrypoints\start.ps1 -NoBuild

.NOTES
    This is a BUILD-ONLY launcher. It does not install the binary or start the
    service. For the full setup use .\powershell\entrypoints\setup.ps1; for a Vite-like dev loop use
    .\powershell\entrypoints\dev-backend.ps1; to run the built server use the phoenix.exe under the
    configured CARGO_TARGET_DIR's release folder.
#>
[CmdletBinding()]
param(
    [ValidatePattern('^[a-zA-Z0-9_-]+$')][string]$LogPrefix = "build",
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'
# This script lives in powershell/entrypoints/, two levels below the repo root.
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Build.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Process.ps1')
$tmpDir = Join-Path $repoRoot ".tmp"
[void][System.IO.Directory]::CreateDirectory($tmpDir)

# The target directory is operator-controlled (PHOENIX_TARGET_DIR) and never a
# drive-root path baked into this script.
$targetDir = $script:TargetDir

$outLog = Join-Path $tmpDir "$LogPrefix.out.log"
$errLog = Join-Path $tmpDir "$LogPrefix.err.log"

# Neutralise sccache even if a config elsewhere re-enables it.
Disable-PhoenixSccache
$env:CARGO_TARGET_DIR = $targetDir

# The cargo invocation:
$inner = 'set "CARGO_TARGET_DIR={0}" && set "RUSTC_WRAPPER=" && set "CARGO_BUILD_RUSTC_WRAPPER=" && cargo build --locked --release -p phoenix-cli --bin phoenix -j 1 > "{1}" 2> "{2}"' -f `
    $targetDir, $outLog, $errLog
$launch = 'cmd.exe /c {0}' -f $inner

Write-Host "==> Exact command being launched:" -ForegroundColor Cyan
Write-Host "    cargo build --locked --release -p phoenix-cli --bin phoenix -j 1" -ForegroundColor Gray
Write-Host "    CARGO_TARGET_DIR = $targetDir" -ForegroundColor Gray
Write-Host "    stdout -> $outLog" -ForegroundColor Gray
Write-Host "    stderr -> $errLog" -ForegroundColor Gray

if ($NoBuild) {
    Write-Host "`n(NoBuild set - not launching.)" -ForegroundColor Yellow
    exit 0
}

# WMI launch: parent becomes WmiPrvSE.exe, outside the harness process tree.
$result = Start-DetachedViaWmi -CommandLine $launch -WorkingDirectory $repoRoot

if ($result.ReturnValue -ne 0) {
    throw "WMI process creation failed with return code $($result.ReturnValue)"
}

Write-Host "`n==> Build launched (WMI PID $($result.ProcessId))." -ForegroundColor Green
Write-Host "    Watch progress:  Get-Content '$errLog' -Tail 5" -ForegroundColor Cyan
Write-Host "    Count compiled:  (Select-String -Path '$errLog' -Pattern 'Compiling ').Count" -ForegroundColor Cyan
Write-Host "    Binary when done: $targetDir\release\phoenix.exe" -ForegroundColor Cyan
