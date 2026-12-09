# Shared SurrealDB helpers. Dot-source after Phoenix.Config.ps1 (uses
# $script:SurrealVersion/$script:SurrealPort and $script:RepoRoot) and
# Phoenix.Console.ps1 (Write-Info). Moved verbatim from setup.ps1, except
# Install-SurrealDB now resolves the installer via $script:RepoRoot at the
# canonical powershell/entrypoints/install-surrealdb.ps1 path.

function New-SecurePassword {
    $bytes = New-Object byte[] 32
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($bytes)
    [Convert]::ToBase64String($bytes).TrimEnd('=').Replace('+', '-').Replace('/', '_')
}

# Turns a ws://host:port endpoint into its host:port authority.
function Get-EndpointAuthority {
    param([string]$Endpoint)
    $authority = $Endpoint -replace '^[a-zA-Z0-9+.-]+://', ''
    return $authority.Split('/')[0]
}

# SurrealDB's CLI import/export speak HTTP; a ws(s):// endpoint selects an RPC
# path that refuses those operations. Convert it to http(s) and clear any path,
# query or fragment so the caller gets a bare origin.
function ConvertTo-SurrealHttpEndpoint {
    param([string]$Endpoint)
    $uri = $null
    if (-not [Uri]::TryCreate($Endpoint, [UriKind]::Absolute, [ref]$uri)) {
        throw "SurrealDB endpoint '$Endpoint' is not an absolute URI."
    }
    $builder = [UriBuilder]$uri
    $builder.Scheme = switch ($uri.Scheme) {
        'ws' { 'http' }
        'wss' { 'https' }
        default { $uri.Scheme }
    }
    $builder.Path = ''
    $builder.Query = ''
    $builder.Fragment = ''
    return $builder.Uri.AbsoluteUri.TrimEnd('/')
}

# True when the endpoint names this machine. Only a loopback endpoint can be
# served by a server this script starts; a remote one is somebody else's job.
function Test-LoopbackEndpoint {
    param([string]$Endpoint)
    $authority = Get-EndpointAuthority -Endpoint $Endpoint
    $hostName = $authority.Split(':')[0].Trim('[', ']')
    return ($hostName -in @('127.0.0.1', 'localhost', '::1', '0.0.0.0'))
}

function Test-PortListening {
    param([string]$Authority, [int]$TimeoutMs = 400)
    $parts = $Authority.Split(':')
    $hostName = $parts[0]
    $port = if ($parts.Count -gt 1) { [int]$parts[1] } else { $script:SurrealPort }
    try {
        $client = New-Object System.Net.Sockets.TcpClient
        $async = $client.BeginConnect($hostName, $port, $null, $null)
        if (-not $async.AsyncWaitHandle.WaitOne($TimeoutMs)) { $client.Close(); return $false }
        $client.EndConnect($async)
        $client.Close()
        return $true
    }
    catch {
        return $false
    }
}

# ---------------------------------------------------------------------------
# SurrealDB
# ---------------------------------------------------------------------------
# The pinned component under the user profile is the only supported source of
# the SurrealDB database binary. Other copies (Program Files, LocalAppData,
# PATH) may be a different version, and the storage format is not safe to run
# across an unpinned version.
function Get-SurrealComponentRoot {
    # Environment roots are unset on pwsh/Linux; Join-Path throws on an empty
    # path under ErrorActionPreference=Stop, so resolve only when it can exist.
    if ([string]::IsNullOrWhiteSpace($env:USERPROFILE)) { return $null }
    return (Join-Path $env:USERPROFILE ".surrealdb\components\db\$($script:SurrealVersion)")
}

function Resolve-SurrealExe {
    $dbRoot = Get-SurrealComponentRoot
    if (-not $dbRoot) { return $null }
    foreach ($name in @('surreal-db.exe', 'surreal.exe')) {
        $candidate = Join-Path $dbRoot $name
        if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
    }
    return $null
}

# SurrealDB releases have shipped both a dedicated `surreal-db.exe` and the
# `surreal.exe` umbrella CLI. The umbrella CLI reports its CLI version for
# `--version`, while `db --version` reports the actual database version. Probe
# the command itself instead of guessing from the filename.
function Get-SurrealCommandPrefix {
    param([string]$SurrealExe)
    try {
        $databaseVersion = (& $SurrealExe db --version 2>&1 | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $databaseVersion -match '\d+\.\d+') {
            return @('db')
        }
    }
    catch {
        # Dedicated database binaries expose `start`, `sql`, and `--version`
        # directly; fall through to validate that command layout.
    }

    try {
        $databaseVersion = (& $SurrealExe --version 2>&1 | Out-String).Trim()
        $startHelp = (& $SurrealExe start --help 2>&1 | Out-String)
        if ($LASTEXITCODE -eq 0 -and $databaseVersion -match '\d+\.\d+' -and
            $startHelp -match '(?i)usage:\s+.*start') {
            return @()
        }
    }
    catch {
        # Report a useful error below when neither supported layout works.
    }

    throw "Unable to determine the SurrealDB CLI command layout for '$SurrealExe'."
}

