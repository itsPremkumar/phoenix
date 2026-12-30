# Isolated SurrealDB test store helpers.
#
# Dot-source after Phoenix.Config.ps1, Phoenix.Console.ps1 and
# Phoenix.Surreal.ps1:
#
#   . (Join-Path $PSScriptRoot 'TestStore.ps1')
#
# The test store is a SECOND SurrealDB process bound to the configured host on a
# test-only port, with its data under %TEMP%\phoenix-test-store. It never touches the
# production store (its port comes from config/endpoints.json, its data lives
# under %APPDATA%\phoenix\surreal-data).

$script:TestStorePortEnv = 'PHOENIX_TEST_SURREAL_PORT'
$script:TestStoreUserEnv = 'PHOENIX_TEST_SURREAL_USER'
$script:TestStorePassEnv = 'PHOENIX_TEST_SURREAL_PASS'
$script:TestStoreEndpointEnv = 'PHOENIX_TEST_SURREAL_ENDPOINT'
$script:TestStoreDefaultPort = 18000

function Get-TestStorePort {
    $configuredPort = [Environment]::GetEnvironmentVariable($script:TestStorePortEnv)
    if (-not [string]::IsNullOrWhiteSpace($configuredPort)) {
        return [int]$configuredPort
    }
    $endpoints = $ExecutionContext.SessionState.PSVariable.Get('Endpoints')
    if ($null -ne $endpoints -and $null -ne $endpoints.Value -and
        $endpoints.Value.PSObject.Properties['test_surreal']) {
        return [int]$endpoints.Value.test_surreal
    }
    return $script:TestStoreDefaultPort
}

function Get-TestStoreAuthority {
    param([int]$Port = 0)
    if ($Port -le 0) { $Port = Get-TestStorePort }
    return "$($script:PhoenixHost):$Port"
}

# Tests read the ws:// form (PHOENIX_SURREAL_ENDPOINT and
# PHOENIX_TEST_SURREAL_ENDPOINT); /health is served over http on the same port.
function Get-TestStoreEndpoint {
    param([int]$Port = 0)
    return "ws://$(Get-TestStoreAuthority -Port $Port)"
}

function Get-TestStoreHealthUrl {
    param([int]$Port = 0)
    return "http://$(Get-TestStoreAuthority -Port $Port)/health"
}

function Get-TestStoreDataDirectory {
    param([int]$Port = 0)
    if ($Port -le 0) { $Port = Get-TestStorePort }
    $tempRoot = if (-not [string]::IsNullOrWhiteSpace($env:TEMP)) { $env:TEMP }
                elseif (-not [string]::IsNullOrWhiteSpace($env:TMP)) { $env:TMP }
                else { [System.IO.Path]::GetTempPath() }
    return Join-Path (Join-Path $tempRoot 'phoenix-test-store') ([string]$Port)
}

# ConvertTo-NativeArgumentString (quotes arguments for Start-Process) comes
# from powershell/shared/Phoenix.Surreal.ps1, dot-sourced before this file.

# Test-only credentials are optional. Both or neither: with neither, the store
# runs unauthenticated on loopback (it is never bound to a non-loopback host).
function Get-TestStoreCredentials {
    $username = [Environment]::GetEnvironmentVariable($script:TestStoreUserEnv)
    $password = [Environment]::GetEnvironmentVariable($script:TestStorePassEnv)
    if ([string]::IsNullOrWhiteSpace($username) -and [string]::IsNullOrWhiteSpace($password)) {
        return $null
    }
    if ([string]::IsNullOrWhiteSpace($username) -or [string]::IsNullOrWhiteSpace($password)) {
        throw "Set both $($script:TestStoreUserEnv) and $($script:TestStorePassEnv), or neither for an unauthenticated loopback store."
    }
    return [pscustomobject]@{ Username = $username; Password = $password }
}

