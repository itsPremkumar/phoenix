<#
.SYNOPSIS
    Measure Phoenix startup phases against an isolated SurrealDB test store.

.DESCRIPTION
    Starts the isolated SurrealDB test store (powershell/tests/TestStore.ps1),
    picks one throwaway database for the whole invocation, boots the binary
    once as a discarded warm-up so that database's migrations are applied,
    then measures -Runs boots against the same migrated database, waits for
    /api/ready, parses the startup phase log lines and writes
    .tmp/startup-bench.json with the measured binary's identity, one object
    per run plus per-phase medians.

    The configured production store is never a target: the script
    refuses to run when the resolved store endpoint is the production one.

    Dot-sourcing this file defines its functions (notably Get-StartupMetrics)
    without starting the bench; running it performs the measurement.

.PARAMETER Runs
    Number of measured boots (default 3).

.PARAMETER Binary
    Phoenix executable to measure. Defaults to the debug build in the Cargo
    target directory: "$script:TargetDir\debug\phoenix.exe" (Phoenix.Config.ps1).

.PARAMETER Port
    Gateway port of the bench instance (default 18281, never the live 8181).

.PARAMETER StorePort
    Port of the isolated SurrealDB test store (default 18000).

.PARAMETER Keep
    Leave the isolated test store running after the bench.

.EXAMPLE
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/perf/startup-bench.ps1 -Runs 1
#>
[CmdletBinding()]
param(
    [ValidateRange(1, 100)][int]$Runs = 3,
    [string]$Binary = '',
    [ValidateRange(1, 65535)][int]$Port = 18281,
    [ValidateRange(1, 65535)][int]$StorePort = 18000,
    [switch]$Keep
)

# ---------------------------------------------------------------------------
# Functions (defined also when this file is dot-sourced)
# ---------------------------------------------------------------------------

# Parses one bench log into the per-run schema later tasks read:
#   { process_to_config_ms, phases: { "<phase>": { phase_ms, total_ms } }, ready_ms }
# ANSI colour codes are stripped first. ready_ms falls back to the in-process
# process_to_ready_router_ms value; the bench overwrites it with the observed
# /api/ready time.
function Get-StartupMetrics {
    [CmdletBinding()]
    param([AllowEmptyCollection()][string[]]$Lines = @())

    $ansiPattern = [regex]'\x1b\[[0-9;]*m'
    $configPattern = [regex]'process_to_config_ms=(\d+)'
    $phasePattern = [regex]'phase="([^"]+)" phase_ms=(\d+) total_ms=(\d+) outcome="ok"'
    $readyPattern = [regex]'process_to_ready_router_ms=(\d+)'
    $phases = [ordered]@{}
    $processToConfigMs = $null
    $readyMs = $null
    foreach ($raw in $Lines) {
        if ($null -eq $raw) { continue }
        $line = $ansiPattern.Replace([string]$raw, '')
        if ($null -eq $processToConfigMs) {
            $match = $configPattern.Match($line)
            if ($match.Success) { $processToConfigMs = [long]$match.Groups[1].Value }
        }
        if ($null -eq $readyMs) {
            $match = $readyPattern.Match($line)
            if ($match.Success) { $readyMs = [long]$match.Groups[1].Value }
        }
        $match = $phasePattern.Match($line)
        if ($match.Success) {
            $phases[$match.Groups[1].Value] = [pscustomobject]@{
                phase_ms = [long]$match.Groups[2].Value
                total_ms = [long]$match.Groups[3].Value
            }
        }
    }
    return [pscustomobject]@{
        process_to_config_ms = $processToConfigMs
        phases               = $phases
        ready_ms             = $readyMs
    }
}

# Sets an environment variable for the bench child, or removes it when the
# value is empty (an unauthenticated test store has no credentials).
function Set-BenchEnvironmentVariable {
    param([string]$Name, [string]$Value)
    if ([string]::IsNullOrEmpty($Value)) {
        [Environment]::SetEnvironmentVariable($Name, $null)
    }
    else {
        [Environment]::SetEnvironmentVariable($Name, $Value)
    }
}

# Median of the values; the mean of the two middle values for an even count.
function Get-Median {
    param([double[]]$Values = @())
    $sorted = @($Values | Sort-Object)
    if ($sorted.Count -eq 0) { return $null }
    $middle = [int][Math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2 -eq 1) { return [double]$sorted[$middle] }
    return ([double]$sorted[$middle - 1] + [double]$sorted[$middle]) / 2
}

