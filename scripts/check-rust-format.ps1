[CmdletBinding()]
param(
    [switch]$Changed,
    [switch]$All,
    [string]$ChangedFrom
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if ($Changed -and $All) {
        throw 'Choose either -Changed or -All.'
    }
    if ($ChangedFrom -and -not $Changed) {
        throw '-ChangedFrom requires -Changed.'
    }

    if ($Changed) {
        if ($ChangedFrom) {
            $files = @(git diff --name-only --diff-filter=ACMR "$ChangedFrom...HEAD" -- '*.rs')
        } else {
            $files = @(git diff --name-only --diff-filter=ACMR -- '*.rs')
        }
        if ($LASTEXITCODE -ne 0) { throw 'Unable to read changed Rust files from git.' }
        if (-not $ChangedFrom) {
            $files += @(git ls-files --others --exclude-standard -- '*.rs')
            if ($LASTEXITCODE -ne 0) { throw 'Unable to list untracked Rust files.' }
        }
        $files = @($files | Sort-Object -Unique | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
        if ($files.Count -eq 0) {
            Write-Host 'No changed Rust files need formatting checks.'
            exit 0
        }
    } else {
        $files = @('')
    }

    foreach ($file in $files) {
        if ($file) {
            rustfmt --edition 2021 --check --config-path rustfmt.toml -- "$file"
        } else {
            cargo fmt --all -- --check
        }
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
} finally {
    Pop-Location
}
