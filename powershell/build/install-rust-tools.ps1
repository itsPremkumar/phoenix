[CmdletBinding()]
param(
    [switch]$IncludeAdvanced
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$versions = Get-Content -Raw -LiteralPath (Join-Path $root 'config/versions.json') | ConvertFrom-Json
$toolchain = "$($versions.rust)-x86_64-pc-windows-msvc"

Write-Host "Installing Phoenix Rust tools for $toolchain"
rustup toolchain install $toolchain --profile minimal
if ($LASTEXITCODE -ne 0) { throw "rustup toolchain install failed ($LASTEXITCODE)" }
rustup component add rustfmt clippy --toolchain $toolchain
if ($LASTEXITCODE -ne 0) { throw "rustup component add failed ($LASTEXITCODE)" }

$tools = @('cargo-nextest', 'cargo-deny', 'cargo-audit', 'bacon', 'watchexec-cli')
if ($IncludeAdvanced) {
    $tools += @('cargo-llvm-cov', 'cargo-mutants', 'tokio-console')
}
foreach ($tool in $tools) {
    cargo install --locked $tool
    if ($LASTEXITCODE -ne 0) { throw "Installing $tool failed ($LASTEXITCODE)" }
}

if ($IncludeAdvanced) {
    rustup toolchain install nightly --profile minimal --component miri --component rust-src
    if ($LASTEXITCODE -ne 0) { throw "Installing nightly Miri components failed ($LASTEXITCODE)" }
    cargo +nightly install --locked cargo-fuzz
    if ($LASTEXITCODE -ne 0) { throw "Installing cargo-fuzz failed ($LASTEXITCODE)" }
    Write-Host 'Advanced tools installed. Miri, fuzzing, sanitizers, coverage, and mutation runs still need a supported target and focused project target.'
}

Write-Host 'Rust tooling installation complete.'