# Stops the bench server and any child processes it spawned. taskkill /T is
# the tree stop available on Windows PowerShell 5.1 (.NET Framework has no
# Process.Kill(entireProcessTree)).
function Stop-BenchProcess {
    param($Process)
    if ($null -eq $Process) { return }
    try { $Process.Refresh() } catch { return }
    if ($Process.HasExited) { return }
    $previousPreference = $ErrorActionPreference
    try {
        # Native stderr becomes an error record under 'Stop'; capture it and
        # decide from the exit code and the process state instead.
        $ErrorActionPreference = 'Continue'
        $output = & taskkill.exe /PID $Process.Id /T /F 2>&1 | Out-String
        $exitCode = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $previousPreference
    }
    [void]$Process.WaitForExit(10000)
    $Process.Refresh()
    if (-not $Process.HasExited) {
        throw "The bench Phoenix process $($Process.Id) did not stop within 10 s. taskkill said: $output"
    }
    # 128 is taskkill's "process not found": it exited just before the call,
    # which is the outcome the bench wanted anyway.
    if ($exitCode -ne 0 -and $exitCode -ne 128) {
        throw "taskkill exited with $exitCode while stopping the bench Phoenix process: $output"
    }
}

# Last lines of each log, for failure messages.
function Get-BenchLogTail {
    param([string[]]$Paths = @(), [int]$Lines = 40)
    $tail = ''
    foreach ($path in $Paths) {
        if (-not (Test-Path -LiteralPath $path)) { continue }
        $content = @(Get-Content -LiteralPath $path -Tail $Lines)
        if ($content.Count -eq 0) { continue }
        $tail += "`n--- $path (last $($content.Count) lines) ---`n" + ($content -join "`n")
    }
    return $tail
}

# Boots the bench binary once against the configured store, waits for
# /api/ready ($TimeoutSeconds cap) and stops it again. Returns the observed
# time to readiness in milliseconds. The process is stopped on failure too.
function Invoke-BenchBoot {
    param(
        [string]$Label,
        [string]$Binary,
        [int]$Port,
        [string]$ReadyUrl,
        [string]$LogPath,
        [string]$StdoutPath,
        [string]$FinalPhase,
        [int]$TimeoutSeconds = 120
    )
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        Write-Step "Boot $Label - $Binary serve on port $Port"
        # stdout and stderr cannot share one redirect file, so stderr (where
        # tracing writes) keeps the canonical log name and stdout sits beside it.
        $script:benchProcess = Start-Process -FilePath $Binary `
            -ArgumentList 'serve' `
            -WorkingDirectory $script:RepoRoot `
            -WindowStyle Hidden `
            -RedirectStandardOutput $StdoutPath `
            -RedirectStandardError $LogPath `
            -PassThru

        $ready = $false
        $readyMs = $null
        while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            try { $script:benchProcess.Refresh() } catch { }
            if ($script:benchProcess.HasExited) { break }
            try {
                $response = Invoke-WebRequest -Uri $ReadyUrl -UseBasicParsing -TimeoutSec 2 -ErrorAction Stop
                if ([int]$response.StatusCode -eq 200) {
                    # Headline metric: the first 200, before any flush wait.
                    $readyMs = [long][Math]::Round($clock.Elapsed.TotalMilliseconds)
                    $ready = $true
                    break
                }
            }
            catch {
                # Not listening or not ready yet; retry until the deadline.
            }
            Start-Sleep -Milliseconds 100
        }

        if (-not $ready) {
            $tail = Get-BenchLogTail -Paths @($LogPath, $StdoutPath)
            throw "The bench Phoenix instance did not answer $ReadyUrl with HTTP 200 within $TimeoutSeconds s ($Label). Log tail:$tail"
        }

        # /api/ready turns 200 the moment the router is published, just before
        # the last startup phase is logged; give that line a moment to flush so
        # every measured run records the complete phase set. This wait never
        # counts towards ready_ms.
        $flushed = $false
        $flushDeadline = [DateTime]::UtcNow.AddSeconds(5)
        while ([DateTime]::UtcNow -lt $flushDeadline) {
            if ((Test-Path -LiteralPath $LogPath) -and
                (Select-String -LiteralPath $LogPath -Pattern ('phase="' + [regex]::Escape($FinalPhase) + '"') -Quiet)) {
                $flushed = $true
                break
            }
            Start-Sleep -Milliseconds 100
        }
        if (-not $flushed) {
            Write-Note "The final startup phase '$FinalPhase' was not logged within 5 s of readiness; parsing the log as-is."
        }
        return $readyMs
    }
    finally {
        $clock.Stop()
        Stop-BenchProcess -Process $script:benchProcess
        $script:benchProcess = $null
    }
}

