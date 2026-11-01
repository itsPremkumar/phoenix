<#
.SYNOPSIS
  Build Phoenix for production: Vite frontend + Rust runtime (single binary).

.DESCRIPTION
  1. Builds the Vite frontend into apps/frontend/dist.
  2. Builds the Rust workspace (phoenix-api + phoenix-cli + ...).
  3. The resulting binary serves the UI from apps/frontend/dist (or
     PHOENIX_FRONTEND_DIR) on the same origin as /api.

  Run from the repository root.
#>
param(
  [switch]$Release,
  [string]$FrontendDir = "apps/frontend/dist"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

Write-Host "==> Building Vite frontend" -ForegroundColor Cyan
Push-Location "$root/apps/frontend"
if (-not (Test-Path node_modules)) { npx pnpm install }
npx pnpm build:vite
Pop-Location

if (-not (Test-Path "$root/$FrontendDir/index.html")) {
  throw "Frontend build did not produce $FrontendDir/index.html"
}

$profile = if ($Release) { "release" } else { "dev" }
$flag = if ($Release) { "--release" } else { "" }
Write-Host "==> Building Rust ($profile)" -ForegroundColor Cyan
if ($Release) {
  cargo build --release
} else {
  cargo build
}

Write-Host "==> Done. Binary: target/$profile/phoenix-cli (or phoenix-api host)" -ForegroundColor Green
Write-Host "    Serve UI from: $FrontendDir (set PHOENIX_FRONTEND_DIR to override)"