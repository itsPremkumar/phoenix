# Shared build helpers. Dot-source after Phoenix.Config.ps1 (uses $script:RepoRoot
# and $script:TargetDir). Moved from setup.ps1 (target-dir resolution and the
# RAM-based job count) and start.ps1/dev-backend.ps1 (sccache neutralization).

# The build target directory must be short and free of spaces or the build
# cannot finish on Windows (rustc command-line overflow, os error 206).
# Candidates are probed in order with a real write test.
function Resolve-PhoenixBuildTargetDir {
    param([string[]]$Candidates)

    if (-not $Candidates) {
        $Candidates = @(Get-PhoenixCargoTarget)
    }
    $failures = @()
    foreach ($candidate in $Candidates) {
        if ([string]::IsNullOrWhiteSpace($candidate)) { continue }
        if ($candidate -match '\s') {
            $failures += "Whitespace in '$candidate'"
            continue
        }
        try {
            $directory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($candidate)
            [void][IO.Directory]::CreateDirectory($directory)
            # Never overwrite another build's probe or an operator file.
            $probe = Join-Path $directory ([IO.Path]::GetRandomFileName())
            $stream = [IO.File]::Open($probe, 'CreateNew', 'Write', 'None')
            try { $stream.WriteByte(1) }
            finally {
                $stream.Dispose()
                [IO.File]::Delete($probe)
            }
            return $candidate
        } catch {
            $failures += $_.Exception.Message
        }
    }
    throw "Set PHOENIX_TARGET_DIR to a writable short path without spaces. $($failures -join ' / ')"
}

function Get-PhoenixCargoTarget {
    param([string]$Override)
    $path = if ($Override) { $Override } elseif ($env:CARGO_TARGET_DIR) {
        $env:CARGO_TARGET_DIR
    } else { $script:TargetDir }
    if ([string]::IsNullOrWhiteSpace($path)) { throw 'Missing Cargo target directory.' }
    if (-not [IO.Path]::IsPathRooted($path)) { $path = Join-Path $script:RepoRoot $path }
    $path = [IO.Path]::GetFullPath($path)
    if ($path -match '\s') { throw "Set PHOENIX_TARGET_DIR or CARGO_TARGET_DIR to a short space-free path. Got '$path'." }
    return $path
}

function Invoke-PhoenixCliBuild {
    param([switch]$Release, [switch]$Offline)
    $arguments = @('build', '-p', 'phoenix-cli', '--bin', 'phoenix', '--locked', '-j', '1')
    if ($Release) { $arguments += '--release' }
    if ($Offline) { $arguments += '--offline' }
    Push-Location -LiteralPath $script:RepoRoot
    try {
        & cargo @arguments
        if ($LASTEXITCODE -ne 0) { throw "Phoenix CLI build failed (exit $LASTEXITCODE)." }
    } finally { Pop-Location }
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