# Removes the invocation's throwaway database through the same SurrealQL path
# TestStore uses for its stale-database cleanup. A database that was never
# created is not an error: REMOVE DATABASE fails on a missing database.
function Remove-BenchDatabase {
    param(
        [Parameter(Mandatory = $true)][string]$Endpoint,
        [Parameter(Mandatory = $true)][string]$Name,
        [string]$Username = '',
        [string]$Password = ''
    )
    $surrealExe = Resolve-SurrealExe
    if ($null -eq $surrealExe) {
        throw "Cannot remove the bench database ${Name}: the SurrealDB executable was not found."
    }
    $listing = Invoke-TestStoreSql -SurrealExe $surrealExe -Endpoint $Endpoint -Query 'INFO FOR NS;' -Username $Username -Password $Password
    $match = [regex]::Match($listing, '(?s)\[\{.*\}\]')
    if (-not $match.Success) {
        throw "Cannot remove the bench database ${Name}: INFO FOR NS did not return a JSON document."
    }
    $document = $match.Value | ConvertFrom-Json
    # Windows PowerShell returns a top-level JSON array as one Object[].
    $info = if ($document -is [System.Array]) { $document[0] } else { $document }
    $names = @($info.databases.PSObject.Properties.Name)
    if (-not ($names -contains $Name)) {
        Write-Info "The bench database $Name was never created; nothing to remove."
        return
    }
    $null = Invoke-TestStoreSql -SurrealExe $surrealExe -Endpoint $Endpoint -Query "REMOVE DATABASE $Name;" -Username $Username -Password $Password
}

# ---------------------------------------------------------------------------
# Main flow (only when the file is executed, never when it is dot-sourced)
# ---------------------------------------------------------------------------

if ($MyInvocation.InvocationName -eq '.') {
    # A library import: the functions above are all this file defines. The
    # script's parameters are still bound into the caller's scope, which is
    # inherent to dot-sourcing a parameterized script; no code below runs.
    return
}

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Console.ps1')
. (Join-Path $repoRoot 'powershell/shared/Phoenix.Surreal.ps1')
. (Join-Path $repoRoot 'powershell/tests/TestStore.ps1')

# Never the live gateway: the bench owns its own port.
if ($Port -eq 8181 -or $Port -eq $script:PhoenixPort) {
    throw "the bench must never use the live gateway port ($Port)"
}

# The last startup phase logged; /api/ready turns 200 a moment before it is
# written, so the bench waits for it before stopping the process.
$finalStartupPhase = 'workers spawned and router built'
$readyUrl = Get-PhoenixReadyUrl -Port $Port

if ([string]::IsNullOrWhiteSpace($Binary)) {
    $Binary = Join-Path $script:TargetDir 'debug\phoenix.exe'
}
if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) {
    throw "Phoenix binary not found: $Binary. Build it first (cargo build -p phoenix-cli) or pass -Binary."
}
$Binary = (Resolve-Path -LiteralPath $Binary).Path
$binaryFile = Get-Item -LiteralPath $Binary
# Recorded with every result so a number can always be traced to a build.
$binaryMetadata = [ordered]@{
    path            = $Binary
    length          = [long]$binaryFile.Length
    last_write_time = $binaryFile.LastWriteTimeUtc.ToString('o')
    sha256          = (Get-FileHash -LiteralPath $Binary -Algorithm SHA256).Hash.ToLowerInvariant()
}

$tmpDir = Join-Path $script:RepoRoot '.tmp'
$null = New-Item -ItemType Directory -Force -Path $tmpDir
# The bench child must read no operator configuration and write no runtime
# state beside the live installation: PHOENIX_HOME points at a bench-local
# directory for the duration of the run and is restored in the finally block.
$benchHome = Join-Path $tmpDir 'startup-bench-home'
$null = New-Item -ItemType Directory -Force -Path $benchHome
$jsonPath = Join-Path $tmpDir 'startup-bench.json'
# A failed run must never leave an older result that looks like this run's.
if (Test-Path -LiteralPath $jsonPath) { Remove-Item -LiteralPath $jsonPath -Force }