# Version output is free text ("4.0.1 for windows on x86_64"), so parse the
# version tokens and compare them exactly: a substring match would accept
# 4.0.10 (or 4.0.1-beta) as satisfying the 4.0.1 pin.
function Get-SurrealVersionTokens {
    param([string]$Text)
    $pattern = '(?<![\d.])\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?![\d.])'
    return @([regex]::Matches([string]$Text, $pattern) | ForEach-Object { $_.Value })
}

# Parses the body of SurrealDB's HTTP /version response ("surrealdb-4.0.1").
# Returns $null when the response is not exactly one SurrealDB version string.
function ConvertFrom-SurrealVersionText {
    param([string]$Text)
    $options = [System.Text.RegularExpressions.RegexOptions]::IgnoreCase
    $match = [regex]::Match(([string]$Text).Trim(), '^surrealdb-(?<version>\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)$', $options)
    if (-not $match.Success) { return $null }
    return $match.Groups['version'].Value
}

function Test-SurrealVersion {
    param([string]$SurrealExe, [string]$Version)
    if ([string]::IsNullOrWhiteSpace($SurrealExe) -or [string]::IsNullOrWhiteSpace($Version)) { return $false }
    try {
        $prefix = Get-SurrealCommandPrefix -SurrealExe $SurrealExe
        $output = (& $SurrealExe @prefix --version 2>&1 | Out-String).Trim()
        if ($LASTEXITCODE -ne 0) { return $false }
        return ((Get-SurrealVersionTokens -Text $output) -contains $Version.Trim())
    }
    catch {
        return $false
    }
}

# Resolves the pinned CLI (or verifies an explicit override) and fails closed
# with an actionable message. setup.ps1 keeps using Resolve-SurrealExe directly
# because it can install a missing component.
function Assert-SurrealExe {
    param([string]$SurrealExe)
    if ([string]::IsNullOrWhiteSpace($SurrealExe)) { $SurrealExe = Resolve-SurrealExe }
    if ([string]::IsNullOrWhiteSpace($SurrealExe)) {
        throw "SurrealDB $($script:SurrealVersion) is not installed under $(Get-SurrealComponentRoot). Install it with powershell/entrypoints/install-surrealdb.ps1 -Version $($script:SurrealVersion)."
    }
    if (-not (Test-SurrealVersion -SurrealExe $SurrealExe -Version $script:SurrealVersion)) {
        throw "SurrealDB at '$SurrealExe' is not the pinned version $($script:SurrealVersion). Install the pinned component with powershell/entrypoints/install-surrealdb.ps1 -Version $($script:SurrealVersion) or point SURREAL_CLI at a matching binary."
    }
    return $SurrealExe
}

function Install-SurrealDB {
    param([string]$Version)
    $installer = Join-Path $script:RepoRoot 'powershell/entrypoints/install-surrealdb.ps1'
    if (-not (Test-Path -LiteralPath $installer)) {
        throw "SurrealDB $Version is required but powershell/entrypoints/install-surrealdb.ps1 is missing from the checkout."
    }
    Write-Info "Installing SurrealDB $Version (this downloads the official pinned installer)..."
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $installer -Version $Version
    if ($LASTEXITCODE -ne 0) {
        throw "The SurrealDB installer failed with exit code $LASTEXITCODE."
    }
}

# Signs in with the configured credentials. A server that is up but rejects the
# credentials is worse than one that is down, because Phoenix reports it as a
# generic connection failure much later.
function Test-SurrealAuth {
    param([string]$SurrealExe, [string]$Endpoint, [string]$Username, [string]$Password,
          [string]$Namespace, [string]$Database)
    if ([string]::IsNullOrEmpty($Username) -or [string]::IsNullOrEmpty($Password)) {
        return $true
    }
    # The password reaches the child through SURREAL_PASS, never argv: the
    # process command line is readable by every local user.
    $savedPassword = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
    try {
        [Environment]::SetEnvironmentVariable('SURREAL_PASS', $Password)
        $prefix = Get-SurrealCommandPrefix -SurrealExe $SurrealExe
        $probe = 'RETURN 1;' | & $SurrealExe @prefix sql `
            --endpoint $Endpoint `
            --username $Username `
            --namespace $Namespace `
            --database $Database 2>&1
        if ($LASTEXITCODE -ne 0) {
            # Keep the probe quiet on success but never lose why it failed.
            Write-Verbose "SurrealDB auth probe failed with exit code $LASTEXITCODE`: $($probe -join ' ')"
            return $false
        }
        return $true
    }
    catch {
        return $false
    }
    finally {
        [Environment]::SetEnvironmentVariable('SURREAL_PASS', $savedPassword)
    }
}

