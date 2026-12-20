<#
.SYNOPSIS
Run Phoenix containers on either Docker Desktop or Kiri, without uninstalling either.

.DESCRIPTION
Kiri is a drop-in replacement for the engine behind the `docker` CLI. The
Dockerfiles, Compose file and images do not change; only the CLI context does.
This script keeps Docker Desktop as the default and makes Kiri an opt-in option.

.EXAMPLE
./powershell/runtime/container-engine.ps1 status
./powershell/runtime/container-engine.ps1 use -Engine kiri
./powershell/runtime/container-engine.ps1 doctor -Engine kiri
./powershell/runtime/container-engine.ps1 build -Engine kiri
./powershell/runtime/container-engine.ps1 up -Engine kiri
./powershell/runtime/container-engine.ps1 down -Engine kiri
./powershell/runtime/container-engine.ps1 use -Engine docker
./powershell/runtime/container-engine.ps1 share -Auth '<passcode>'   # public link, password protected
./powershell/runtime/container-engine.ps1 share -Port <port> -NoAuth # another local port, open link
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('status', 'use', 'doctor', 'build', 'up', 'down', 'share')]
    [string]$Action,

    [ValidateSet('docker', 'kiri')]
    [string]$Engine = 'docker',

    [string]$ComposeFile = 'deploy/docker-compose.yml',
    [string]$Dockerfile = 'deploy/Dockerfile.production',
    [string]$Tag = 'phoenix:local',

    # share only. 0 means the Phoenix port from config/endpoints.json.
    # The credentials and the name come from the environment when not passed,
    # so nothing is hardcoded here.
    [int]$Port = 0,
    [string]$Auth = $env:PHOENIX_SHARE_AUTH,
    [switch]$NoAuth,
    [string]$Name = $env:PHOENIX_SHARE_NAME
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $Root 'powershell/shared/Phoenix.Config.ps1')
$ComposePath = Join-Path $Root $ComposeFile
$DockerfilePath = Join-Path $Root $Dockerfile

# Docker contexts present on this machine. Both are created by their installers.
# The names live here once; no action below repeats the literals.
$script:DockerContextName = 'desktop-linux'
$script:KiriContextName = 'kiri'
$Contexts = @{
    docker = $script:DockerContextName
    kiri   = $script:KiriContextName
}

function Get-EngineContext {
    param([string]$Name)
    return $Contexts[$Name]
}

function Assert-Context {
    param([string]$Context)
    $names = (docker context ls --format '{{.Name}}' 2>$null)
    if ($names -notcontains $Context) {
        throw "Docker context '$Context' is missing. Install $(if ($Context -eq 'kiri') { 'Kiri' } else { 'Docker Desktop' }) first."
    }
}

function Invoke-Check {
    param([string]$Context)
    $names = (docker context ls --format '{{.Name}}' 2>$null)
    if ($names -notcontains $Context) {
        Write-Host "  [missing] context '$Context'"
        return
    }
    try {
        $server = docker --context $Context version --format '{{.Server.Version}}' 2>&1
        if ($LASTEXITCODE -eq 0) {
            Write-Host "  [ready]   $Context -> $server"
        }
        else {
            Write-Host "  [stopped] $Context (engine not running)"
        }
    }
    catch {
        Write-Host "  [stopped] $Context"
    }
}

