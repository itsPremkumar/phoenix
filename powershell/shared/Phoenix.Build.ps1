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

function Resolve-PhoenixSherpaNativeLib {
    param([switch]$Offline)
    if (-not [string]::IsNullOrWhiteSpace($env:SHERPA_ONNX_LIB_DIR)) {
        return $env:SHERPA_ONNX_LIB_DIR.Trim()
    }
    $onWindows = ($env:OS -eq 'Windows_NT') -or $IsWindows
    if (-not $onWindows) { return $null }
    $scriptPath = Join-Path $script:RepoRoot 'powershell\speech\Get-SherpaNativeLib.ps1'
    if (-not (Test-Path -LiteralPath $scriptPath -PathType Leaf)) { return $null }
    $global:LASTEXITCODE = 0
    $output = & $scriptPath -Offline:$Offline
    if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) {
        throw "Get-SherpaNativeLib.ps1 failed (exit $LASTEXITCODE)."
    }
    $libDir = @($output | ForEach-Object { [string]$_ } | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -Last 1
    if ([string]::IsNullOrWhiteSpace($libDir)) {
        throw 'Get-SherpaNativeLib.ps1 did not return a library directory.'
    }
    return $libDir.Trim()
}

function Invoke-PhoenixCliBuild {
    param([switch]$Release, [switch]$Offline)
    $arguments = @('build', '-p', 'phoenix-cli', '--bin', 'phoenix', '--locked', '-j', '1')
    if ($Release) { $arguments += '--release' }
    if ($Offline) { $arguments += '--offline' }
    $previousSherpa = $env:SHERPA_ONNX_LIB_DIR
    $sherpaLibDir = Resolve-PhoenixSherpaNativeLib -Offline:$Offline
    Push-Location -LiteralPath $script:RepoRoot
    try {
        if (-not [string]::IsNullOrWhiteSpace($sherpaLibDir)) {
            $env:SHERPA_ONNX_LIB_DIR = $sherpaLibDir
        }
        & cargo @arguments
        if ($LASTEXITCODE -ne 0) { throw "Phoenix CLI build failed (exit $LASTEXITCODE)." }
    } finally {
        $env:SHERPA_ONNX_LIB_DIR = $previousSherpa
        Pop-Location
    }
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

# Stable sccache server port for one cache directory, so separate shells that
# share a cache also share its daemon. Windows PowerShell 5.1 runs on .NET
# Framework, which lacks the static SHA256.HashData; Create/ComputeHash works on
# both runtimes. The dynamic port range is 49152..65535.
function Get-PhoenixSccachePort {
    param([Parameter(Mandatory)][string]$CacheDir)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $digest = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($CacheDir)) }
    finally { $sha.Dispose() }
    return 49152 + ([BitConverter]::ToUInt16($digest,0) % 16384)
}

# Only development builds opt in automatically. Never retry a failed Cargo
# command here, since test or build scripts may have already had side effects.
function Enable-PhoenixDevCache {
    param([ValidateSet('auto','required','off')][string]$Mode = 'auto')
    if ($Mode -eq 'off') { Disable-PhoenixSccache; return }
    $tool = $ExecutionContext.InvokeCommand.GetCommand('sccache','Application')
    foreach ($wrapper in @($env:RUSTC_WRAPPER,$env:CARGO_BUILD_RUSTC_WRAPPER)) {
        if ($wrapper -and $wrapper -notin @('sccache','sccache.exe',$tool.Source)) {
            throw 'Conflicting Rust wrapper. Clear the wrapper before enabling Phoenix sccache.'
        }
    }
    if ($env:RUSTC_WORKSPACE_WRAPPER -or $env:CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER) {
        throw 'Nested workspace wrappers are unsupported. Use off mode for a custom workspace wrapper.'
    }
    try {
        if (!$tool) { throw 'Install sccache with cargo install sccache --locked.' }
        $compiler = $ExecutionContext.InvokeCommand.GetCommand('rustc','Application')
        if (!$compiler) { throw 'rustc is unavailable.' }
        # A read-only Windows profile permits compilation but loses every cache write.
        # Leave explicit server settings and configured backends under operator control.
        if ($env:LOCALAPPDATA -and !$env:SCCACHE_SERVER_PORT -and !$env:SCCACHE_SERVER_UDS -and !$env:SCCACHE_CONF) {
            if (!$env:SCCACHE_DIR) {
                $defaultCache = Join-Path $env:LOCALAPPDATA 'Mozilla/sccache/cache'
                try {
                    [void][IO.Directory]::CreateDirectory($defaultCache)
                    $probeFile = Join-Path $defaultCache ([IO.Path]::GetRandomFileName())
                    $handle = [IO.File]::Open($probeFile,'CreateNew','Write','None')
                    $handle.Dispose()
                    [IO.File]::Delete($probeFile)
                } catch {
                    $env:SCCACHE_DIR = Join-Path ([IO.Path]::GetTempPath()) 'phoenix-sccache'
                    Write-Host "Default cache unavailable. Using $env:SCCACHE_DIR"
                }
            }
            if ($env:SCCACHE_DIR) {
                # Separate each cache directory from the default daemon. Choose a
                # stable port in the dynamic range so separate shells share it.
                $env:SCCACHE_SERVER_PORT = [string](Get-PhoenixSccachePort -CacheDir $env:SCCACHE_DIR)
            }
        }
        # Stats alone can return zeros even if the daemon cannot start.
        $probe = & $tool.Source $compiler.Source -vV
        if ($LASTEXITCODE -ne 0 -or !($probe -match '^rustc ')) { throw "Compiler probe failed (exit $LASTEXITCODE)." }
    } catch {
        if ($Mode -eq 'required') { throw }
        Disable-PhoenixSccache
        Write-Warning "Development build continuing without sccache. $($_.Exception.Message)"
        return
    }
    $env:RUSTC_WRAPPER = $tool.Source
    $env:CARGO_INCREMENTAL = '0'
    Write-Host "Development cache enabled ($Mode) - $($tool.Source)"
}

function Invoke-PhoenixDevBuild {
    param([Parameter(Mandatory)][scriptblock]$Action)
    $saved = @{}
    foreach ($key in 'RUSTC_WRAPPER','CARGO_BUILD_RUSTC_WRAPPER','CARGO_INCREMENTAL','SCCACHE_DIR','SCCACHE_SERVER_PORT') {
        $saved[$key] = [Environment]::GetEnvironmentVariable($key)
    }
    try {
        $mode = if ($env:PHOENIX_SCCACHE) { $env:PHOENIX_SCCACHE } else { 'auto' }
        Enable-PhoenixDevCache -Mode $mode
        & $Action
    } finally {
        foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key,$saved[$key]) }
    }
}
