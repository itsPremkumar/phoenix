<#
.SYNOPSIS
    Watch Rust backend files and automatically check, test, or restart `phoenix serve`.

.DESCRIPTION
    Provides a Vite-like watch loop for the Rust backend on Windows without
    requiring external tools. All modes share one debounced file watcher.

    Respects the repository's low-RAM Windows build settings (`--offline -j 1`,
    a short space-free target directory, and no rustc wrapper).

    This uses the DEV profile (target/debug/phoenix.exe), not release: no LTO,
    opt-level 0 for workspace crates, opt-level 1 for dependencies, incremental
    compilation on. The first run still compiles the dependency graph, but each
    later one-file change recompiles only that crate. Use `phoenix doctor` and
    `phoenix serve` from this binary during development; ship with --release.

    Modes:
      check  (default)  cargo check only - fastest feedback, no codegen/link
      test              cargo test for the selected crate
      serve             rebuild phoenix.exe, restart `serve` on the given port

.PARAMETER Mode
    `check` (default, fastest — skips codegen/linking), `test`, or `serve`
    (rebuilds `phoenix.exe` and restarts `phoenix serve` on the configured
    Phoenix port).

.PARAMETER Crate
    Cargo package to check/test (defaults to `phoenix-api`; `serve` always builds `phoenix-cli`).

.PARAMETER TestFilter
    Optional test name filter when `-Mode test` is selected.

.PARAMETER Port
    Backend port to restart when `-Mode serve` is selected (default: the Phoenix
    port from config/endpoints.json).

.PARAMETER DebounceMs
    Milliseconds to wait after the last file save before running (default: 600).

.EXAMPLE
    ./powershell/entrypoints/dev-backend.ps1
    ./powershell/entrypoints/dev-backend.ps1 -Mode test -Crate phoenix-api -TestFilter command_handlers
    ./powershell/entrypoints/dev-backend.ps1 -Mode serve
#>
[CmdletBinding()]
param(
    [ValidateSet("check", "test", "serve")]
    [string]$Mode = "check",
    [ValidatePattern("^[a-zA-Z0-9_][a-zA-Z0-9_-]*$")][string]$Crate = "phoenix-api",
    [ValidatePattern("^(?!-).*")][string]$TestFilter = "",
    [ValidateRange(0,65535)][int]$Port = 0,
    [ValidateRange(1,60000)][int]$DebounceMs = 600,
    [switch]$Once
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot '../shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Console.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Process.ps1')
if ($Once -and $Mode -eq 'serve') { throw '-Once supports check and test only.' }
$tmpDir = Join-Path $repoRoot ".tmp"
[void][System.IO.Directory]::CreateDirectory($tmpDir)

$env:TEMP = $tmpDir
$env:TMP = $tmpDir

# An unspecified port comes from the shared endpoint configuration.
if (-not $PSBoundParameters.ContainsKey('Port') -or $Port -le 0) {
    $Port = $script:PhoenixPort
}

# Cargo passes every --extern / -L path to rustc on one command line and Windows
# caps that at 32,767 characters; a target directory inside a checkout whose
# path has spaces can fail with "filename or extension is too long (os error
# 206)". Use the short, space-free directory supplied by PHOENIX_TARGET_DIR (or
# its TEMP-based default) so builds do not depend on the checkout location.
$env:CARGO_TARGET_DIR = Resolve-PhoenixBuildTargetDir
Write-Host "Dev target directory: $env:CARGO_TARGET_DIR" -ForegroundColor DarkGray

# sccache is deliberately not used: its own dep-info re-spawn overflows the
# Windows command line on the hub crates, and it dies under this machine's
# memory pressure, after which cargo recompiles locally anyway.
Disable-PhoenixSccache

# Write-DevStep (timestamped) comes from powershell/shared/Phoenix.Console.ps1;
# Stop-BackendOnPort comes from powershell/shared/Phoenix.Process.ps1.

$script:serveProc = $null

