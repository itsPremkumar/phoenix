[CmdletBinding()]
param(
    [switch]$Changed,
    [switch]$All,
    [string]$ChangedFrom
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot | Split-Path -Parent | Split-Path -Parent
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

    if ($Changed) {
        $byEdition = @{ '2021' = @(); '2024' = @() }
        foreach ($file in $files) {
            $dir = Split-Path -Parent $file
            $edition = '2021'
            while ($dir -and $dir -ne '.') {
                $manifest = Join-Path $dir 'Cargo.toml'
                if (Test-Path -LiteralPath $manifest -PathType Leaf) {
                    $manifestText = Get-Content -LiteralPath $manifest -Raw
                    if ($manifestText -match '(?m)^\s*edition\s*=\s*"2024"') {
                        $edition = '2024'
                    }
                    break
                }
                $dir = Split-Path -Parent $dir
            }
            $byEdition[$edition] += $file
        }

        foreach ($edition in @('2021', '2024')) {
            $group = $byEdition[$edition]
            for ($i = 0; $i -lt $group.Count; $i += 50) {
                $end = [Math]::Min($i + 49, $group.Count - 1)
                $batch = @($group[$i..$end])
                # A changed-file check must lint only those files. rustfmt otherwise
                # follows `mod` declarations and reports formatting drift from
                # unrelated sibling modules in the same crate.
                & rustfmt --edition $edition --check --config-path rustfmt.toml --config skip_children=true -- @batch
                if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            }
        }
    } else {
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
} finally {
    Pop-Location
}
