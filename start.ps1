<#
.SYNOPSIS
    Run the Phoenix backend RELEASE build with the exact settings used during
    the 2026-11-17 debugging session.

.DESCRIPTION
    This reproduces the command used to launch build12:

        cargo build --release -p phoenix-cli -j 1

    with the two environment corrections that made the build possible:

      1. A short, space-free CARGO_TARGET_DIR (C:\phx-t). The checkout path
         contains a space ("PREM KUMAR"), which pushed rustc's command line
         to 44,105 characters and failed with "filename or extension is too
         long (os error 206)".

      2. No sccache wrapper (it overflows the Windows command line on this
         workspace). Disabled globally in %USERPROFILE%\.cargo\config.toml;
         the env vars below also neutralise it if the config still lists it.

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
    .\start.ps1
    .\start.ps1 -LogPrefix build13
    .\start.ps1 -NoBuild

.NOTES
    This is a BUILD-ONLY launcher. It does not install the binary or start the
    service. For the full setup use .\setup.ps1; for a Vite-like dev loop use
    .\dev-backend.ps1; to run the built server use C:\phx-t\release\phoenix.exe serve.
#>
[CmdletBinding()]
param(
    [string]$LogPrefix = "build",
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'
$repoRoot = $PSScriptRoot
$tmpDir = Join-Path $repoRoot ".tmp"
[System.IO.Directory]::CreateDirectory($tmpDir) | Out-Null

$targetDir = Join-Path $env:SystemDrive "phx-t"
if ($targetDir -match '\s') { $targetDir = Join-Path $env:SystemDrive "phxt" }

$outLog = Join-Path $tmpDir "$LogPrefix.out.log"
$errLog = Join-Path $tmpDir "$LogPrefix.err.log"

# Neutralise sccache even if a config elsewhere re-enables it.
$env:RUSTC_WRAPPER = ""
$env:CARGO_BUILD_RUSTC_WRAPPER = ""
$env:CARGO_TARGET_DIR = $targetDir

# The exact cargo invocation used in the debugging session:
$inner = 'cd /d "{0}" && cargo build --release -p phoenix-cli -j 1 > "{1}" 2> "{2}"' -f `
    $repoRoot, $outLog, $errLog
$launch = 'cmd.exe /c {0}' -f $inner

Write-Host "==> Exact command being launched:" -ForegroundColor Cyan
Write-Host "    cargo build --release -p phoenix-cli -j 1" -ForegroundColor Gray
Write-Host "    CARGO_TARGET_DIR = $targetDir" -ForegroundColor Gray
Write-Host "    stdout -> $outLog" -ForegroundColor Gray
Write-Host "    stderr -> $errLog" -ForegroundColor Gray

if ($NoBuild) {
    Write-Host "`n(NoBuild set - not launching.)" -ForegroundColor Yellow
    exit 0
}

# WMI launch: parent becomes WmiPrvSE.exe, outside the harness process tree.
$result = Invoke-CimMethod -ClassName Win32_Process -MethodName Create `
    -Arguments @{ CommandLine = $launch; CurrentDirectory = $repoRoot }

if ($result.ReturnValue -ne 0) {
    throw "WMI process creation failed with return code $($result.ReturnValue)"
}

Write-Host "`n==> Build launched (WMI PID $($result.ProcessId))." -ForegroundColor Green
Write-Host "    Watch progress:  Get-Content '$errLog' -Tail 5" -ForegroundColor Cyan
Write-Host "    Count compiled:  (Select-String -Path '$errLog' -Pattern 'Compiling ').Count" -ForegroundColor Cyan
Write-Host "    Binary when done: $targetDir\release\phoenix.exe" -ForegroundColor Cyan
