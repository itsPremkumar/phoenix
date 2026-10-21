<#
.SYNOPSIS
    Run the Phoenix runtime and the operator UI together.

.DESCRIPTION
    Starts the Rust runtime (the API) and the Next.js operator UI that talks
    to it, and keeps them together: stopping this script stops both.

    The UI never addresses the runtime directly. Every `/api/*` request the
    browser makes is answered by the relay in
    `apps/frontend/src/app/api/[...path]/route.ts`, which forwards it to the
    runtime and translates the contracts that differ. The relay reads
    PHOENIX_API_URL, so the two are wired together by that one variable.

.PARAMETER PhoenixUrl
    The runtime's base address. The default matches phoenix.toml's listener.

.PARAMETER Port
    The port the UI listens on.

.PARAMETER SkipBuild
    Do not build the runtime; use the binary that is already there.

.EXAMPLE
    ./scripts/dev-web.ps1
#>
[CmdletBinding()]
param(
    [string]$PhoenixUrl = "http://127.0.0.1:8181",
    [int]$Port = 3000,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$frontend = Join-Path $repoRoot "apps/frontend"
$binary = Join-Path $repoRoot "target/debug/phoenix.exe"
if (-not (Test-Path $binary)) { $binary = Join-Path $repoRoot "target/debug/phoenix" }

function Write-Step([string]$message) {
    Write-Host "==> $message" -ForegroundColor Cyan
}

# ── The runtime ────────────────────────────────────────────────────────────
if (-not $SkipBuild) {
    Write-Step "Building the Phoenix runtime (this is the slow part the first time)"
    Push-Location $repoRoot
    try { cargo build -p phoenix-cli } finally { Pop-Location }
}

if (-not (Test-Path $binary)) {
    throw "The Phoenix binary is missing at $binary. Run without -SkipBuild."
}

$runtime = $null
try {
    Write-Step "Starting the Phoenix runtime"
    $runtime = Start-Process -FilePath $binary `
        -ArgumentList @("serve") `
        -WorkingDirectory $repoRoot `
        -PassThru `
        -RedirectStandardOutput (Join-Path $env:TEMP "phoenix-serve.out.log") `
        -RedirectStandardError (Join-Path $env:TEMP "phoenix-serve.err.log")

    # The runtime answers /api/health once it is listening. Waiting for the
    # answer is what makes the UI's first request land on a live server
    # instead of on a connection that is still being accepted.
    $ready = $false
    for ($attempt = 0; $attempt -lt 60; $attempt++) {
        Start-Sleep -Milliseconds 500
        if ($runtime.HasExited) { throw "The Phoenix runtime exited with code $($runtime.ExitCode). See $env:TEMP/phoenix-serve.err.log" }
        try {
            $health = Invoke-RestMethod -Uri "$PhoenixUrl/api/health" -TimeoutSec 2
            $ready = $true
            Write-Step "The runtime is live: $($health.status) $($health.version)"
            break
        } catch {
            # Not listening yet.
        }
    }
    if (-not $ready) { throw "The Phoenix runtime did not answer $PhoenixUrl/api/health in 30 seconds." }

    # ── The UI ─────────────────────────────────────────────────────────────
    Write-Step "Starting the operator UI on http://127.0.0.1:$Port"
    $env:PHOENIX_API_URL = $PhoenixUrl
    Push-Location $frontend
    try {
        node node_modules/next/dist/bin/next dev -p $Port
    } finally {
        Pop-Location
    }
}
finally {
    if ($runtime -and -not $runtime.HasExited) {
        Write-Step "Stopping the Phoenix runtime"
        $runtime.CloseMainWindow() | Out-Null
        if (-not $runtime.WaitForExit(5000)) { $runtime.Kill() }
    }
}