function Test-TestStoreHealth {
    param([int]$Port = 0, [int]$TimeoutSeconds = 2)
    try {
        $response = Invoke-WebRequest -Uri (Get-TestStoreHealthUrl -Port $Port) -UseBasicParsing -TimeoutSec $TimeoutSeconds
        return ([int]$response.StatusCode -eq 200)
    }
    catch {
        return $false
    }
}

function Wait-TestStoreHealth {
    param([int]$Port = 0, $Process, [int]$TimeoutSeconds = 60)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if ($null -ne $Process) {
            $Process.Refresh()
            if ($Process.HasExited) { return $false }
        }
        if (Test-TestStoreHealth -Port $Port) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}

# A /health 200 only proves that *something* is listening. The test data is
# written by the pinned CLI and storage format, so verify that the listener
# identifies itself as SurrealDB at the pinned version before reusing it.
function Assert-TestStoreServerIdentity {
    param([int]$Port = 0)
    $versionUrl = "http://$(Get-TestStoreAuthority -Port $Port)/version"
    $reported = $null
    try {
        $response = Invoke-WebRequest -Uri $versionUrl -UseBasicParsing -TimeoutSec 2
        $reported = ConvertFrom-SurrealVersionText -Text ([string]$response.Content)
    }
    catch {
        $reported = $null
    }
    if ($null -eq $reported) {
        throw "Port $Port is in use but $versionUrl did not identify a SurrealDB server; refusing to reuse it as the test store."
    }
    if ($reported -ne $script:SurrealVersion) {
        throw "Port $Port is served by SurrealDB $reported, but Phoenix is pinned to $($script:SurrealVersion); stop that server or set PHOENIX_TEST_SURREAL_PORT to a free port."
    }
}

# The environment the test command must see. A $null value means "remove this
# variable": the production endpoint/path/credentials must not leak into the
# isolated run.
function Get-TestStoreEnvironment {
    param([Parameter(Mandatory = $true)]$Store)
    $values = [ordered]@{}
    $values['PHOENIX_SURREAL_ENDPOINT'] = $Store.Endpoint
    $values[$script:TestStoreEndpointEnv] = $Store.Endpoint
    $values['PHOENIX_SURREAL_PATH'] = $null
    if ($Store.Username) {
        $values.PHOENIX_SURREAL_USERNAME = $Store.Username
        $values.PHOENIX_SURREAL_PASSWORD = $Store.Password
    }
    else {
        $values.PHOENIX_SURREAL_USERNAME = $null
        $values.PHOENIX_SURREAL_PASSWORD = $null
    }
    return $values
}

# Applies Get-TestStoreEnvironment and returns the previous values so the
# caller can restore them (useful when the wrapper is dot-sourced).
function Set-TestStoreEnvironment {
    [CmdletBinding(SupportsShouldProcess)]
    [OutputType([hashtable])]
    param([Parameter(Mandatory = $true)]$Store)
    $values = Get-TestStoreEnvironment -Store $Store
    $saved = @{}
    foreach ($name in $values.Keys) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name)
        if ($PSCmdlet.ShouldProcess($name, 'Set environment variable')) {
            if ($null -eq $values[$name]) {
                [Environment]::SetEnvironmentVariable($name, $null)
            }
            else {
                Set-Item "Env:$name" $values[$name]
            }
        }
    }
    return $saved
}

function Restore-TestStoreEnvironment {
    param([Parameter(Mandatory = $true)][hashtable]$Saved)
    foreach ($name in $Saved.Keys) {
        if ($null -eq $Saved[$name]) {
            [Environment]::SetEnvironmentVariable($name, $null)
        }
        else {
            Set-Item "Env:$name" $Saved[$name]
        }
    }
}

# Stops exactly the process object the caller owns; never a process found by
# name or port.
function Stop-TestStoreProcess {
    param($Process)
    if ($null -eq $Process) { return }
    try { $Process.Refresh() } catch { return }
    if ($Process.HasExited) { return }
    $processId = $Process.Id
    Stop-Process -Id $processId -ErrorAction SilentlyContinue
    if (-not $Process.WaitForExit(10000)) {
        Stop-Process -Id $processId -Force -ErrorAction SilentlyContinue
        [void]$Process.WaitForExit(5000)
    }
}

