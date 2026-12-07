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
function Resolve-SurrealExe {
    # Environment roots are unset on pwsh/Linux; Join-Path throws on an empty
    # path under ErrorActionPreference=Stop, so only build candidates that can
    # exist on this platform.
    $candidates = @()
    $dbRoot = $null
    if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        $dbRoot = Join-Path $env:USERPROFILE ".surrealdb\components\db\$($script:SurrealVersion)"
        $candidates += (Join-Path $dbRoot 'surreal-db.exe')
    }
    if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $candidates += (Join-Path $env:ProgramFiles 'SurrealDB\surreal.exe')
    }
    if (-not [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        $candidates += (Join-Path $env:LOCALAPPDATA 'SurrealDB\surreal.exe')
    }
    if ($dbRoot) {
        $candidates += (Join-Path $dbRoot 'surreal.exe')
    }
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) { return $candidate }
    }
    foreach ($name in @('surreal-db.exe', 'surreal.exe')) {
        $command = Get-Command $name -ErrorAction SilentlyContinue
        if ($command) { return $command.Source }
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

function Test-SurrealVersion {
    param([string]$SurrealExe, [string]$Version)
    $prefix = Get-SurrealCommandPrefix -SurrealExe $SurrealExe
    $output = (& $SurrealExe @prefix --version 2>&1 | Out-String).Trim()
    return ($LASTEXITCODE -eq 0 -and $output -like "*$Version*")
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
    try {
        $prefix = Get-SurrealCommandPrefix -SurrealExe $SurrealExe
        $probe = 'RETURN 1;' | & $SurrealExe @prefix sql `
            --endpoint $Endpoint `
            --username $Username `
            --password $Password `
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
}

function Start-SurrealServer {
    param([string]$SurrealExe, [string]$Authority, [string]$Username, [string]$Password,
          [string]$DataPath)
    $arguments = @()
    $arguments += Get-SurrealCommandPrefix -SurrealExe $SurrealExe
    $arguments += @('start', '--bind', $Authority)
    $arguments += $DataPath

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
    try {
        if ($Password) { $env:SURREAL_PASS = $Password } else { Remove-Item Env:SURREAL_PASS -ErrorAction SilentlyContinue }
        if ($Username) { $env:SURREAL_USER = $Username } else { Remove-Item Env:SURREAL_USER -ErrorAction SilentlyContinue }
        $env:SURREAL_LOG = 'warn'
        Start-Process -FilePath $SurrealExe `
            -ArgumentList $arguments `
            -WorkingDirectory $RepoRoot `
            -WindowStyle Hidden | Out-Null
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

    for ($i = 0; $i -lt 60; $i++) {
        if (Test-PortListening -Authority $Authority) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}
