<#
.SYNOPSIS
    Pre-commit gate for Phoenix: integrity ratchet always, Rust format/lint when cargo is free.

.DESCRIPTION
    Runs on every commit:
      1. node scripts/integrity/check-integrity.mjs  (unsafe / allow-expect ratchet)
      2. node scripts/qa/rust-strictness-ratchet.mjs  (lint inheritance / forbid ratchet)
      3. If no cargo.exe process is running and staged Rust files changed:
         cargo fmt --check, then cargo clippy -D warnings for each changed crate.

    Cargo checks are skipped while another cargo process is running (shared
    target-dir lock) and when no staged Rust files changed. The integrity
    ratchet always runs.

.INSTALLATION (documented only - this script does not install itself)
    Git hooks on Windows are shell scripts, so point a hook at this file.

    Option A - .git/hooks wrapper (per clone):
        Create .git/hooks/pre-commit (no extension, executable) containing:
            #!/bin/sh
            exec powershell -NoProfile -ExecutionPolicy Bypass -File "$(git rev-parse --show-toplevel)/scripts/integrity/pre-commit.ps1"

    Option B - core.hooksPath (versioned hooks directory):
        git config core.hooksPath scripts/integrity/hooks
        and place a `pre-commit` shell wrapper with the same contents in that
        directory. Do not point core.hooksPath at scripts/integrity directly:
        git only executes files named exactly `pre-commit`, not `.ps1`.

    Verify with: git commit --dry-run (hook runs on a real commit)
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Push-Location $repoRoot
try {
    Write-Host "[integrity] checking unsafe/allow-expect ratchet..."
    node scripts/integrity/check-integrity.mjs
    if ($LASTEXITCODE -ne 0) {
        Write-Error "[integrity] ratchet failed; commit blocked."
        exit 1
    }

    Write-Host "[integrity] checking Rust strictness ratchet..."
    node scripts/qa/rust-strictness-ratchet.mjs
    if ($LASTEXITCODE -ne 0) {
        Write-Error "[integrity] Rust strictness ratchet failed; commit blocked."
        exit 1
    }

    $cargoBusy = @(Get-CimInstance Win32_Process -Filter "Name='cargo.exe'" -ErrorAction SilentlyContinue).Count -gt 0
    if ($cargoBusy) {
        Write-Host "[integrity] cargo is running; skipping fmt/clippy (retry when the shared target dir is free)."
        exit 0
    }

    $staged = @(git diff --cached --name-only --diff-filter=ACMR)
    if ($LASTEXITCODE -ne 0) {
        Write-Error "[integrity] git diff failed; commit blocked."
        exit 1
    }
    $rustFiles = @($staged | Where-Object { $_ -match '^crates/.+\.rs$' })
    if ($rustFiles.Count -eq 0) {
        Write-Host "[integrity] no staged Rust files under crates/; skipping fmt/clippy."
        exit 0
    }

    Write-Host "[integrity] cargo fmt --check..."
    cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) {
        Write-Error "[integrity] rustfmt differences found; run cargo fmt."
        exit 1
    }

    $crateDirectories = @($rustFiles | ForEach-Object {
        $directory = Split-Path -Parent (Join-Path $repoRoot $_)
        while ($directory -and -not (Test-Path (Join-Path $directory "Cargo.toml"))) {
            $parent = Split-Path -Parent $directory
            if ($parent -eq $directory) { break }
            $directory = $parent
        }
        $directory
    } | Sort-Object -Unique)

    foreach ($crateDirectory in $crateDirectories) {
        Write-Host "[integrity] cargo clippy --manifest-path $crateDirectory\Cargo.toml --all-targets -- -D warnings"
        cargo clippy --manifest-path (Join-Path $crateDirectory "Cargo.toml") --all-targets -- -D warnings
        if ($LASTEXITCODE -ne 0) {
            Write-Error "[integrity] clippy failed for $crateDirectory; commit blocked."
            exit 1
        }
    }

    Write-Host "[integrity] pre-commit checks passed."
    exit 0
}
finally {
    Pop-Location
}