function New-TestStoreRecord {
    param(
        [int]$Port,
        [string]$Endpoint,
        [string]$DataDirectory,
        $Process,
        [bool]$Started,
        $Auth,
        [string]$StdoutLog,
        [string]$StderrLog
    )

    return [pscustomobject]@{
        Port          = $Port
        Endpoint      = $Endpoint
        HealthUrl     = Get-TestStoreHealthUrl -Port $Port
        DataDirectory = $DataDirectory
        Process       = $Process
        Started       = $Started
        Username      = $(if ($Auth) { $Auth.Username } else { $null })
        Password      = $(if ($Auth) { $Auth.Password } else { $null })
        StdoutLog     = $StdoutLog
        StderrLog     = $StderrLog
    }
}

# Starts the test store, or reuses an instance already healthy on the port.
# Returns an object with Started = $true only when this call owns the process.
# DataDirectory defaults to the per-port test-store path; a caller that owns a
# disposable directory (e.g. a restore drill pointing at a copied data dir)
# can pass its own.
function Start-TestStore {
    [CmdletBinding()]
    param([int]$Port = 0, [int]$TimeoutSeconds = 60, [string]$DataDirectory = '')

    if ($Port -le 0) { $Port = Get-TestStorePort }
    if ($Port -lt 1 -or $Port -gt 65535) {
        throw "PHOENIX_TEST_SURREAL_PORT must be a TCP port in 1..65535, got $Port."
    }
    if ($Port -eq $script:SurrealPort) {
        throw "The test store must not use the production SurrealDB port ($($script:SurrealPort)) from config/endpoints.json."
    }

    $authority = Get-TestStoreAuthority -Port $Port
    $endpoint = Get-TestStoreEndpoint -Port $Port
    if ([string]::IsNullOrWhiteSpace($DataDirectory)) {
        $dataDirectory = Get-TestStoreDataDirectory -Port $Port
    }
    $credentials = Get-TestStoreCredentials
    $stdoutLog = Join-Path $dataDirectory 'surreal.stdout.log'
    $stderrLog = Join-Path $dataDirectory 'surreal.stderr.log'

    if (Test-PortListening -Authority $authority) {
        if (-not (Wait-TestStoreHealth -Port $Port -TimeoutSeconds 10)) {
            throw "Port $Port is in use but $(Get-TestStoreHealthUrl -Port $Port) does not answer; refusing to reuse it as the test store."
        }
        Assert-TestStoreServerIdentity -Port $Port
        Write-Info "Reusing the SurrealDB test store already listening on $authority."
        return New-TestStoreRecord -Port $Port -Endpoint $endpoint -DataDirectory $dataDirectory -Process $null -Started $false -Auth $credentials -StdoutLog $stdoutLog -StderrLog $stderrLog
    }

    $surrealExe = Resolve-SurrealExe
    if ($null -eq $surrealExe) {
        throw 'SurrealDB executable not found; install it with powershell/entrypoints/install-surrealdb.ps1.'
    }
    $commandPrefix = @(Get-SurrealCommandPrefix -SurrealExe $surrealExe)
    New-Item -ItemType Directory -Force -Path $dataDirectory | Out-Null

    $arguments = @()
    $arguments += $commandPrefix
    $arguments += @('start', '--bind', $authority, '--log', 'warn')
    if (-not $credentials) { $arguments += '--unauthenticated' }
    $arguments += "surrealkv://$dataDirectory"
    $argumentString = ConvertTo-NativeArgumentString -Arguments $arguments

    # The server reads root credentials from the environment (never argv).
    $savedServerCredentials = @{
        SURREAL_USER = [Environment]::GetEnvironmentVariable('SURREAL_USER')
        SURREAL_PASS = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
    }
    $process = $null
    try {
        if ($credentials) {
            $env:SURREAL_USER = $credentials.Username
            $env:SURREAL_PASS = $credentials.Password
        }
        else {
            $env:SURREAL_USER = $null
            $env:SURREAL_PASS = $null
        }
        Write-Info "Starting the SurrealDB test store on $authority (data: $dataDirectory)..."
        $process = Start-Process -FilePath $surrealExe `
            -ArgumentList $argumentString `
            -WorkingDirectory $script:RepoRoot `
            -WindowStyle Hidden `
            -RedirectStandardOutput $stdoutLog `
            -RedirectStandardError $stderrLog `
            -PassThru
    }
    finally {
        foreach ($name in @('SURREAL_USER', 'SURREAL_PASS')) {
            if ($null -eq $savedServerCredentials[$name]) {
                [Environment]::SetEnvironmentVariable($name, $null)
            }
            else {
                Set-Item "Env:$name" $savedServerCredentials[$name]
            }
        }
    }

    if (-not (Wait-TestStoreHealth -Port $Port -Process $process -TimeoutSeconds $TimeoutSeconds)) {
        $exitDetail = ''
        try {
            $process.Refresh()
            if ($process.HasExited) { $exitDetail = " (the process exited with code $($process.ExitCode))" }
        }
        catch { }
        Stop-TestStoreProcess -Process $process
        throw "The SurrealDB test store did not become healthy on $authority$exitDetail. See $stderrLog"
    }

    Write-Info "SurrealDB test store ready on $authority (PID $($process.Id))."
    return New-TestStoreRecord -Port $Port -Endpoint $endpoint -DataDirectory $dataDirectory -Process $process -Started $true -Auth $credentials -StdoutLog $stdoutLog -StderrLog $stderrLog
}