function Invoke-BackendCycle {
    Push-Location -LiteralPath $repoRoot
    try {
        if ($Mode -eq 'check') {
            & cargo check --locked -p $Crate --offline -j 1 --keep-going
            $script:cycleExit = $LASTEXITCODE
        } elseif ($Mode -eq 'test') {
            # Pass values as arguments, never interpolate user filters into executable code.
            $runner = Join-Path $repoRoot 'powershell/tests/Run-IsolatedDbTests.ps1'
            $testArgs = @('test','--locked','-p',$Crate,'--offline','-j','1')
            if ($TestFilter) { $testArgs += $TestFilter }
            $summary = @()
            & $runner -Command '& cargo @testArgs' | ForEach-Object {
                Write-Output $_
                if ("$_" -match '^test result: ok\. (\d+) passed;') { $summary += [int]$Matches[1] }
            }
            $script:cycleExit = $LASTEXITCODE
            if ($script:cycleExit -eq 0 -and ($summary | Measure-Object -Sum).Sum -lt 1) {
                throw "No passing tests found for $Crate. Check the test filter."
            }
        } else {
            Invoke-PhoenixCliBuild -Offline
            $exe = Join-Path $env:CARGO_TARGET_DIR 'debug/phoenix.exe'
            if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing $exe" }
            Stop-BackendOnPort -listenPort $Port -OwnedProcess $script:serveProc
            $env:PHOENIX_PORT = "$Port"
            $script:serveProc = Start-Process -FilePath $exe -ArgumentList 'serve' -WorkingDirectory $repoRoot -PassThru -WindowStyle Hidden
            if (-not (Wait-PhoenixHealth -Url (Get-PhoenixReadyUrl -Port $Port)) -or $script:serveProc.HasExited) {
                throw "Development server failed readiness on port $Port."
            }
            Write-DevStep "Ready on port $Port (PID $($script:serveProc.Id))"
            $script:cycleExit = 0
        }
        if ($script:cycleExit -ne 0) { Write-Warning "$Mode failed (exit $script:cycleExit)." }
    } finally { Pop-Location }
}

if ($Once) {
    Invoke-BackendCycle
    exit $script:cycleExit
}

# Queue events in the current session. Event action jobs have separate script scopes.
$watcher = [IO.FileSystemWatcher]::new((Join-Path $repoRoot 'crates'))
$watcher.IncludeSubdirectories = $true
$watcher.NotifyFilter = [IO.NotifyFilters]::LastWrite -bor [IO.NotifyFilters]::FileName
$subscriptions = @()
try {
    foreach ($kind in 'Changed','Created','Renamed','Deleted','Error') {
        $id = "Phoenix-$([guid]::NewGuid())-$kind"
        Register-ObjectEvent -InputObject $watcher -EventName $kind -SourceIdentifier $id
        $subscriptions += $id
    }
    $watcher.EnableRaisingEvents = $true
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $pending = $true
    Write-DevStep "Watching crates ($Mode). Press Ctrl+C to stop."
    while ($true) {
        foreach ($eventItem in @(Get-Event | Where-Object { $_.SourceIdentifier -in $subscriptions })) {
            Remove-Event -EventIdentifier $eventItem.EventIdentifier
            $change = $eventItem.SourceEventArgs
            if ($change -is [IO.ErrorEventArgs]) { throw $change.GetException() }
            if ($change.FullPath -match '\.(rs|toml)$' -or $change.OldFullPath -match '\.(rs|toml)$') {
                $pending = $true
                $timer.Restart()
            }
        }
        if ($pending -and $timer.ElapsedMilliseconds -ge $DebounceMs) {
            $pending = $false
            try { Invoke-BackendCycle } catch {
                Write-Warning "Cycle failed. $($_.Exception.Message) Waiting for a source change."
            }
        }
        Start-Sleep -Milliseconds 150
    }
} finally {
    $watcher.EnableRaisingEvents = $false
    foreach ($id in $subscriptions) { Unregister-Event -SourceIdentifier $id }
    $watcher.Dispose()
    if ($script:serveProc -and -not $script:serveProc.HasExited) {
        Stop-BackendOnPort -listenPort $Port -OwnedProcess $script:serveProc
    }
}
