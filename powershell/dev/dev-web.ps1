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
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Process.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Console.ps1')
$frontend = Join-Path $repoRoot 'frontend'
$oldApi = $env:PHOENIX_API_URL
$oldPort = $env:PHOENIX_PORT
$oldTarget = $env:CARGO_TARGET_DIR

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
if (-not $apiUri.IsAbsoluteUri -or $apiUri.Scheme -notin @('http','https') -or $apiUri.UserInfo) {
    throw 'PhoenixUrl must be an absolute HTTP(S) URL without credentials.'
}
$PhoenixUrl = $PhoenixUrl.TrimEnd('/')
$runtime = $null
try {
    if (-not $apiUri.IsLoopback -or (Test-PhoenixListener -Port $apiUri.Port)) {
        $health = Invoke-RestMethod -Uri "$PhoenixUrl/api/health" -TimeoutSec 2 -MaximumRedirection 0
        if (-not $health.status -or -not $health.version) { throw 'Unrecognized Phoenix health response.' }
    } else {
        $env:CARGO_TARGET_DIR = Resolve-PhoenixBuildTargetDir
        if (-not $SkipBuild) { Invoke-PhoenixDevBuild { Invoke-PhoenixCliBuild } }
        $binary = Join-Path $env:CARGO_TARGET_DIR 'debug/phoenix.exe'
        if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Missing $binary. Run without -SkipBuild." }
        $env:PHOENIX_PORT = "$($apiUri.Port)"
        Write-Step 'Starting the Phoenix runtime'
        $runtime = Start-Process -FilePath $binary `
            -ArgumentList @("serve") `
            -WorkingDirectory $repoRoot `
            -PassThru `
            -WindowStyle Hidden `
            -RedirectStandardOutput (Join-Path $env:TEMP "phoenix-serve.out.log") `
            -RedirectStandardError (Join-Path $env:TEMP "phoenix-serve.err.log")

        if (-not (Wait-PhoenixHealth -Url "$PhoenixUrl/api/health") -or $runtime.HasExited) {
            throw 'Phoenix failed to start. Check phoenix-serve.err.log in TEMP.'
        }
    }
    Write-Step "Starting the operator UI on http://$($script:PhoenixHost):$Port"
    $env:PHOENIX_API_URL = $PhoenixUrl
    Push-Location $frontend
    try {
        bun run vite --host $script:PhoenixHost --port $Port --strictPort
        if ($LASTEXITCODE -ne 0) { throw "Vite exited with code $LASTEXITCODE" }
    } finally {
        Pop-Location
    }
}
finally {
    $env:PHOENIX_API_URL = $oldApi
    $env:PHOENIX_PORT = $oldPort
    $env:CARGO_TARGET_DIR = $oldTarget
    if ($runtime -and -not $runtime.HasExited) {
        Write-Step "Stopping the Phoenix runtime"
        [void]$runtime.CloseMainWindow()
        if (-not $runtime.WaitForExit(5000)) { $runtime.Kill() }
    }
}
