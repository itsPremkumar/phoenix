<#
.SYNOPSIS
Runs every rust frontend gate and stops at the first failure.

.DESCRIPTION
Format, compile, lint, test, read-only guard and hardcode audit for the
`rust-frontend` workspace. `-Config` and `-Baseline` are resolved relative to
the repository root when they are not absolute; the cargo commands run from
`rust-frontend/`.

.EXAMPLE
powershell -NoProfile -ExecutionPolicy Bypass -File rust-frontend/scripts/verify.ps1
#>
param(
    [string]$Config = "rust-frontend/config/ui.toml",
    [string]$Baseline = ".superpowers/sdd/2026-12-18-rust-frontend-egui-rewrite/frontend-baseline.txt",
    [string]$TargetDir = ""
)

$ErrorActionPreference = "Stop"
if (-not $TargetDir) {
    $TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR }
        elseif ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR }
        else { Join-Path $env:TEMP 'phoenix-target' }
}
$env:CARGO_TARGET_DIR = $TargetDir

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$FrontendRoot = Join-Path $RepoRoot "rust-frontend"
$ConfigPath = if ([System.IO.Path]::IsPathRooted($Config)) { $Config } else { Join-Path $RepoRoot $Config }
$BaselinePath = if ([System.IO.Path]::IsPathRooted($Baseline)) { $Baseline } else { Join-Path $RepoRoot $Baseline }

function Assert-Gate {
    param([string]$Gate)
    if ($LASTEXITCODE -ne 0) {
        throw "gate failed: $Gate (exit code $LASTEXITCODE)"
    }
}

Push-Location $FrontendRoot
try {
    cargo fmt --all --check
    Assert-Gate "cargo fmt --all --check"

    cargo check --workspace --all-targets -j 1
    Assert-Gate "cargo check --workspace --all-targets -j 1"

    # `cargo rustc --workspace --all-targets -- -D warnings` cannot run on this
    # cargo: `cargo rustc` has no --workspace option and only accepts extra
    # rustc flags for a single target. Apply the same -D warnings promotion to
    # a workspace-wide check instead.
    $previousRustFlags = $env:RUSTFLAGS
    $env:RUSTFLAGS = "-D warnings"
    cargo check --workspace --all-targets -j 1
    $rustcExit = $LASTEXITCODE
    $env:RUSTFLAGS = $previousRustFlags
    if ($rustcExit -ne 0) {
        throw "gate failed: cargo check --workspace --all-targets -j 1 with RUSTFLAGS=-D warnings (exit code $rustcExit)"
    }

    cargo clippy --workspace --all-targets -j 1 -- -D warnings
    Assert-Gate "cargo clippy --workspace --all-targets -j 1 -- -D warnings"

    cargo test --workspace -j 1
    Assert-Gate "cargo test --workspace -j 1"

    cargo run -j 1 -p ui-verify --bin readonly-guard -- --config $ConfigPath --baseline $BaselinePath
    Assert-Gate "readonly-guard"

    cargo run -j 1 -p ui-verify --bin hardcode-audit -- --config $ConfigPath
    Assert-Gate "hardcode-audit"
}
finally {
    Pop-Location
}
