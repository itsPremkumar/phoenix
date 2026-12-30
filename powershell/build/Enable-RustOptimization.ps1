# Rust optimization toolchain helper for Phoenix (Windows).
#
# Dot-source it to use the functions, or run it to see the current state:
#   . .\powershell\build\Enable-RustOptimization.ps1
#   Show-RustOptimizationTools
#   Show-RustOptimizationProfile
#   Enable-RustOptimization            # prints the next commands, changes nothing
#   Enable-RustOptimization -Cache     # also enables sccache for THIS session
#
# Recommended by docs/superpowers/plans/2026-12-06-full-project-optimization-plan.md
# (plan 81859d41). This script installs nothing, edits no file, and never writes
# machine-wide or user-wide environment variables. -Cache dot-sources the
# sibling Enable-Sccache.ps1, which sets RUSTC_WRAPPER for this PowerShell
# process only. The dev/test profile check is read-only: it parses
# .cargo/config.toml with the shared Phoenix.Toml helper and reports what is
# there; it never rewrites the file.

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

# Resolved from this file, so the functions work from any working directory.
$script:PhoenixRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

$tomlHelper = Join-Path $script:PhoenixRoot 'powershell/shared/Phoenix.Toml.ps1'
if ((Test-Path -LiteralPath $tomlHelper) -and -not (Get-Command Get-TomlString -ErrorAction SilentlyContinue)) {
    . $tomlHelper
}

# A cargo subcommand is an executable named cargo-<subcommand>; profile tools
# such as samply and tokio-console are plain executables. Get-Command is the
# fast path, where.exe is the fallback for anything PowerShell does not index.
function Test-RustOptimizationTool {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Name
    )

    if (Get-Command -Name $Name -ErrorAction SilentlyContinue) { return $true }
    try {
        $null = & where.exe $Name 2>$null
        return ($LASTEXITCODE -eq 0)
    }
    catch {
        return $false
    }
}

# Prints one row per tool: name, purpose, present/absent, install command when
# absent. Output is plain text (no colors) so it can be captured by tests.
function Show-RustOptimizationTools {
    [CmdletBinding()]
    param()

    $tools = @(
        [pscustomobject]@{ Name = 'cargo-nextest';   Purpose = 'Parallel test runner (cargo nextest)'; Install = 'cargo install cargo-nextest --locked' }
        [pscustomobject]@{ Name = 'sccache';         Purpose = 'Shared compiler cache (RUSTC_WRAPPER)'; Install = 'cargo install sccache --locked  # or: winget install Mozilla.sccache' }
        [pscustomobject]@{ Name = 'cargo-machete';   Purpose = 'Find unused dependencies'; Install = 'cargo install cargo-machete --locked' }
        [pscustomobject]@{ Name = 'cargo-udeps';     Purpose = 'Find unused dependencies via nightly'; Install = 'cargo +nightly install cargo-udeps --locked' }
        [pscustomobject]@{ Name = 'cargo-bloat';     Purpose = 'Binary size and crate breakdown'; Install = 'cargo install cargo-bloat --locked' }
        [pscustomobject]@{ Name = 'cargo-llvm-lines'; Purpose = 'Count LLVM IR lines per generic'; Install = 'cargo install cargo-llvm-lines --locked' }
        [pscustomobject]@{ Name = 'cargo-deny';      Purpose = 'License, advisory and ban policy'; Install = 'cargo install cargo-deny --locked' }
        [pscustomobject]@{ Name = 'cargo-audit';     Purpose = 'RustSec advisory scan'; Install = 'cargo install cargo-audit --locked' }
        [pscustomobject]@{ Name = 'flamegraph';      Purpose = 'CPU flame graphs (cargo flamegraph)'; Install = 'cargo install flamegraph --locked' }
        [pscustomobject]@{ Name = 'samply';          Purpose = 'Sampling profiler (ETW on Windows)'; Install = 'cargo install samply --locked' }
        [pscustomobject]@{ Name = 'cargo-criterion'; Purpose = 'Criterion benchmark runner'; Install = 'cargo install cargo-criterion --locked' }
        [pscustomobject]@{ Name = 'tokio-console';   Purpose = 'Async runtime stall inspector'; Install = 'cargo install tokio-console --locked' }
    )

    $rows = foreach ($tool in $tools) {
        $present = Test-RustOptimizationTool -Name $tool.Name
        $status = 'absent'
        $install = $tool.Install
        if ($present) {
            $status = 'present'
            $install = '-'
        }
        [pscustomobject]@{
            Tool    = $tool.Name
            Purpose = $tool.Purpose
            Status  = $status
            Install = $install
        }
    }

    Write-Output ''
    Write-Output 'Rust optimization tools (nothing is installed by this script):'
    $rows | Format-Table -AutoSize | Out-String -Width 220 | Write-Output
    Write-Output 'For each absent tool run the install command shown, then re-check.'
}

# Reads one scalar from a TOML table via the shared helper, or returns '' when
# the file/section/key is missing. Never writes.
function Get-RustOptimizationTomlValue {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Section,
        [Parameter(Mandatory = $true)][string]$Key
    )

    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    if (Get-Command Get-TomlString -ErrorAction SilentlyContinue) {
        return Get-TomlString -Path $Path -Section $Section -Key $Key
    }
    # Fallback: the same minimal section/key parse the shared helper performs.
    $inSection = $false
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if ($trimmed -match '^\[.+\]$') {
            $inSection = ($trimmed -eq "[$Section]")
            continue
        }
        if (-not $inSection) { continue }
        if ($trimmed -match "^$([regex]::Escape($Key))\s*=\s*(.+)$") {
            return $Matches[1].Trim().Trim('"').Trim("'")
        }
    }
    return ''
}