switch ($Action) {
    'status' {
        Write-Host 'Docker contexts:'
        Invoke-Check -Context $Contexts.docker
        Invoke-Check -Context $Contexts.kiri
        Write-Host ''
        Write-Host 'WSL distributions:'
        if (Get-Command wsl -ErrorAction SilentlyContinue) { wsl -l -v } else { Write-Host '  WSL not available on this OS' }
        Write-Host ''
        $routing = (kiri build-with 2>$null)
        if ($LASTEXITCODE -eq 0) { Write-Host "Builds: $routing" }
        Write-Host "Current default: $(docker context show)"
    }

    'use' {
        $context = Get-EngineContext -Name $Engine
        Assert-Context -Context $context
        docker context use $context
        if ($LASTEXITCODE -ne 0) { throw "Could not switch to '$context'." }
        docker version --format 'Server: {{.Server.Version}} on {{.Server.Os}}/{{.Server.Arch}}'
        Write-Host "Active engine: $Engine ($context). Switch back with -Engine docker."
    }

    'doctor' {
        $context = Get-EngineContext -Name $Engine
        Assert-Context -Context $context
        Write-Host "Smoke-testing $Engine ($context) with a short-lived container..."
        docker --context $context run --rm alpine echo "hello from $Engine"
        if ($LASTEXITCODE -ne 0) { throw "$Engine failed the smoke test." }
        Write-Host "OK: $Engine can pull and run a container."
    }

    'build' {
        $context = Get-EngineContext -Name $Engine
        Assert-Context -Context $context
        if ($Engine -eq 'kiri') {
            # Kiri's build routing is global: with `build-with docker` a
            # `docker --context kiri build` still runs on Docker Desktop's
            # builder. Warn instead of changing global state.
            $routing = (kiri build-with 2>$null)
            if ($LASTEXITCODE -eq 0 -and $routing -notmatch 'run on Kiri') {
                Write-Warning "kiri build-with is not set to kiri; docker build will use Docker Desktop's builder. Run: kiri build-with kiri"
            }
        }
        if (-not (Test-Path -LiteralPath $DockerfilePath)) { throw "Missing $DockerfilePath" }
        Push-Location $Root
        try {
            docker --context $context build --pull -f $Dockerfile -t $Tag --build-arg "BUN_VERSION=$script:BunVersion" --build-arg "RUST_VERSION=$script:RustVersion" --build-arg "PHOENIX_PORT=$script:PhoenixPort" .
            if ($LASTEXITCODE -ne 0) { throw "Image build failed on $Engine." }
        }
        finally { Pop-Location }
    }

    'up' {
        $context = Get-EngineContext -Name $Engine
        Assert-Context -Context $context
        if (-not (Test-Path -LiteralPath $ComposePath)) { throw "Missing $ComposePath" }
        if (-not $env:PHOENIX_API_KEY) {
            throw 'Set PHOENIX_API_KEY before starting Phoenix (the Compose file requires it).'
        }
        Push-Location $Root
        $previousBun = $env:BUN_VERSION; $previousRust = $env:RUST_VERSION; $previousPort = $env:PHOENIX_PORT
        $env:BUN_VERSION = $script:BunVersion; $env:RUST_VERSION = $script:RustVersion; $env:PHOENIX_PORT = [string]$script:PhoenixPort
        try {
            docker --context $context compose -f $ComposeFile up -d
            if ($LASTEXITCODE -ne 0) { throw "docker compose up failed on $Engine." }
            docker --context $context compose -f $ComposeFile ps
        }
        finally {
            $env:BUN_VERSION = $previousBun; $env:RUST_VERSION = $previousRust; $env:PHOENIX_PORT = $previousPort
            Pop-Location
        }
    }

    'down' {
        $context = Get-EngineContext -Name $Engine
        Assert-Context -Context $context
        if (-not (Test-Path -LiteralPath $ComposePath)) { throw "Missing $ComposePath" }
        Push-Location $Root
        try {
            docker --context $context compose -f $ComposeFile down
            if ($LASTEXITCODE -ne 0) { throw "docker compose down failed on $Engine." }
        }
        finally { Pop-Location }
    }

    'share' {
        # Optional only: no other action reaches this code. It shares an
        # already-running service; it never starts, stops or rebuilds one.
        $target = if ($Port -eq 0) { $script:PhoenixPort } else { $Port }
        if ($target -lt 1 -or $target -gt 65535) { throw "Port $target is outside 1..65535." }
        if ([string]::IsNullOrWhiteSpace($Auth) -and -not $NoAuth) {
            throw 'Refusing a public link without a password. Pass -Auth <passcode> (or user:pass), set PHOENIX_SHARE_AUTH, or pass -NoAuth to accept an open URL.'
        }
        if (-not (Get-Command kiri -CommandType Application)) {
            throw "The 'kiri' command is missing. Install Kiri first."
        }
        # Read-only probe: Kiri Share needs a signed-in Kiri Cloud account.
        $statusRaw = & kiri share status --json
        if ($LASTEXITCODE -ne 0) { throw 'kiri share status failed. Run: kiri share login' }
        $status = $statusRaw | ConvertFrom-Json
        if (-not $status.signed_in) {
            throw 'Kiri Share is not signed in. Run: kiri share login (GitHub device sign-in), then retry.'
        }
        $shareArgs = @('share', [string]$target)
        if (-not [string]::IsNullOrWhiteSpace($Name)) { $shareArgs += @('--name', $Name) }
        if (-not $NoAuth) { $shareArgs += @('--auth', $Auth) }
        Write-Host "Sharing http://$($script:PhoenixHost):$target through Kiri Share. Press Ctrl+C to stop."
        & kiri @shareArgs
        if ($LASTEXITCODE -ne 0) { throw "kiri share exited with code $LASTEXITCODE." }
    }
}
