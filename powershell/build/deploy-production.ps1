<#
.SYNOPSIS
    Deploy the freshly built Phoenix into the running production service.

.DESCRIPTION
    The production Phoenix is not the repository binary: the scheduled task
    `com.phoenix.agent` runs

        "%APPDATA%\phoenix\bin\phoenix.exe" service run

    with the repository's `phoenix.toml` as its configuration and the
    repository as its working directory. So "running the new build" means
    replacing that installed binary and restarting the task.

    The steps are:

      1. stop the `com.phoenix.agent` scheduled task, which owns the server
      2. back up the installed binary (timestamped, so a rollback is one copy)
      3. install the newly built `target\debug\phoenix.exe`
      4. check the frontend bundle (the repository copy is the only one served)
      5. start the task again
      6. wait for `/api/health`, `/api/ready` and `/api/live` to answer

.EXAMPLE
    ./powershell/build/deploy-production.ps1
#>
[CmdletBinding()]
param(
    [string]$BaseUrl = '',
    [string]$TaskName = 'com.phoenix.agent',
    [int]$TimeoutSeconds = 180
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
if ([string]::IsNullOrWhiteSpace($BaseUrl)) { $BaseUrl = Get-PhoenixUrl }
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$built = Join-Path $repoRoot 'target\debug\phoenix.exe'
$installRoot = Join-Path $env:APPDATA 'phoenix'
$installed = Join-Path $installRoot 'bin\phoenix.exe'

function Write-Step([string]$message) { Write-Host "==> $message" -ForegroundColor Cyan }
function Write-Ok([string]$message) { Write-Host "    OK  $message" -ForegroundColor Green }
function Write-Bad([string]$message) { Write-Host "    FAIL $message" -ForegroundColor Red }
$failed = $false

if (-not (Test-Path $built)) {
    Write-Bad "the build is missing: $built"
    exit 1
}

Write-Step "stopping the scheduled task $TaskName"
$task = Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
if ($task) {
    # The old service must be stopped before its binary is replaced: a failure
    # here is a deployment failure, not something to ignore.
    Stop-ScheduledTask -TaskName $TaskName -ErrorAction Stop
    # Give the supervisor a moment to release the port and the store lock.
    for ($i = 0; $i -lt 30; $i++) {
        Start-Sleep -Seconds 1
        if (-not (Get-NetTCPConnection -State Listen -LocalPort $script:PhoenixPort -ErrorAction SilentlyContinue)) { break }
    }
    Write-Ok 'the task is stopped'
} else {
    Write-Ok 'the task does not exist; nothing to stop'
}

Write-Step 'installing the new binary'
New-Item -ItemType Directory -Force -Path (Split-Path $installed) | Out-Null
if (Test-Path $installed) {
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $backup = "$installed.$stamp.bak"
    Copy-Item $installed $backup -Force
    Write-Ok "the previous binary is backed up at $(Split-Path $backup -Leaf)"
}
Copy-Item $built $installed -Force
$size = [math]::Round((Get-Item $installed).Length / 1MB, 1)
Write-Ok "installed $installed ($size MB)"

Write-Step 'checking the frontend bundle'
# Single source: the server resolves `frontend/dist` relative to its working
# directory, and the com.phoenix.agent task runs with the repository as its
# working directory. The second copy under %APPDATA%\phoenix\frontend\dist was
# retired (DUP-33); do not recreate it. If the service ever moves off the
# repository working directory, set PHOENIX_FRONTEND_DIR to one location
# instead of maintaining two trees.
$dist = Join-Path $repoRoot 'frontend\dist'
if (Test-Path (Join-Path $dist 'index.html')) {
    Write-Ok "the served frontend is the repository bundle at $dist"
} else {
    Write-Bad 'frontend/dist has no index.html; the served UI would be stale'
    $failed = $true
}
$legacyFrontend = Join-Path $installRoot 'frontend\dist'
if (Test-Path $legacyFrontend) {
    Write-Bad "a second frontend copy exists at $legacyFrontend; only the repository bundle is served - retire it"
    $failed = $true
}

Write-Step "starting the scheduled task $TaskName"
Start-ScheduledTask -TaskName $TaskName -ErrorAction Stop
Write-Ok 'the task is starting'

Write-Step 'waiting for the service to answer'
$endpoints = @('/api/health', '/api/ready', '/api/live')
$deadline = (Get-Date).AddSeconds($TimeoutSeconds)
$healthy = $false
while ((Get-Date) -lt $deadline) {
    Start-Sleep -Seconds 3
    try {
        $r = Invoke-WebRequest -Uri "$BaseUrl/api/health" -TimeoutSec 5 -UseBasicParsing
        if ($r.StatusCode -eq 200) { $healthy = $true; break }
    } catch { }
}
if (-not $healthy) {
    Write-Bad "the service did not become healthy within $TimeoutSeconds s"
    Get-Content (Join-Path $installRoot 'logs') -ErrorAction SilentlyContinue | Select-Object -Last 5
    exit 1
}
Write-Ok 'the service is healthy'

foreach ($e in $endpoints) {
    try {
        $r = Invoke-WebRequest -Uri "$BaseUrl$e" -TimeoutSec 20 -UseBasicParsing
        Write-Ok "$e -> HTTP $($r.StatusCode) $($r.Content)"
    } catch {
        $code = 0
        if ($_.Exception.PSObject.Properties.Name -contains 'Response' -and $_.Exception.Response) {
            $code = [int]$_.Exception.Response.StatusCode
        }
        Write-Bad "$e -> HTTP $code"
        $failed = $true
    }
}

$task = Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
Write-Step "the task state is $($task.State)"
if ($failed) { exit 1 }
exit 0