# Stops the store only when this wrapper started it; a reused store is left
# running for the next command.
function Stop-TestStore {
    param($Store)
    if ($null -eq $Store -or -not $Store.Started) { return }
    Stop-TestStoreProcess -Process $Store.Process
}

# ---------------------------------------------------------------------------
# Stale isolated-database cleanup
# ---------------------------------------------------------------------------
# Isolated test databases are named test_<pid>_<unix-nanos>_<sequence> by
# SurrealConfig::isolated_for_tests(). A database carries no creation
# timestamp, so the embedded creation time is the only age evidence: a test_*
# database whose name cannot be dated is kept. Every statement is issued in
# the test namespace only, and only names matching that exact pattern are
# removed, so the production namespace and the live phoenix database are out
# of reach.
$script:TestStoreNamespace = 'phoenix_test'
$script:StaleTestDatabaseAgeSeconds = 3600
$script:TestDatabaseNamePattern = '^test_\d+_(\d+)_\d+$'

# Runs one statement through `surreal sql` in the test namespace and returns
# its text output. No database is selected: selecting one would create it.
function Invoke-TestStoreSql {
    param(
        [Parameter(Mandatory = $true)][string]$SurrealExe,
        [Parameter(Mandatory = $true)][string]$Endpoint,
        [Parameter(Mandatory = $true)][string]$Query,
        [string]$Username = '',
        [string]$Password = ''
    )
    $arguments = @(Get-SurrealCommandPrefix -SurrealExe $SurrealExe) + @(
        'sql', '--endpoint', $Endpoint,
        '--namespace', $script:TestStoreNamespace,
        '--json', '--hide-welcome'
    )

    # Credentials go through the environment (the CLI reads SURREAL_USER and
    # SURREAL_PASS), never argv; an unauthenticated test store must not inherit
    # production credentials from the caller's shell.
    $saved = @{
        SURREAL_USER = [Environment]::GetEnvironmentVariable('SURREAL_USER')
        SURREAL_PASS = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
    }
    try {
        if ([string]::IsNullOrWhiteSpace($Username)) { $env:SURREAL_USER = $null }
        else { $env:SURREAL_USER = $Username }
        if ([string]::IsNullOrWhiteSpace($Password)) { $env:SURREAL_PASS = $null }
        else { $env:SURREAL_PASS = $Password }

        $previousPreference = $ErrorActionPreference
        try {
            # Native stderr becomes an error record under 'Stop'; capture it in
            # the output instead and decide from the exit code below.
            $ErrorActionPreference = 'Continue'
            $output = $Query | & $SurrealExe @arguments 2>&1 | Out-String
            $exitCode = $LASTEXITCODE
        }
        finally {
            $ErrorActionPreference = $previousPreference
        }
    }
    finally {
        foreach ($name in @('SURREAL_USER', 'SURREAL_PASS')) {
            if ($null -eq $saved[$name]) { [Environment]::SetEnvironmentVariable($name, $null) }
            else { Set-Item "Env:$name" $saved[$name] }
        }
    }
    if ($exitCode -ne 0) {
        throw "surreal sql failed against $Endpoint in namespace $($script:TestStoreNamespace) with exit code $exitCode"
    }
    return $output
}

