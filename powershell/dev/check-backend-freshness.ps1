<#
.SYNOPSIS
    Fail loudly when the built Phoenix backend binary is older than its sources.

.DESCRIPTION
    The gateway runs a compiled binary, so an edited backend that was not rebuilt
    silently keeps running old code. This check compares the newest backend input
    (crates/**/*.rs, Cargo.toml, Cargo.lock, rust-toolchain.toml) with the debug
    binary:

      - no binary            -> pass (clean checkout / CI builds its own)
      - binary older         -> exit 1 with the exact rebuild command
      - binary up to date    -> pass

    In development, prefer `./powershell/dev/dev-backend.ps1`, which rebuilds and
    restarts automatically.

.PARAMETER TargetDir
    Cargo target directory. Defaults to CARGO_TARGET_DIR, PHOENIX_TARGET_DIR or
    the repository's own target/.
#>
[CmdletBinding()]
param(
    [string]$TargetDir = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR }
        elseif ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR }
        else { Join-Path $repoRoot 'target' }
}
$binaryName = if ($IsWindows -or $env:OS -eq 'Windows_NT') { 'phoenix.exe' } else { 'phoenix' }
$binary = Join-Path $TargetDir (Join-Path 'debug' $binaryName)

if (-not (Test-Path -LiteralPath $binary)) {
    Write-Host "backend-freshness: no binary at $binary; nothing to verify (CI/clean checkout)."
    exit 0
}
$builtAt = (Get-Item -LiteralPath $binary).LastWriteTimeUtc

$inputs = Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates') -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue
$inputs += Get-Item -LiteralPath (Join-Path $repoRoot 'Cargo.toml'), (Join-Path $repoRoot 'Cargo.lock'), (Join-Path $repoRoot 'rust-toolchain.toml') -ErrorAction SilentlyContinue
$newest = $inputs | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1

if (-not $newest -or $newest.LastWriteTimeUtc -le $builtAt) {
    Write-Host "backend-freshness: $binary is current."
    exit 0
}

$minutes = [Math]::Round(($newest.LastWriteTimeUtc - $builtAt).TotalMinutes, 1)
$relative = $newest.FullName.Substring($repoRoot.Length).TrimStart('\', '/')
Write-Error ("backend-freshness: STALE by $minutes minutes: $relative is newer than $binary.`n" +
    "The gateway would run outdated backend code. Rebuild with ``cargo build -p phoenix-cli --bin phoenix -j 1`` " +
    "or keep it fresh with ./powershell/dev/dev-backend.ps1.")
exit 1
