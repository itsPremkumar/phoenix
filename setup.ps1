#!/usr/bin/env pwsh
<#
.SYNOPSIS
  One-command local PC setup for Phoenix (frontend + backend + embedded SurrealDB).
.DESCRIPTION
  Sets up Phoenix from source on Windows with zero external database installation:
    1. Verifies Rust (cargo), Node.js, and pnpm
    2. Copies .env.example, phoenix.toml.example, and llm.example.yaml if missing
    3. Installs and builds the frontend (frontend/dist)
    4. Builds and installs phoenix-cli with --features embedded-db
    5. Runs `phoenix doctor` and optionally launches Phoenix on http://127.0.0.1:8181
#>
[CmdletBinding()]
param(
    [switch]$NoLaunch,
    [switch]$SkipFrontend
)

$ErrorActionPreference = 'Stop'
$RepoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $RepoRoot

function Write-Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Require-Tool($name, $hint) {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) {
        Write-Host "Missing required tool '$name'. $hint" -ForegroundColor Red
        exit 1
    }
}

Write-Step "Checking prerequisites"
Require-Tool "cargo" "Install Rust via: winget install Rustlang.Rustup"
if (-not $SkipFrontend) {
    Require-Tool "node" "Install Node.js 24+ via: winget install OpenJS.NodeJS.LTS"
    if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
        if (Get-Command corepack -ErrorAction SilentlyContinue) {
            Write-Host "Enabling pnpm via corepack..."
            corepack enable pnpm
        } else {
            Require-Tool "pnpm" "Install pnpm via: npm install -g pnpm"
        }
    }
}

Write-Step "Bootstrapping local configuration files"
$configs = @(
    @{ Example = ".env.example"; Target = ".env" },
    @{ Example = "phoenix.toml.example"; Target = "phoenix.toml" },
    @{ Example = "llm.example.yaml"; Target = "llm.yaml" }
)
foreach ($c in $configs) {
    if (-not (Test-Path $c.Target)) {
        Copy-Item $c.Example $c.Target
        Write-Host "Created $($c.Target) from $($c.Example)" -ForegroundColor Green
    } else {
        Write-Host "Keeping existing $($c.Target)" -ForegroundColor DarkGray
    }
}

if (-not $SkipFrontend) {
    Write-Step "Installing and building frontend (frontend/dist)"
    pnpm --dir frontend install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { throw "pnpm install failed with exit code $LASTEXITCODE" }
    pnpm --dir frontend build
    if ($LASTEXITCODE -ne 0) { throw "pnpm build failed with exit code $LASTEXITCODE" }
}

Write-Step "Building & installing Phoenix backend (embedded SurrealDB)"
$tmpDir = Join-Path $RepoRoot ".tmp"
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
$env:TEMP = $tmpDir
$env:TMP = $tmpDir
$env:CARGO_TARGET_DIR = Join-Path $RepoRoot "target"

cargo install --path crates/hosts/phoenix-cli --features embedded-db --locked --force
if ($LASTEXITCODE -ne 0) { throw "cargo install failed with exit code $LASTEXITCODE" }

Write-Step "Running health check (phoenix doctor)"
& phoenix doctor

Write-Host "`nPhoenix is installed!" -ForegroundColor Green

if (-not $NoLaunch) {
    Write-Step "Installing & starting always-on self-healing service + tray icon"
    & phoenix service install --with-tray
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "phoenix service install --with-tray exited with code $LASTEXITCODE; falling back to 'phoenix tray' + foreground start."
        & phoenix tray --install
    }

    Write-Step "Waiting for backend & SurrealDB at http://127.0.0.1:8181/api/health"
    $ready = $false
    for ($i = 0; $i -lt 30; $i++) {
        try {
            $resp = Invoke-WebRequest -Uri "http://127.0.0.1:8181/api/health" -UseBasicParsing -TimeoutSec 2
            if ($resp.StatusCode -eq 200) {
                $ready = $true
                break
            }
        } catch {
            Start-Sleep -Seconds 1
        }
    }

    if ($ready) {
        Write-Host "Phoenix is running (always-on + tray icon active)!" -ForegroundColor Green
        Start-Process "http://127.0.0.1:8181"
    } else {
        Write-Warning "Server did not answer within 30s; check 'phoenix service status' or 'phoenix service logs'."
    }
} else {
    Write-Host "  - Always-on + Tray: phoenix service install --with-tray"
    Write-Host "  - Web UI:           http://127.0.0.1:8181"
    Write-Host "  - CLI TUI:          phoenix tui"
}