# Prints the recommended dev/test profile settings from the optimization plan
# and whether .cargo/config.toml currently has each one. Read-only.
function Show-RustOptimizationProfile {
    [CmdletBinding()]
    param(
        # Optional TOML file to inspect; defaults to the repository config.
        [string]$ConfigPath = ''
    )

    if (-not $ConfigPath) {
        $ConfigPath = Join-Path $script:PhoenixRoot '.cargo/config.toml'
    }

    # Plan: test profile debug = 0, opt-level = 0; dependency packages
    # opt-level = 0; dev profile debug = 0.
    $recommendations = @(
        [pscustomobject]@{ Section = 'profile.dev'; Key = 'debug'; Expected = '0' }
        [pscustomobject]@{ Section = 'profile.test'; Key = 'debug'; Expected = '0' }
        [pscustomobject]@{ Section = 'profile.test'; Key = 'opt-level'; Expected = '0' }
        [pscustomobject]@{ Section = 'profile.dev.package."*"'; Key = 'opt-level'; Expected = '0' }
        [pscustomobject]@{ Section = 'profile.test.package."*"'; Key = 'opt-level'; Expected = '0' }
    )

    Write-Output ''
    Write-Output 'Recommended dev/test profile settings'
    Write-Output '  source: docs/superpowers/plans/2026-12-06-full-project-optimization-plan.md (plan 81859d41)'
    Write-Output "  checked: $ConfigPath (read-only)"

    foreach ($item in $recommendations) {
        $actual = Get-RustOptimizationTomlValue -Path $ConfigPath -Section $item.Section -Key $item.Key
        $state = 'absent'
        if ($actual) {
            $state = 'present'
            if ($actual.Trim('"') -ne $item.Expected.Trim('"')) {
                $state = "different (has $actual)"
            }
        }
        $label = '  [{0}] {1} = {2}' -f $item.Section, $item.Key, $item.Expected
        Write-Output ('{0,-55} {1}' -f $label, $state)
    }

    Write-Output 'Entries not in .cargo/config.toml may already be set in Cargo.toml [profile.*] tables.'
    Write-Output 'This check never edits either file.'
}

# Prints the exact commands for the optimization workflow. With -Cache it also
# dot-sources Enable-Sccache.ps1, which changes RUSTC_WRAPPER for this session
# only; without -Cache no environment variable is touched.
function Enable-RustOptimization {
    [CmdletBinding()]
    param(
        # Enable sccache in this PowerShell session before printing the commands.
        [switch]$Cache
    )

    Write-Output ''
    Write-Output 'Next commands (run from the repository root):'
    Write-Output '  cargo build --timings                         # build cost report under target/cargo-timings/'
    Write-Output '  cargo nextest run --workspace --no-fail-fast  # parallel test run'
    Write-Output '  cargo machete                                # unused dependencies'
    Write-Output '  cargo +nightly udeps --workspace             # unused dependencies (nightly)'
    Write-Output '  cargo bloat --release -n 20                  # largest monomorphized items'
    Write-Output '  cargo llvm-lines --release                   # generics with the most LLVM IR'
    Write-Output '  cargo deny check                             # license / advisory / ban policy'
    Write-Output '  cargo audit                                  # RustSec advisories'
    Write-Output '  cargo criterion                              # hot-path benchmarks'
    Write-Output '  samply record cargo run -p phoenix-cli        # CPU profile (ETW on Windows)'
    Write-Output '  cargo flamegraph --release -p phoenix-cli     # flame graph'
    Write-Output "  `$env:RUSTFLAGS = '--cfg tokio_unstable'; cargo run -p phoenix-cli"
    Write-Output '  tokio-console                                # async stalls (second terminal)'
    Write-Output ''
    Write-Output 'Optional (NOT enabled by default; session-only, nightly):'
    Write-Output '  . .\powershell\build\Enable-FastDevCompile.ps1                # enable parallel frontend + Cranelift (session-only)'
    Write-Output '  . .\powershell\build\Enable-ParallelFrontend.ps1 -Threads 4   # rustc parallel frontend only (RUSTFLAGS)'
    Write-Output '  . .\powershell\build\Enable-Cranelift.ps1                     # Cranelift codegen only (dev profile)'
    Write-Output '  . .\powershell\build\Enable-FastDevCompile.ps1 -Status        # show status of both'
    Write-Output '  . .\powershell\build\Enable-FastDevCompile.ps1 -Disable       # disable both'

    Write-Output ''
    if (-not $Cache) {
        Write-Output 'No environment changes were made. Pass -Cache to enable sccache for this session.'
        return
    }

    $sccacheScript = Join-Path $script:PhoenixRoot 'powershell/build/Enable-Sccache.ps1'
    if (Test-Path -LiteralPath $sccacheScript) {
        # Dot-sourced on purpose: RUSTC_WRAPPER must survive in the caller's shell.
        # Kept last so Enable-Sccache's early return cannot skip the command list.
        . $sccacheScript
    }
    else {
        Write-Host "Enable-Sccache.ps1 not found at $sccacheScript; sccache was not enabled." -ForegroundColor Yellow
    }
}
