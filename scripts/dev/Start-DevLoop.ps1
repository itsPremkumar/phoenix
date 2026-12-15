<#
.SYNOPSIS
    One-command Phoenix development loop: Vite UI plus a Rust backend watcher.

.DESCRIPTION
    Composes the two existing development entry points instead of duplicating
    them:

      powershell/entrypoints/dev-backend.ps1   Rust watcher (check/test/serve)
      powershell/dev/dev-web.ps1               Vite dev server on the dev_ui port

    The backend watcher starts first in the background; the Vite server then
    runs in the foreground. Ctrl+C stops both, and the finally block stops any
    child that is still running.

    Ports and URLs are never hardcoded here: they come from
    config/endpoints.json through powershell/shared/Phoenix.Config.ps1 (the
    PHOENIX_* environment overrides the Rust resolver honours apply too).

    Cargo output goes to the target directory selected by CARGO_TARGET_DIR or
    PHOENIX_TARGET_DIR (see powershell/README.md); export it before running
    this script to reuse the warm build.

.PARAMETER BackendMode
    check (default, fastest feedback), test, or serve (rebuild `phoenix.exe`
    and restart `phoenix serve` on the configured Phoenix port).

.PARAMETER Crate
    Cargo package the backend watcher checks or tests (default phoenix-api).

.PARAMETER TestFilter
    Optional test-name filter for -BackendMode test.

.PARAMETER SkipFrontend
    Start only the backend watcher.

.PARAMETER SkipBackend
    Start only the Vite dev server.

.EXAMPLE
    ./scripts/dev/Start-DevLoop.ps1

.EXAMPLE
    ./scripts/dev/Start-DevLoop.ps1 -BackendMode serve
#>
[CmdletBinding()]
param(
    [ValidateSet('check', 'test', 'serve')][string]$BackendMode = 'check',
    [ValidatePattern('^[a-zA-Z0-9_][a-zA-Z0-9_-]*$')][string]$Crate = 'phoenix-api',
    [ValidatePattern('^(?!-).*')][string]$TestFilter = '',
    [switch]$SkipFrontend,
    [switch]$SkipBackend
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Process.ps1')
. (Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Console.ps1')

if ($SkipFrontend -and $SkipBackend) { throw 'Nothing to run: both -SkipFrontend and -SkipBackend were given.' }

$backendScript = Join-Path $script:RepoRoot 'powershell/entrypoints/dev-backend.ps1'
$webScript = Join-Path $script:RepoRoot 'powershell/dev/dev-web.ps1'
if (-not $SkipBackend -and -not (Test-Path -LiteralPath $backendScript -PathType Leaf)) { throw "Missing backend watcher: $backendScript" }
if (-not $SkipFrontend -and -not (Test-Path -LiteralPath $webScript -PathType Leaf)) { throw "Missing web dev script: $webScript" }

# Preflight every known failure before starting a Cargo watcher, so a typo or
# busy port cannot waste a long initial build.
if (-not $SkipFrontend) {
    if (-not (Test-Path -LiteralPath (Join-Path $script:RepoRoot 'frontend/node_modules/vite'))) {
        throw 'Frontend dependencies are missing; run `bun install` in frontend first (dev-web.ps1 enforces the same check).'
    }
    if (Test-PhoenixListener -Port $script:DevUiPort) {
        throw "Port $($script:DevUiPort) (dev_ui) is already in use. Stop the other Vite server or set PHOENIX_DEV_UI_PORT."
    }
}
if (-not $SkipBackend -and $BackendMode -eq 'serve' -and (Test-PhoenixListener -Port $script:PhoenixPort)) {
    throw "Port $($script:PhoenixPort) (phoenix) is already in use. Stop the running service or use -BackendMode check."
}

Write-Step 'Phoenix development loop'
Write-Info "UI       $(Get-DevUiUrl)"
Write-Info "API      $(Get-PhoenixUrl)"
Write-Info "Health   $(Get-PhoenixHealthUrl)"
Write-Info "Surreal  $(Get-SurrealUrl)"
if (-not $SkipBackend -and $BackendMode -eq 'serve' -and -not (Test-PhoenixListener -Port $script:SurrealPort)) {
    Write-Note "SurrealDB is not listening on $($script:SurrealPort); `phoenix serve` stays unhealthy until it is started."
}

# The backend watcher owns a `phoenix serve` child in serve mode. Vite must not
# start (or proxy to) a second runtime, so wait until the watcher's server
# answers before launching the UI.
function Get-BackendExitDetail {
    param([Parameter(Mandatory)][System.Diagnostics.Process]$Process)
    # Windows PowerShell 5.1 leaves ExitCode empty for Start-Process -PassThru
    # without -Wait; report it only when the runtime exposes it.
    if ($null -ne $Process.ExitCode) { return " (exit $($Process.ExitCode))" }
    return ''
}

function Wait-DevBackendReady {
    param([Parameter(Mandatory)][System.Diagnostics.Process]$Process, [int]$Attempts = 900)
    for ($i = 0; $i -lt $Attempts; $i++) {
        if ($Process.HasExited) { throw "Backend watcher exited before the dev server became ready$(Get-BackendExitDetail -Process $Process)." }
        if (Wait-PhoenixHealth -Url (Get-PhoenixReadyUrl) -Attempts 1) { return }
        Start-Sleep -Seconds 1
    }
    throw 'Timed out waiting for the dev server. Run the backend watcher alone to read its output.'
}

$engine = (Get-Process -Id $PID).Path
$backend = $null
try {
    if (-not $SkipBackend) {
        # Quote the script path: the checkout path may contain spaces.
        $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$backendScript`"", '-Mode', $BackendMode, '-Crate', $Crate)
        # Start-Process joins the array without quoting, so every value that
        # may contain spaces is quoted here (a Rust test name can).
        if ($TestFilter) { $arguments += @('-TestFilter', "`"$TestFilter`"") }
        Write-Step "Starting backend watcher ($BackendMode on $Crate)"
        $backend = Start-Process -FilePath $engine -ArgumentList $arguments -WorkingDirectory $script:RepoRoot -NoNewWindow -PassThru
        Start-Sleep -Seconds 1
        if ($backend.HasExited) { throw "Backend watcher exited immediately$(Get-BackendExitDetail -Process $backend); see its output above." }
        if ($BackendMode -eq 'serve' -and -not $SkipFrontend) { Wait-DevBackendReady -Process $backend }
    }
    if (-not $SkipFrontend) {
        Write-Step 'Starting Vite dev server (foreground; Ctrl+C stops the loop)'
        & $webScript
    } else {
        Write-Step 'Backend watcher running (Ctrl+C stops it)'
        while (-not $backend.HasExited) { Start-Sleep -Seconds 1 }
        if ($null -ne $backend.ExitCode -and $backend.ExitCode -ne 0) { throw "Backend watcher exited with code $($backend.ExitCode)." }
    }
} finally {
    if ($backend -and -not $backend.HasExited) {
        Write-Step 'Stopping backend watcher'
        try {
            Stop-Process -Id $backend.Id -Force
            [void]$backend.WaitForExit(5000)
        } catch {
            Write-Note "Could not stop the backend watcher: $($_.Exception.Message)"
        }
    }
    # Report rather than hide a serve child that outlived a force-stopped
    # watcher (a graceful Ctrl+C lets the watcher stop it in its own finally).
    if (-not $SkipBackend -and $BackendMode -eq 'serve' -and (Test-PhoenixListener -Port $script:PhoenixPort)) {
        Write-Note "Port $($script:PhoenixPort) is still in use; stop the remaining process explicitly."
    }
}
