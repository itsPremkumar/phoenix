# Enable the Cranelift codegen backend for the CURRENT PowerShell session.
#
# Dot-source it so the environment variable survives in your shell:
#   . .\powershell\build\Enable-Cranelift.ps1
#
# Then run the printed cargo command. Disable again with:
#   Remove-Item Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND
#
# This script installs nothing and never writes machine-wide or user-wide
# environment variables. The Cranelift backend is a nightly-only preview
# component (`rustc-codegen-cranelift-preview`); the repository's pinned
# toolchain in rust-toolchain.toml does not include it, so the command uses
# `cargo +nightly`.

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$rustup = Get-Command rustup -ErrorAction SilentlyContinue
if (-not $rustup) {
    Write-Host 'rustup is not installed; the Cranelift backend needs a nightly toolchain.' -ForegroundColor Yellow
    Write-Host 'Install rustup first: https://rustup.rs'
    return
}

$toolchains = & $rustup.Source toolchain list 2>$null
$nightly = $toolchains | Where-Object { $_ -match '^nightly' } | Select-Object -First 1
if (-not $nightly) {
    Write-Host 'No nightly toolchain is installed; nothing was enabled.' -ForegroundColor Yellow
    Write-Host 'Install it, then dot-source this script again:'
    Write-Host '  rustup toolchain install nightly'
    Write-Host '  rustup component add rustc-codegen-cranelift-preview --toolchain nightly'
    return
}

$components = & $rustup.Source component list --toolchain nightly --installed 2>$null
if (-not ($components | Where-Object { $_ -match '^rustc-codegen-cranelift-preview' })) {
    Write-Host 'rustc-codegen-cranelift-preview is not installed for nightly; nothing was enabled.' -ForegroundColor Yellow
    Write-Host 'Install it, then dot-source this script again:'
    Write-Host '  rustup component add rustc-codegen-cranelift-preview --toolchain nightly'
    return
}

$env:CARGO_PROFILE_DEV_CODEGEN_BACKEND = 'cranelift'

Write-Host 'CARGO_PROFILE_DEV_CODEGEN_BACKEND=cranelift is set for THIS PowerShell process only.' -ForegroundColor Cyan
Write-Host 'Run the dev-profile command with the nightly toolchain:' -ForegroundColor Gray
Write-Host '  cargo +nightly build -p phoenix-cli'
Write-Host ''
Write-Host 'For a timing comparison, use separate target dirs and one variable at a time:' -ForegroundColor Gray
Write-Host '  $env:CARGO_TARGET_DIR = ''C:/phx-cranelift'''
Write-Host '  cargo +nightly build -p phoenix-cli --timings'