# Returns the test_* database names older than MinimumAge. A name without the
# embedded creation time is never returned: its age cannot be proven.
function Get-StaleTestDatabaseNames {
    param(
        [string[]]$Names = @(),
        [TimeSpan]$MinimumAge = [TimeSpan]::FromSeconds($script:StaleTestDatabaseAgeSeconds)
    )
    $cutoffSeconds = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - [long]($MinimumAge.TotalSeconds)
    $stale = @()
    foreach ($name in $Names) {
        $match = [regex]::Match($name, $script:TestDatabaseNamePattern)
        if (-not $match.Success) { continue }
        $nanos = [double]$match.Groups[1].Value
        $createdSeconds = [long][math]::Floor($nanos / 1000000000)
        if ($createdSeconds -lt $cutoffSeconds) { $stale += $name }
    }
    return $stale
}

# Removes age-bounded test_* databases left in the test namespace by earlier
# runs, before a new run starts. A concurrently running run owns databases
# younger than MinimumAge, so they are never touched. -WhatIf previews the
# removals; the namespace is not a parameter on purpose.
function Remove-StaleTestDatabases {
    [CmdletBinding(SupportsShouldProcess = $true)]
    param(
        [Parameter(Mandatory = $true)][string]$Endpoint,
        [string]$SurrealExe = '',
        [string]$Username = '',
        [string]$Password = '',
        [TimeSpan]$MinimumAge = [TimeSpan]::FromSeconds($script:StaleTestDatabaseAgeSeconds)
    )
    $SurrealExe = Assert-SurrealExe -SurrealExe $SurrealExe
    $listing = Invoke-TestStoreSql -SurrealExe $SurrealExe -Endpoint $Endpoint -Query 'INFO FOR NS;' -Username $Username -Password $Password

    $databases = @()
    foreach ($line in ($listing -split "`r?`n")) {
        $trimmed = $line.Trim()
        if ($trimmed -notmatch '^[\[{]') { continue }
        $document = $trimmed | ConvertFrom-Json
        # Windows PowerShell returns a top-level JSON array as one Object[].
        $info = if ($document -is [System.Array]) { $document[0] } else { $document }
        if ($null -ne $info -and $null -ne $info.PSObject.Properties['databases']) {
            $databases += @($info.databases.PSObject.Properties.Name)
        }
    }

    $removed = @()
    foreach ($name in (Get-StaleTestDatabaseNames -Names $databases -MinimumAge $MinimumAge)) {
        if (-not $PSCmdlet.ShouldProcess("$($script:TestStoreNamespace)/$name", 'Remove stale isolated test database')) { continue }
        Invoke-TestStoreSql -SurrealExe $SurrealExe -Endpoint $Endpoint -Query "REMOVE DATABASE $name;" -Username $Username -Password $Password | Out-Null
        $removed += $name
    }
    if ($removed.Count -gt 0) {
        Write-Info "Reclaimed $($removed.Count) stale isolated test database(s) in $($script:TestStoreNamespace): $($removed -join ', ')"
    }
    return $removed
}
