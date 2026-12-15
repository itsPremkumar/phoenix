# Opt-in end-to-end check that sccache returns cache hits for a Phoenix Rust
# build on this machine.
#
# It never touches the shared build directory: the cargo builds run with an
# explicit --target-dir inside a throwaway run directory, and the sccache
# server it starts is isolated from the default server by its own
# SCCACHE_DIR and SCCACHE_SERVER_PORT (inherited SCCACHE_CONF or
# SCCACHE_SERVER_UDS overrides are cleared for the run). The default server
# and its cache are left exactly as they were.
#
#   powershell -NoProfile -File .\powershell\build\Verify-Sccache.ps1
#   powershell -NoProfile -File .\powershell\build\Verify-Sccache.ps1 -Package phoenix-core
#   powershell -NoProfile -File .\powershell\build\Verify-Sccache.ps1 -ProbeOnly
#   powershell -NoProfile -File .\powershell\build\Verify-Sccache.ps1 -KeepArtifacts
#
# What it does:
#   1. Starts an isolated sccache server (SCCACHE_IDLE_TIMEOUT=0 so a slow
#      crate cannot lose the server to the 10-minute idle shutdown).
#   2. Compiles a tiny Rust file twice: one miss, then one hit. Fails if the
#      second compile is not a hit, which catches a broken server or cache
#      before a long build is run.
#   3. Builds -Package with RUSTC_WRAPPER=sccache and CARGO_INCREMENTAL=0
#      (-j 1), records sccache statistics and elapsed time, runs
#      `cargo clean --target-dir` for that directory only, and builds again.
#      The second build must report Rust cache hits.
#
# Exit code 0 means every assertion passed. The run directory is removed
# unless -KeepArtifacts (or -ProbeOnly) keeps the logs for inspection.
[CmdletBinding()]
param(
    [string]$Package = 'phoenix-core',
    [string]$WorkDir = '',
    # 0 picks a free ephemeral port. Set it only when Windows reports that
    # port is excluded or in use.
    [int]$ServerPort = 0,
    [switch]$ProbeOnly,
    [switch]$KeepArtifacts
)

