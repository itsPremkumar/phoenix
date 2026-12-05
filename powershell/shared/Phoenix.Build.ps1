# Shared build helpers. Dot-source after Phoenix.Config.ps1 (uses $script:RepoRoot
# and $script:TargetDir). Moved from setup.ps1 (target-dir resolution and the
# RAM-based job count) and start.ps1/dev-backend.ps1 (sccache neutralization).

# The build target directory must be short and free of spaces or the build
# cannot finish on Windows (rustc command-line overflow, os error 206).
# Candidates are probed in order with a real write test.
function Resolve-PhoenixBuildTargetDir {
    param([string[]]$Candidates)

    if (-not $Candidates) {
        $Candidates = @(
            (Join-Path $script:RepoRoot 'target'),
            (Join-Path $env:SystemDrive 'phoenix-target'),
            $script:TargetDir
        )
    }
    foreach ($candidate in $Candidates) {
        if ([string]::IsNullOrWhiteSpace($candidate)) { continue }
        if ($candidate -match '\s') { continue }
        try {
            New-Item -ItemType Directory -Force -Path $candidate -ErrorAction Stop | Out-Null
            $probe = Join-Path $candidate '.phoenix-write-probe'
            Set-Content -LiteralPath $probe -Value 'probe' -ErrorAction Stop
            Remove-Item -LiteralPath $probe -Force -ErrorAction SilentlyContinue
            return $candidate
        }
        catch {
            continue
        }
    }
    throw ("Could not find a short, space-free directory for the build target. " +
           "Tried: " + ($Candidates -join ', ') + ". Set PHOENIX_TARGET_DIR to one and retry.")
}

# How many crates may be compiled at the same time. The release profile uses
# codegen-units = 1 and peaks at roughly 2 GB of LLVM memory per concurrent
# compile; two at once can exhaust the page file and cargo simply stops.
# So the job count follows memory, not cores: 2 GB reserved for the desktop
# and toolchain, 2.5 GB per compile, clamped to [1, 16].
function Get-SafeJobCount {
    param([double]$RamBytesOverride = -1)

    $ramBytes = $RamBytesOverride
    if ($ramBytes -lt 0) {
        try {
            $computer = Get-CimInstance Win32_ComputerSystem
            $ramBytes = [double]$computer.TotalPhysicalMemory
        }
        catch {
            $ramBytes = 0
        }
    }
    if ($ramBytes -le 0) { return 1 }
    $ramGb = $ramBytes / 1GB
    $jobs = [int][Math]::Floor(($ramGb - 2) / 2.5)
    if ($jobs -lt 1) { $jobs = 1 }
    if ($jobs -gt 16) { $jobs = 16 }
    return $jobs
}

# Neutralize any sccache wrapper: it can overflow the Windows command line
# for this workspace (start.ps1/dev-backend.ps1 policy, kept identical).
function Disable-PhoenixSccache {
    $env:RUSTC_WRAPPER = ""
    $env:CARGO_BUILD_RUSTC_WRAPPER = ""
}