# The child inherits this process's environment; every variable the bench
# touches is saved here and restored in the finally block.
$benchEnvironment = @(
    'PHOENIX_HOME',
    'PHOENIX_HOST',
    'PHOENIX_PORT',
    'PHOENIX_SURREAL_ENDPOINT',
    'PHOENIX_SURREAL_USERNAME',
    'PHOENIX_SURREAL_PASSWORD',
    'PHOENIX_SURREAL_NAMESPACE',
    'PHOENIX_SURREAL_DATABASE',
    'PHOENIX_SURREAL_PATH'
)
$savedEnvironment = @{}
foreach ($name in $benchEnvironment) {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
}

$store = $null
$benchProcess = $null
$results = @()
$databasePending = $false
$databaseName = $null
$benchFailure = $null
try {
    Write-Step "Starting the isolated SurrealDB test store on port $StorePort"
    $store = Start-TestStore -Port $StorePort
    # Hard guard: the bench must never point Phoenix at the production store.
    $configuredSurrealPort = $script:SurrealPort
    $configuredSurrealHost = [regex]::Escape($script:PhoenixHost)
    if ($store.Endpoint -match ":$configuredSurrealPort($|/)" -or $store.Endpoint -match "${configuredSurrealHost}:$configuredSurrealPort") {
        throw "the bench must never target the production store"
    }
    Write-Ok "test store: $($store.Endpoint) (started: $($store.Started))"

    # One throwaway database for the whole invocation. The warm-up boot below
    # applies its migrations once; the measured boots then see the same,
    # already-migrated schema as a production steady state.
    $databaseName = "test_bench_$(Get-Date -Format yyyyMMddHHmmss)_$PID"
    $env:PHOENIX_HOME = $benchHome
    $env:PHOENIX_HOST = '127.0.0.1'
    $env:PHOENIX_PORT = [string]$Port
    $env:PHOENIX_SURREAL_ENDPOINT = $store.Endpoint
    Set-BenchEnvironmentVariable 'PHOENIX_SURREAL_USERNAME' $store.Username
    Set-BenchEnvironmentVariable 'PHOENIX_SURREAL_PASSWORD' $store.Password
    $env:PHOENIX_SURREAL_NAMESPACE = 'phoenix_test'
    $env:PHOENIX_SURREAL_DATABASE = $databaseName
    # Endpoint and path are mutually exclusive, and the bench must never open
    # the production data directory through the path setting.
    [Environment]::SetEnvironmentVariable('PHOENIX_SURREAL_PATH', $null)

    $warmupLogPath = Join-Path $tmpDir 'startup-bench-warmup.log'
    $warmupStdoutPath = Join-Path $tmpDir 'startup-bench-warmup.stdout.log'
    foreach ($path in @($warmupLogPath, $warmupStdoutPath)) {
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
    }
    Write-Step "Warming up $databaseName (applies migrations; not measured)"
    # The database may exist from here on, even when the warm-up fails, so the
    # finally block removes it. Migrations can take minutes on a loaded host;
    # the measured runs keep the 120 s readiness cap.
    $databasePending = $true
    $warmupMs = Invoke-BenchBoot -Label 'warm-up' -Binary $Binary -Port $Port -ReadyUrl $readyUrl -LogPath $warmupLogPath -StdoutPath $warmupStdoutPath -FinalPhase $finalStartupPhase -TimeoutSeconds 300
    Write-Ok "warm-up ready in $warmupMs ms; the measured runs reuse the migrated database"

    for ($run = 1; $run -le $Runs; $run++) {
        $logPath = Join-Path $tmpDir "startup-bench-$run.log"
        $stdoutPath = Join-Path $tmpDir "startup-bench-$run.stdout.log"
        foreach ($path in @($logPath, $stdoutPath)) {
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
        }

        $readyMs = Invoke-BenchBoot -Label "run $run of $Runs" -Binary $Binary -Port $Port -ReadyUrl $readyUrl -LogPath $logPath -StdoutPath $stdoutPath -FinalPhase $finalStartupPhase

        $lines = @()
        foreach ($path in @($stdoutPath, $logPath)) {
            if (Test-Path -LiteralPath $path) { $lines += [System.IO.File]::ReadAllLines($path) }
        }
        $metrics = Get-StartupMetrics -Lines $lines
        if ($null -eq $metrics.process_to_config_ms) {
            $tail = Get-BenchLogTail -Paths @($logPath, $stdoutPath)
            throw "Run ${run}: no process_to_config_ms line in the log; Phoenix did not finish loading its configuration. Log tail:$tail"
        }
        if ($metrics.phases.Count -eq 0) {
            $tail = Get-BenchLogTail -Paths @($logPath, $stdoutPath)
            throw "Run ${run}: no startup phase lines parsed from the log. Log tail:$tail"
        }
        $metrics.ready_ms = $readyMs
        $results += $metrics
        Write-Ok ("run {0}: ready_ms={1} process_to_config_ms={2} phases={3}" -f $run, $readyMs, $metrics.process_to_config_ms, $metrics.phases.Count)
    }

    # Medians mirror the run schema: the two headline numbers plus one row per
    # phase, so later tasks can compare a phase across bench invocations.
    # Written before the cleanup so a cleanup failure cannot lose the results.
    $medians = [ordered]@{
        process_to_config_ms = $null
        ready_ms             = $null
        phases               = [ordered]@{}
    }
    $configValues = @($results | ForEach-Object { $_.process_to_config_ms } | Where-Object { $null -ne $_ })
    if ($configValues.Count -gt 0) {
        $medians.process_to_config_ms = [long][Math]::Round((Get-Median -Values $configValues))
    }
    $readyValues = @($results | ForEach-Object { $_.ready_ms } | Where-Object { $null -ne $_ })
    if ($readyValues.Count -gt 0) {
        $medians.ready_ms = [long][Math]::Round((Get-Median -Values $readyValues))
    }
    $phaseNames = @($results | ForEach-Object { $_.phases.Keys } | Sort-Object -Unique)
    foreach ($name in $phaseNames) {
        $phaseValues = @($results | ForEach-Object { if ($_.phases.Contains($name)) { $_.phases[$name].phase_ms } })
        $totalValues = @($results | ForEach-Object { if ($_.phases.Contains($name)) { $_.phases[$name].total_ms } })
        $medians.phases[$name] = [pscustomobject]@{
            phase_ms = [long][Math]::Round((Get-Median -Values $phaseValues))
            total_ms = [long][Math]::Round((Get-Median -Values $totalValues))
        }
    }

    $document = [ordered]@{
        binary  = $binaryMetadata
        runs    = @($results)
        medians = $medians
    }
    $json = $document | ConvertTo-Json -Depth 8
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($jsonPath, $json, $utf8NoBom)
    Write-Ok "wrote $jsonPath"

    Write-Step 'Medians (ms)'
    Write-Host ("{0,-58} {1,10} {2,10}" -f 'phase', 'phase_ms', 'total_ms')
    foreach ($name in @($medians.phases.Keys | Sort-Object { -$medians.phases[$_].total_ms })) {
        Write-Host ("{0,-58} {1,10} {2,10}" -f $name, $medians.phases[$name].phase_ms, $medians.phases[$name].total_ms)
    }
    Write-Host ("{0,-58} {1,10}" -f 'process_to_config_ms', $medians.process_to_config_ms)
    Write-Host ("{0,-58} {1,10}" -f 'ready_ms', $medians.ready_ms)
}
catch {
    # Remembered so a cleanup failure in the finally block cannot mask it.
    $benchFailure = $_
    throw
}
finally {
    Stop-BenchProcess -Process $benchProcess
    try {
        if ($null -ne $store) {
            if ($Keep) {
                if ($databasePending) { Write-Info "Keeping the bench database $databaseName on $($store.Endpoint) (-Keep)." }
                Write-Info "Leaving the test store running on $($store.Endpoint) (-Keep)."
            }
            else {
                try {
                    if ($databasePending) {
                        Write-Info "Removing the bench database $databaseName"
                        Remove-BenchDatabase -Endpoint $store.Endpoint -Name $databaseName -Username $store.Username -Password $store.Password
                    }
                }
                catch {
                    if ($null -ne $benchFailure) {
                        Write-Fail "The bench database $databaseName could not be removed after the earlier failure: $($_.Exception.Message)"
                    }
                    else {
                        throw
                    }
                }
                finally {
                    Stop-TestStore -Store $store
                }
            }
        }
    }
    finally {
        foreach ($name in $savedEnvironment.Keys) {
            [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name])
        }
    }
}