& {
    $ErrorActionPreference = 'Stop'
    . (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')

    # Everything this script changes is restored, even when it throws.
    $keys = @(
        'RUSTC_WRAPPER', 'CARGO_BUILD_RUSTC_WRAPPER', 'CARGO_INCREMENTAL',
        'SCCACHE_DIR', 'SCCACHE_CACHE_SIZE', 'SCCACHE_SERVER_PORT',
        'SCCACHE_SERVER_UDS', 'SCCACHE_CONF', 'SCCACHE_IDLE_TIMEOUT',
        'CARGO_TARGET_DIR'
    )
    $before = @{}
    foreach ($key in $keys) { $before[$key] = [Environment]::GetEnvironmentVariable($key) }

    if (-not $WorkDir) { $WorkDir = Join-Path ([IO.Path]::GetTempPath()) 'phoenix-sccache-verify' }
    $WorkDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($WorkDir)
    # A fresh, uniquely named directory per run: the cache starts empty, so the
    # first build is guaranteed to populate it, and cleanup only ever removes
    # the directory this run created.
    $runDir = Join-Path $WorkDir ('run-{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), [Guid]::NewGuid().ToString('N').Substring(0, 8))
    $targetDir = Join-Path $runDir 'target'
    $cacheDir = Join-Path $runDir 'cache'
    $serverStarted = $false
    $results = [Collections.Generic.List[object]]::new()

    # sccache statistics for this server, split by language. Only the Rust
    # counters matter here; a missing language entry means zero.
    function Get-SccacheCounts {
        $json = & sccache --show-stats --stats-format=json
        if ($LASTEXITCODE -ne 0) { throw "sccache --show-stats failed (exit $LASTEXITCODE)." }
        $stats = ($json | ConvertFrom-Json).stats
        [pscustomobject]@{
            Requests     = [int]$stats.compile_requests
            Hits         = [int]$stats.cache_hits.counts.Rust
            Misses       = [int]$stats.cache_misses.counts.Rust
            Writes       = [int]$stats.cache_writes
            NotCacheable = [int]$stats.requests_not_cacheable
        }
    }

    # Counters are cumulative for the server's lifetime, so each phase is a
    # difference against the snapshot taken before it.
    function Get-SccacheDelta {
        param($Before, $After)
        [pscustomobject]@{
            Requests     = $After.Requests - $Before.Requests
            Hits         = $After.Hits - $Before.Hits
            Misses       = $After.Misses - $Before.Misses
            Writes       = $After.Writes - $Before.Writes
            NotCacheable = $After.NotCacheable - $Before.NotCacheable
        }
    }

    # Runs one native command, tees its full output to a log file, and returns
    # exit code, elapsed time and the log path instead of throwing so the
    # caller can record a failed phase in the summary before stopping.
    function Invoke-VerifyStep {
        param([string]$Name, [string]$LogName, [scriptblock]$Action)
        $logPath = Join-Path $runDir $LogName
        $watch = [Diagnostics.Stopwatch]::StartNew()
        # Windows PowerShell 5.1 raises a terminating NativeCommandError for
        # native stderr when ErrorActionPreference is Stop, and cargo writes its
        # progress there. The exit code below is the real failure signal.
        $previousPreference = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & $Action *> $logPath
            $exitCode = $LASTEXITCODE
        } finally {
            $ErrorActionPreference = $previousPreference
            $watch.Stop()
        }
        Get-Content -LiteralPath $logPath -Tail 15 | ForEach-Object { Write-Host "    $_" }
        [pscustomobject]@{
            Name     = $Name
            ExitCode = $exitCode
            Seconds  = [Math]::Round($watch.Elapsed.TotalSeconds, 1)
            LogPath  = $logPath
        }
    }

    try {
        [void][IO.Directory]::CreateDirectory($runDir)
        $env:SCCACHE_DIR = $cacheDir
        # Hermetic server: drop any inherited config/socket override so the
        # shared policy can derive a port unique to this cache directory, and
        # keep the server alive through a slow crate compile.
        [Environment]::SetEnvironmentVariable('SCCACHE_CONF', $null)
        [Environment]::SetEnvironmentVariable('SCCACHE_SERVER_UDS', $null)
        if ($ServerPort -gt 0) {
            $env:SCCACHE_SERVER_PORT = [string]$ServerPort
        } else {
            # A bound-then-released ephemeral port is free at selection time;
            # -ServerPort exists for the rare Windows excluded range.
            $socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
            try {
                $socket.Start()
                $env:SCCACHE_SERVER_PORT = [string]$socket.LocalEndpoint.Port
            } finally { $socket.Stop() }
        }
        # 0 disables the idle shutdown (default 600 s): one slow crate compile
        # on this workspace can outlive ten minutes of no requests.
        $env:SCCACHE_IDLE_TIMEOUT = '0'
        $env:CARGO_TARGET_DIR = $targetDir

        # Reuses the repository's one sccache policy: resolves the wrapper,
        # checks for conflicting wrappers, probes the compiler and sets
        # RUSTC_WRAPPER plus CARGO_INCREMENTAL=0. The probe may already have
        # started the server, so cleanup must run from here on.
        $serverStarted = $true
        Enable-PhoenixDevCache -Mode required

        # The probe can leave the server starting; confirm it answers before
        # attributing any cache statistics to it.
        $null = & sccache --show-stats --stats-format=json
        if ($LASTEXITCODE -ne 0) {
            & sccache --start-server
            if ($LASTEXITCODE -ne 0) { throw "sccache server did not start (exit $LASTEXITCODE)." }
            $null = & sccache --show-stats --stats-format=json
            if ($LASTEXITCODE -ne 0) { throw "sccache --show-stats failed (exit $LASTEXITCODE)." }
        }
        Write-Host "Isolated sccache server: port $env:SCCACHE_SERVER_PORT, cache $cacheDir"

        # Phase 1: the fast probe. A second identical compile must hit.
        $compiler = & rustup which rustc
        if ($LASTEXITCODE -ne 0) { throw "Cannot locate the active Rust compiler (exit $LASTEXITCODE)." }
        $probeSource = Join-Path $runDir 'probe.rs'
        $probeOut = Join-Path $runDir 'probe-out'
        [void][IO.Directory]::CreateDirectory($probeOut)
        Set-Content -LiteralPath $probeSource -Value 'pub fn answer() -> u32 { 42 }'
        $probeBefore = Get-SccacheCounts
        for ($attempt = 1; $attempt -le 2; $attempt++) {
            & sccache $compiler --crate-name phoenix_sccache_probe --crate-type lib '--emit=dep-info,link' --out-dir $probeOut $probeSource
            if ($LASTEXITCODE -ne 0) { throw "Probe compile $attempt failed (exit $LASTEXITCODE)." }
        }
        $probe = Get-SccacheDelta -Before $probeBefore -After (Get-SccacheCounts)
        $results.Add([pscustomobject]@{ Name = 'probe (2 compiles)'; ExitCode = 0; Seconds = '-'; Hits = $probe.Hits; Misses = $probe.Misses; Writes = $probe.Writes; NotCacheable = $probe.NotCacheable })
        if ($probe.Misses -ne 1 -or $probe.Hits -ne 1) {
            throw "Probe expected 1 miss then 1 hit, got $($probe.Misses) misses and $($probe.Hits) hits."
        }

        if (-not $ProbeOnly) {
            # Phase 2 and 3: a real cargo build, cleaned and rebuilt.
            $buildArguments = @('build', '--locked', '-p', $Package, '-j', '1', '--target-dir', $targetDir)

            $buildBefore = Get-SccacheCounts
            $first = Invoke-VerifyStep -Name "build 1 ($Package)" -LogName 'build-1.log' -Action { & cargo @buildArguments }
            $firstStats = Get-SccacheDelta -Before $buildBefore -After (Get-SccacheCounts)
            $results.Add([pscustomobject]@{ Name = $first.Name; ExitCode = $first.ExitCode; Seconds = $first.Seconds; Hits = $firstStats.Hits; Misses = $firstStats.Misses; Writes = $firstStats.Writes; NotCacheable = $firstStats.NotCacheable })
            if ($first.ExitCode -ne 0) { throw "First build failed (exit $($first.ExitCode)). Log: $($first.LogPath)" }

            # Only the isolated target directory is cleaned; the sccache cache
            # lives beside it and survives.
            $clean = Invoke-VerifyStep -Name 'cargo clean (isolated target)' -LogName 'clean.log' -Action { & cargo clean --target-dir $targetDir }
            if ($clean.ExitCode -ne 0) { throw "cargo clean failed (exit $($clean.ExitCode)). Log: $($clean.LogPath)" }

            $rebuildBefore = Get-SccacheCounts
            $second = Invoke-VerifyStep -Name "build 2 ($Package, cleaned)" -LogName 'build-2.log' -Action { & cargo @buildArguments }
            $secondStats = Get-SccacheDelta -Before $rebuildBefore -After (Get-SccacheCounts)
            $results.Add([pscustomobject]@{ Name = $second.Name; ExitCode = $second.ExitCode; Seconds = $second.Seconds; Hits = $secondStats.Hits; Misses = $secondStats.Misses; Writes = $secondStats.Writes; NotCacheable = $secondStats.NotCacheable })
            if ($second.ExitCode -ne 0) { throw "Second build failed (exit $($second.ExitCode)). Log: $($second.LogPath)" }
            if ($secondStats.Hits -le 0) { throw 'Second build produced no Rust cache hits; sccache is not accelerating this build.' }

            $cacheable = $secondStats.Hits + $secondStats.Misses
            $rate = if ($cacheable -gt 0) { '{0:P1}' -f ($secondStats.Hits / $cacheable) } else { 'n/a' }
            Write-Host "Second build: $($secondStats.Hits) hits / $cacheable cacheable compiles ($rate), $($secondStats.NotCacheable) non-cacheable calls."
            Write-Host "Speedup: first $($first.Seconds) s, second $($second.Seconds) s."
        }
    } finally {
        try {
            if ($serverStarted) {
                & sccache --stop-server
                if ($LASTEXITCODE -ne 0) { Write-Warning "sccache --stop-server failed (exit $LASTEXITCODE)." }
            }
        } finally {
            foreach ($key in $before.Keys) { [Environment]::SetEnvironmentVariable($key, $before[$key]) }
            Write-Host ''
            Write-Host 'sccache verification summary'
            $results | Format-Table -AutoSize | Out-String -Width 220 | Write-Host
            $keep = $KeepArtifacts -or $ProbeOnly
            if (Test-Path -LiteralPath $runDir) {
                if ($keep) {
                    Write-Host "Artifacts kept at $runDir"
                } else {
                    try {
                        Remove-Item -LiteralPath $runDir -Recurse -Force
                    } catch {
                        Write-Warning "Could not remove $runDir : $($_.Exception.Message)"
                    }
                }
            }
        }
    }
}
