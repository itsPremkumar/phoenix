<#
.SYNOPSIS
    Run the Phoenix runtime and the operator UI together.

.DESCRIPTION
    Starts the Rust runtime when needed and the Vite operator UI that talks
    to it. A healthy existing local runtime is reused and left running.

    Vite proxies `/api/*` requests to PHOENIX_API_URL, as configured in
    `frontend/vite.config.ts`.

.PARAMETER PhoenixUrl
    The runtime's base address. The default matches phoenix.toml's listener.

.PARAMETER Port
    The port the UI listens on.

.PARAMETER SkipBuild
    Do not build the runtime; use the binary that is already there.

.EXAMPLE
    ./powershell/dev/dev-web.ps1
#>
[CmdletBinding()]
param(
    [string]$PhoenixUrl = "",
    [int]$Port = 0,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
# Unspecified URLs and ports come from config/endpoints.json.
if ([string]::IsNullOrWhiteSpace($PhoenixUrl)) { $PhoenixUrl = Get-PhoenixUrl }
if ($Port -le 0) { $Port = $script:DevUiPort }
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$frontend = Join-Path $repoRoot "frontend"
$binary = Join-Path $repoRoot "target/debug/phoenix.exe"
if (-not (Test-Path $binary)) { $binary = Join-Path $repoRoot "target/debug/phoenix" }

if ($Port -lt 1 -or $Port -gt 65535) {
    throw "Port must be between 1 and 65535."
}
if (-not (Get-Command bun -ErrorAction SilentlyContinue)) {
    throw "Bun is required to run the frontend; install the version declared in frontend/package.json."
}
$actualBun = (& bun --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $actualBun -ne $script:BunVersion) {
    throw "Use Bun $script:BunVersion (config/versions.json); found '$actualBun'."
}
if (-not (Test-Path (Join-Path $frontend "node_modules/vite"))) {
    throw "Frontend dependencies are missing; run bun install in frontend first."
}

$apiUri = [Uri]$PhoenixUrl
$localHosts = @("localhost", $script:PhoenixHost, "::1")
$isLocalApi = $localHosts -contains $apiUri.Host
$apiPort = if ($apiUri.IsDefaultPort) { if ($apiUri.Scheme -eq "https") { 443 } else { 80 } } else { $apiUri.Port }

function Get-ListenerProcessId([int]$port) {
    $connection = Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($connection) { return [int]$connection.OwningProcess }
    return $null
}

function Write-Step([string]$message) {
    Write-Host "==> $message" -ForegroundColor Cyan
}

# ── The runtime ────────────────────────────────────────────────────────────
if (-not $SkipBuild) {
    Write-Step "Building the Phoenix runtime (this is the slow part the first time)"
    Push-Location $repoRoot
    try { cargo build -p phoenix-cli } finally { Pop-Location }
}

$runtime = $null
try {
    $ready = $false
    if ($isLocalApi -and (Get-ListenerProcessId $apiPort)) {
        try {
            $health = Invoke-RestMethod -Uri "$PhoenixUrl/api/health" -TimeoutSec 2
            $ready = $true
        } catch {
            throw "A process is listening on local API port $apiPort but did not return a healthy Phoenix response."
        }
    }

    if (-not $ready) {
        if (-not (Test-Path $binary)) {
            throw "The Phoenix binary is missing at $binary. Run without -SkipBuild."
        }
        Write-Step "Starting the Phoenix runtime"
        $runtime = Start-Process -FilePath $binary `
            -ArgumentList @("serve") `
            -WorkingDirectory $repoRoot `
            -PassThru `
            -WindowStyle Hidden `
            -RedirectStandardOutput (Join-Path $env:TEMP "phoenix-serve.out.log") `
            -RedirectStandardError (Join-Path $env:TEMP "phoenix-serve.err.log")

        # The runtime answers /api/health once it is listening. Waiting for the
        # answer is what makes the UI's first request land on a live server
        # instead of on a connection that is still being accepted.
        for ($attempt = 0; $attempt -lt 60; $attempt++) {
            Start-Sleep -Milliseconds 500
            if ($runtime.HasExited) { throw "The Phoenix runtime exited with code $($runtime.ExitCode). See $env:TEMP/phoenix-serve.err.log" }
            try {
                $health = Invoke-RestMethod -Uri "$PhoenixUrl/api/health" -TimeoutSec 2
                $ready = $true
                break
            } catch {
                # Not listening yet.
            }
        }
    }
    if (-not $ready) { throw "The Phoenix runtime did not answer $PhoenixUrl/api/health in 30 seconds." }
    Write-Step "The runtime is live: $($health.status) $($health.version)"

    # ── The UI ─────────────────────────────────────────────────────────────
    Write-Step "Starting the operator UI on http://$($script:PhoenixHost):$Port"
    $env:PHOENIX_API_URL = $PhoenixUrl
    Push-Location $frontend
    try {
        bun run vite --host $script:PhoenixHost --port $Port --strictPort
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