# Start-Process joins -ArgumentList with spaces and does not quote entries.
# Quote any argument that contains whitespace (paths commonly do), so a
# datastore URI stays one argument.
function ConvertTo-NativeArgumentString {
    param([string[]]$Arguments)
    $quoted = foreach ($argument in $Arguments) {
        if ($argument -match '[\s"]') {
            '"' + ($argument -replace '"', '\"') + '"'
        }
        else {
            $argument
        }
    }
    return ($quoted -join ' ')
}

# Builds the `start` arguments. The datastore is always an explicit
# surrealkv:// URI: SurrealDB reads a bare filesystem path as a relative
# datastore name and silently opens a different store.
function Get-SurrealStartArguments {
    param([string[]]$Prefix = @(), [string]$Authority, [string]$DataPath)
    if ([string]::IsNullOrWhiteSpace($DataPath)) { throw 'A SurrealDB datastore path is required.' }
    $arguments = @($Prefix) + @('start', '--bind', $Authority)
    $arguments += 'surrealkv://' + ($DataPath -replace '\\', '/')
    return $arguments
}

# One `is-ready` probe. SurrealDB writes connection failures to stderr, which
# Windows PowerShell turns into a terminating error while
# $ErrorActionPreference is Stop, so the probe owns that error.
function Test-SurrealReady {
    param([string]$SurrealExe, [string[]]$Prefix = @(), [string]$Endpoint)
    try {
        $output = (& $SurrealExe @Prefix is-ready --endpoint $Endpoint 2>&1 | Out-String).Trim()
        if ($LASTEXITCODE -eq 0) { return $true }
        Write-Verbose "SurrealDB is-ready probe failed (exit $LASTEXITCODE): $output"
        return $false
    }
    catch {
        Write-Verbose "SurrealDB is-ready probe failed: $($_.Exception.Message)"
        return $false
    }
}

function Start-SurrealServer {
    param([string]$SurrealExe, [string]$Authority, [string]$Username, [string]$Password,
          [string]$DataPath)
    $prefix = @(Get-SurrealCommandPrefix -SurrealExe $SurrealExe)
    $arguments = @(Get-SurrealStartArguments -Prefix $prefix -Authority $Authority -DataPath $DataPath)
    $argumentString = ConvertTo-NativeArgumentString -Arguments $arguments

    Write-Info "Starting SurrealDB on $Authority (data: $DataPath)..."

    # The SurrealDB launcher reads its root credentials from the environment.
    # Windows PowerShell 5.1 has no `Start-Process -Environment`, so the
    # variables are set for the child process only and restored afterwards.
    # Passing the password as an argument instead would put it in the process
    # list, where every local user could read it.
    $saved = @{
        SURREAL_PASS = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
        SURREAL_USER = [Environment]::GetEnvironmentVariable('SURREAL_USER')
        SURREAL_LOG  = [Environment]::GetEnvironmentVariable('SURREAL_LOG')
    }
    $process = $null
    try {
        if ($Password) { $env:SURREAL_PASS = $Password } else { Remove-Item Env:SURREAL_PASS -ErrorAction SilentlyContinue }
        if ($Username) { $env:SURREAL_USER = $Username } else { Remove-Item Env:SURREAL_USER -ErrorAction SilentlyContinue }
        $env:SURREAL_LOG = 'warn'
        $process = Start-Process -FilePath $SurrealExe `
            -ArgumentList $argumentString `
            -WorkingDirectory $RepoRoot `
            -WindowStyle Hidden `
            -PassThru
    }
    finally {
        foreach ($name in @('SURREAL_PASS', 'SURREAL_USER', 'SURREAL_LOG')) {
            if ($null -eq $saved[$name]) {
                Remove-Item "Env:$name" -ErrorAction SilentlyContinue
            }
            else {
                Set-Item "Env:$name" $saved[$name]
            }
        }
    }

    # A TCP socket only proves that something bound the port; `is-ready` proves
    # the SurrealDB server accepts connections. Sixty half-second attempts keep
    # the wait bounded at 30 seconds.
    $endpoint = "ws://$Authority"
    for ($i = 0; $i -lt 60; $i++) {
        if ($null -ne $process) {
            $process.Refresh()
            if ($process.HasExited) {
                Write-Verbose "SurrealDB exited with code $($process.ExitCode) before becoming ready."
                return $false
            }
        }
        if (Test-SurrealReady -SurrealExe $SurrealExe -Prefix $prefix -Endpoint $endpoint) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}
