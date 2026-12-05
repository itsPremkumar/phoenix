#!/usr/bin/env pwsh
<#
.SYNOPSIS
  One-command local PC setup for Phoenix (frontend + backend + standalone SurrealDB).
.DESCRIPTION
  Sets up Phoenix from source on Windows with zero external database installation:
    1. Verifies Rust (cargo), Node.js, and pnpm
    2. Copies .env.example and phoenix.toml.example if missing
    3. Installs and builds the frontend (frontend/dist)
    4. Installs the SurrealDB version pinned in config/versions.json when it
       is missing or the wrong version
    5. Makes sure a SurrealDB server is listening for the configured endpoint
    6. Builds and installs phoenix-cli
    7. Creates the workspace roots the security jail is configured with
    8. Runs `phoenix doctor`
    9. Optionally installs the always-on service and launches Phoenix on its
       configured URL (config/endpoints.json)

  THE BUILD RUNS IN A SHORT, SPACE-FREE TARGET DIRECTORY. This is not a
  preference, it is a requirement on Windows. Cargo hands rustc one --extern
  and one -L argument per dependency, and every one of those is an absolute
  path into the target directory. When the checkout path contains a space
  each of those paths has to be quoted, which is what pushed the rustc
  invocation for phoenix-subagents to 44,105 characters. Windows caps a
  process command line at 32,767 characters, so the build died with
  "The filename or extension is too long. (os error 206)" and nothing was
  ever installed. A short, space-free target directory keeps every
  invocation under the limit.

.PARAMETER NoLaunch
  Set up everything but do not install or start the always-on service.
.PARAMETER SkipFrontend
  Do not install or build the frontend.
.PARAMETER SkipSurrealDB
  Do not install or start SurrealDB. Use this when Phoenix is pointed at a
  SurrealDB server that somebody else runs.
.PARAMETER NoBuild
  Do not build the frontend or the backend. Use this to only (re)run the
  database and service steps.
.EXAMPLE
  .\setup.ps1
.EXAMPLE
  .\setup.ps1 -NoLaunch
.EXAMPLE
  .\setup.ps1 -SkipFrontend
#>
[CmdletBinding()]
param(
    [switch]$NoLaunch,
    [switch]$SkipFrontend,
    [switch]$SkipSurrealDB,
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'

# Restore standard Windows profile locations for scheduled or sandboxed shells
# that omit these inherited variables. This is process-local; it does not edit
# machine/user environment settings or operator configuration.
if (-not $env:USERPROFILE) {
    $env:USERPROFILE = [Environment]::GetFolderPath([Environment+SpecialFolder]::UserProfile)
}
if (-not $env:APPDATA) {
    $env:APPDATA = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
}
if (-not $env:LOCALAPPDATA) {
    $env:LOCALAPPDATA = [Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)
}
if (-not $env:ProgramFiles) {
    $env:ProgramFiles = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFiles)
}

$RepoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
. (Join-Path $RepoRoot 'scripts/config.ps1')
Set-Location $RepoRoot

# Restore the standard executable/script suffixes for this setup process. Some
# managed Windows environments replace PATHEXT (this host only exposed .CPL),
# which makes Get-Command and subsequent native tool invocations miss .exe,
# .cmd, and .bat tools even when their directories are on PATH.
$pathExtensions = @($env:PATHEXT -split ';' | Where-Object { $_ })
foreach ($extension in @('.COM', '.EXE', '.BAT', '.CMD')) {
    if ($pathExtensions -notcontains $extension) {
        $pathExtensions += $extension
    }
}
$env:PATHEXT = $pathExtensions -join ';'

# Rustup installs Cargo under the user's profile. Scheduled tasks and child
# PowerShell processes do not always inherit a freshly updated user PATH, so
# resolve the standard install location before declaring the tool missing.
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
$cargoExe = Join-Path $cargoBin 'cargo.exe'
if ((Test-Path -LiteralPath $cargoExe -PathType Leaf) -and
    -not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $env:Path = "$cargoBin;$env:Path"
}

# Versions and endpoints come from the shared configuration. Keep in step with
# the SurrealDB version the storage crate is pinned to; the sidecar rejects
# any other one.
$DefaultSurrealEndpoint = Get-SurrealUrl
$DefaultSurrealNamespace = 'phoenix'
$DefaultSurrealDatabase = 'phoenix'

function Write-Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Write-Ok($msg) { Write-Host "    [ok] $msg" -ForegroundColor Green }
function Write-Info($msg) { Write-Host "    $msg" -ForegroundColor DarkGray }
function Write-Note($msg) { Write-Host "    $msg" -ForegroundColor Yellow }
function Write-Fail($msg) { Write-Host "    $msg" -ForegroundColor Red }

function Require-Tool($name, $hint) {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) {
        Write-Fail "Missing required tool '$name'."
        Write-Host "    $hint" -ForegroundColor DarkGray
        exit 1
    }
}

# ---------------------------------------------------------------------------
# Small helpers for reading the two configuration files this script touches.
# ---------------------------------------------------------------------------

# Reads one scalar out of a TOML table. Deliberately small: it understands
# exactly the shapes setup.ps1 needs and never guesses.
function Get-TomlString {
    param([string]$Path, [string]$Section, [string]$Key, [string]$Default = '')
    if (-not (Test-Path -LiteralPath $Path)) { return $Default }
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
    return $Default
}

# Reads a single-line array of strings out of a TOML table.
function Get-TomlStringArray {
    param([string]$Path, [string]$Section, [string]$Key)
    $result = @()
    if (-not (Test-Path -LiteralPath $Path)) { return $result }
    $inSection = $false
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if ($trimmed -match '^\[.+\]$') {
            $inSection = ($trimmed -eq "[$Section]")
            continue
        }
        if (-not $inSection) { continue }
        if ($trimmed -match "^$([regex]::Escape($Key))\s*=\s*\[(.*)\]\s*$") {
            $inner = $Matches[1]
            foreach ($item in ($inner -split ',')) {
                $clean = $item.Trim().Trim('"').Trim("'")
                if ($clean) { $result += $clean }
            }
        }
    }
    return $result
}

# Reads one value out of a .env file. The process environment wins, exactly
# like Phoenix's own dotenv loader does.
# Expand ${VAR} placeholders (the form used by Phoenix secret references).
# Unset variables are left as-is so the caller reports a clear path error.
function Expand-PhoenixVariables {
    param([string]$Value)
    if (-not $Value) { return $Value }
    return [regex]::Replace($Value, '\$\{([^}]+)\}', {
        param($match)
        $name = $match.Groups[1].Value
        $found = [Environment]::GetEnvironmentVariable($name)
        if ($null -eq $found) { $match.Value } else { $found }
    })
}

function Get-DotEnvValue {
    param([string]$Name, [string]$Path)
    $fromProcess = [Environment]::GetEnvironmentVariable($Name)
    if ($fromProcess) { return $fromProcess }
    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if (-not $trimmed -or $trimmed.StartsWith('#')) { continue }
        if ($trimmed -notmatch "^$([regex]::Escape($Name))\s*=\s*(.*)$") { continue }
        $value = $Matches[1].Trim()
        if ($value.Length -ge 2 -and $value.StartsWith('"') -and $value.EndsWith('"')) {
            $value = $value.Substring(1, $value.Length - 2)
        }
        elseif ($value.Length -ge 2 -and $value.StartsWith("'") -and $value.EndsWith("'")) {
            $value = $value.Substring(1, $value.Length - 2)
        }
        return $value
    }
    return ''
}

# Writes one value into a .env file, replacing the key when it is already
# there and appending it otherwise.
#
# The file is written as UTF-8 without a byte order mark on purpose. Windows
# PowerShell 5.1's `Set-Content -Encoding utf8` adds a BOM, and Phoenix's .env
# parser does not strip one: the first key in the file would silently become
# an unknown name and its value would be lost.
function Set-DotEnvValue {
    param([string]$Name, [string]$Value, [string]$Path)
    $lines = @()
    if (Test-Path -LiteralPath $Path) { $lines = @(Get-Content -LiteralPath $Path) }
    $replaced = $false
    $updated = foreach ($line in $lines) {
        if ($line -match "^\s*$([regex]::Escape($Name))\s*=") {
            $replaced = $true
            "$Name=$Value"
        }
        else { $line }
    }
    if (-not $replaced) { $updated = @($updated) + "$Name=$Value" }
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $absolute = if ([System.IO.Path]::IsPathRooted($Path)) { $Path } else { Join-Path $RepoRoot $Path }
    [System.IO.File]::WriteAllLines($absolute, [string[]]$updated, $utf8NoBom)
}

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
# The build target directory. See the note in the synopsis: this has to be
# short and free of spaces or the build cannot finish on Windows.
# ---------------------------------------------------------------------------
function Resolve-BuildTargetDir {
    $candidates = @(
        (Join-Path $RepoRoot 'target'),
        # A short, space-free path at the drive root is the reliable fallback
        # on Windows accounts whose username (and therefore TEMP) has spaces.
        (Join-Path $env:SystemDrive 'phoenix-target'),
        $script:TargetDir
    )
    foreach ($candidate in $candidates) {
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
           "Tried: " + ($candidates -join ', ') + ". Set PHOENIX_TARGET_DIR to one and retry.")
}

# How many crates may be compiled at the same time.
#
# The release profile optimizes with `codegen-units = 1`, and optimizing a
# crate this size peaks at roughly 2 GB of LLVM memory. On a small machine
# two of those at once exhaust the page file and the build is killed without a
# compile error: the Windows event log shows "Windows successfully diagnosed
# a low virtual memory condition" and cargo simply stops. The build then
# looks like a mysterious crash rather than an out-of-memory kill.
#
# So the job count follows the memory, not the core count. Two gigabytes are
# reserved for the desktop and the toolchain itself, and each concurrent
# compile is given two and a half.
function Get-SafeJobCount {
    $ramBytes = 0
    try {
        $computer = Get-CimInstance Win32_ComputerSystem
        $ramBytes = [double]$computer.TotalPhysicalMemory
    }
    catch {
        $ramBytes = 0
    }
    if ($ramBytes -le 0) { return 1 }
    $ramGb = $ramBytes / 1GB
    $jobs = [int][Math]::Floor(($ramGb - 2) / 2.5)
    if ($jobs -lt 1) { $jobs = 1 }
    if ($jobs -gt 16) { $jobs = 16 }
    return $jobs
}

# ---------------------------------------------------------------------------
# SurrealDB
# ---------------------------------------------------------------------------
function Resolve-SurrealExe {
    $dbRoot = Join-Path $env:USERPROFILE ".surrealdb\components\db\$($script:SurrealVersion)"
    $candidates = @(
        (Join-Path $dbRoot 'surreal-db.exe'),
        (Join-Path $env:ProgramFiles 'SurrealDB\surreal.exe'),
        (Join-Path $env:LOCALAPPDATA 'SurrealDB\surreal.exe'),
        (Join-Path $dbRoot 'surreal.exe')
    )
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
    $installer = Join-Path $RepoRoot 'install-surrealdb.ps1'
    if (-not (Test-Path -LiteralPath $installer)) {
        throw "SurrealDB $Version is required but install-surrealdb.ps1 is missing from the checkout."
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
        'RETURN 1;' | & $SurrealExe @prefix sql `
            --endpoint $Endpoint `
            --username $Username `
            --password $Password `
            --namespace $Namespace `
            --database $Database 2>&1 | Out-Null
        return ($LASTEXITCODE -eq 0)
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

# ---------------------------------------------------------------------------

Write-Step "Checking prerequisites"
Require-Tool "cargo" "Install Rust via: winget install Rustlang.Rustup"
if (-not $SkipFrontend -and -not $NoBuild) {
    Require-Tool "node" "Install Node.js 24+ via: winget install OpenJS.NodeJS.LTS"
    if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
        if (Get-Command corepack -ErrorAction SilentlyContinue) {
            Write-Host "    Enabling pnpm via corepack..." -ForegroundColor DarkGray
            corepack enable pnpm
        }
        else {
            Require-Tool "pnpm" "Install pnpm via: npm install -g pnpm"
        }
    }
}
if ($SkipFrontend -or $NoBuild) {
    Write-Ok "cargo is available (the frontend was skipped)"
}
else {
    Write-Ok "cargo, node and pnpm are available"
}

Write-Step "Bootstrapping local configuration files"
$configs = @(
    @{ Example = ".env.example"; Target = ".env" },
    @{ Example = "phoenix.toml.example"; Target = "phoenix.toml" }
)
foreach ($c in $configs) {
    if (-not (Test-Path $c.Target)) {
        Copy-Item $c.Example $c.Target
        Write-Ok "Created $($c.Target) from $($c.Example)"
    }
    else {
        Write-Info "Keeping existing $($c.Target)"
    }
}

# The operator model configuration lives in Phoenix home: the one file
# operators edit for provider/default-model/budget choices.
$operatorHome = if ($env:PHOENIX_HOME) { $env:PHOENIX_HOME }
    elseif ($env:APPDATA) { Join-Path $env:APPDATA 'phoenix' }
    else { Join-Path $HOME '.config/phoenix' }
New-Item -ItemType Directory -Force -Path $operatorHome | Out-Null
$operatorTarget = Join-Path $operatorHome 'operator.toml'
if (-not (Test-Path $operatorTarget)) {
    Copy-Item 'config/operator/models.example.toml' $operatorTarget
    Write-Ok "Created $operatorTarget from config/operator/models.example.toml"
}
else {
    Write-Info "Keeping existing $operatorTarget"
}

# The security jail refuses to open a root that does not exist, and `phoenix
# doctor` reports that as a hard failure. Create every configured root.
$workspaceRoots = Get-TomlStringArray -Path 'phoenix.toml' -Section 'security' -Key 'workspace_roots'
foreach ($root in $workspaceRoots) {
    if (-not $root) { continue }
    if (-not (Test-Path -LiteralPath $root)) {
        New-Item -ItemType Directory -Force -Path $root | Out-Null
        Write-Ok "Created workspace root '$root'"
    }
}

# An agent with no provider credential answers nothing. Say so now rather than
# letting the first run fail with an opaque authentication error.
$openRouterKey = Get-DotEnvValue -Name 'OPENROUTER_API_KEY' -Path '.env'
if (-not $openRouterKey) {
    Write-Note "OPENROUTER_API_KEY is empty in .env. The agent cannot reach a model until you fill it in."
    Write-Host "    Get a free key at https://openrouter.ai/keys and put it in .env:" -ForegroundColor DarkGray
    Write-Host "      OPENROUTER_API_KEY=<your-openrouter-key>" -ForegroundColor DarkGray
}

# ---------------------------------------------------------------------------
# SurrealDB
# ---------------------------------------------------------------------------
$configEndpoint = Get-TomlString -Path 'phoenix.toml' -Section 'database.surreal' -Key 'endpoint' -Default $DefaultSurrealEndpoint
$configUsername = Get-TomlString -Path 'phoenix.toml' -Section 'database.surreal' -Key 'username' -Default 'root'
$configPasswordRaw = Get-TomlString -Path 'phoenix.toml' -Section 'database.surreal' -Key 'password'
$configNamespace = Get-TomlString -Path 'phoenix.toml' -Section 'database.surreal' -Key 'namespace' -Default $DefaultSurrealNamespace
$configDatabase = Get-TomlString -Path 'phoenix.toml' -Section 'database.surreal' -Key 'database' -Default $DefaultSurrealDatabase
$configPath = Get-TomlString -Path 'phoenix.toml' -Section 'database.surreal' -Key 'path'

$surrealPassword = ''
if ($configPasswordRaw -like 'env:*') {
    $surrealPassword = Get-DotEnvValue -Name ($configPasswordRaw.Substring(4)) -Path '.env'
}
elseif ($configPasswordRaw -like 'file:*') {
    # Secret paths may use portable placeholders such as ${APPDATA}. Resolve
    # them before probing the file, otherwise the literal name fails Test-Path
    # and setup silently falls back to a freshly generated password.
    $secretFile = Expand-PhoenixVariables -Value $configPasswordRaw.Substring(5)
    $secretFile = [Environment]::ExpandEnvironmentVariables($secretFile)
    if (Test-Path -LiteralPath $secretFile) {
        $surrealPassword = (Get-Content -LiteralPath $secretFile -Raw).Trim()
    }
}
elseif ($configPasswordRaw) {
    $surrealPassword = $configPasswordRaw
}
if ($configPasswordRaw -and -not $surrealPassword) {
    throw "The SurrealDB password configured in phoenix.toml could not be resolved. Refusing to generate a different password that the agent cannot use."
}
if (-not $surrealPassword) {
    $surrealPassword = Get-DotEnvValue -Name 'PHOENIX_SURREAL_PASSWORD' -Path '.env'
}

if (-not $SkipSurrealDB) {
    Write-Step "Preparing SurrealDB"
    $surrealExe = Resolve-SurrealExe
    if (-not $surrealExe -or -not (Test-SurrealVersion -SurrealExe $surrealExe -Version $SurrealVersion)) {
        if ($surrealExe) {
            $found = (& $surrealExe db --version 2>&1 | Out-String).Trim()
            Write-Note "Found SurrealDB but it is not $SurrealVersion ($found)."
        }
        Install-SurrealDB -Version $SurrealVersion
        $surrealExe = Resolve-SurrealExe
        if (-not $surrealExe) {
            throw "SurrealDB $SurrealVersion was installed but surreal.exe could not be found."
        }
        Write-Ok "SurrealDB $SurrealVersion is installed at $surrealExe"
    }
    else {
        Write-Ok "SurrealDB $SurrealVersion is installed at $surrealExe"
    }

    if ($configEndpoint) {
        $authority = Get-EndpointAuthority -Endpoint $configEndpoint
        $isLoopback = Test-LoopbackEndpoint -Endpoint $configEndpoint
        if (-not $isLoopback) {
            Write-Info "phoenix.toml points at the remote SurrealDB endpoint $configEndpoint."
            Write-Info "This script does not start remote servers; make sure that server is running."
            if (-not (Test-SurrealAuth -SurrealExe $surrealExe -Endpoint $configEndpoint -Username $configUsername `
                        -Password $surrealPassword -Namespace $configNamespace -Database $configDatabase)) {
                throw "The remote SurrealDB server at $configEndpoint rejected the configured credentials."
            }
            Write-Ok "The remote SurrealDB server accepted the configured credentials"
        }
        elseif (Test-PortListening -Authority $authority) {
            Write-Ok "A SurrealDB server is already listening on $authority"
            if (-not (Test-SurrealAuth -SurrealExe $surrealExe -Endpoint $configEndpoint -Username $configUsername `
                        -Password $surrealPassword -Namespace $configNamespace -Database $configDatabase)) {
                throw ("A SurrealDB server is listening on $authority but it rejected the credentials in " +
                       "phoenix.toml. Stop that server, or point phoenix.toml at the server that holds your data.")
            }
            Write-Ok "The configured credentials were accepted"
        }
        else {
            if (-not $surrealPassword) {
                $surrealPassword = New-SecurePassword
                Set-DotEnvValue -Name 'PHOENIX_SURREAL_PASSWORD' -Value $surrealPassword -Path '.env'
                Write-Ok "Generated a SurrealDB password and stored it in .env as PHOENIX_SURREAL_PASSWORD"
                Write-Note "Set `password = \"env:PHOENIX_SURREAL_PASSWORD\"` under [database.surreal] in phoenix.toml."
            }
            $dataPath = if ($configPath) { $configPath } else { Join-Path $RepoRoot 'phoenix.surrealdb' }
            if (-not (Start-SurrealServer -SurrealExe $surrealExe -Authority $authority -Username $configUsername `
                        -Password $surrealPassword -DataPath $dataPath)) {
                throw "SurrealDB did not start listening on $authority."
            }
            Write-Ok "SurrealDB is listening on $authority"
            if (-not (Test-SurrealAuth -SurrealExe $surrealExe -Endpoint $configEndpoint -Username $configUsername `
                        -Password $surrealPassword -Namespace $configNamespace -Database $configDatabase)) {
                throw "SurrealDB started on $authority but refused the configured credentials."
            }
            Write-Ok "The configured credentials were accepted"
        }
    }
    else {
        Write-Info "phoenix.toml has no [database.surreal] endpoint; Phoenix manages its own local SurrealDB."
    }
}

# ---------------------------------------------------------------------------
# Frontend
# ---------------------------------------------------------------------------
if (-not $SkipFrontend -and -not $NoBuild) {
    Write-Step "Installing and building frontend (frontend/dist)"
    Push-Location 'frontend'
    try {
        pnpm install --frozen-lockfile
        if ($LASTEXITCODE -ne 0) {
            Write-Note "The lockfile did not match; retrying without --frozen-lockfile."
            pnpm install
            if ($LASTEXITCODE -ne 0) { throw "pnpm install failed with exit code $LASTEXITCODE" }
        }
        pnpm build
        if ($LASTEXITCODE -ne 0) { throw "pnpm build failed with exit code $LASTEXITCODE" }
    }
    finally {
        Pop-Location
    }
    Write-Ok "frontend/dist is up to date"
}

# ---------------------------------------------------------------------------
# Backend
# ---------------------------------------------------------------------------
$phoenixExe = ''
if (-not $NoBuild) {
    Write-Step "Building & installing Phoenix backend (standalone SurrealDB server)"
    $targetDir = Resolve-BuildTargetDir
    if ($targetDir -match '\s') {
        throw "The build target directory '$targetDir' contains a space; the build cannot succeed."
    }
    $env:CARGO_TARGET_DIR = $targetDir
    $env:CARGO_INCREMENTAL = '0'
    Write-Info "Build target: $targetDir"

    $jobs = Get-SafeJobCount
    Write-Info "Compiling with $jobs job(s); the release profile needs about 2 GB of memory per concurrent crate."

    cargo install --path crates/hosts/phoenix-cli --locked --force -j $jobs
    if ($LASTEXITCODE -ne 0) {
        Write-Note "The locked install failed (Cargo.lock may be stale); retrying without --locked."
        cargo install --path crates/hosts/phoenix-cli --force -j $jobs
        if ($LASTEXITCODE -ne 0) { throw "cargo install failed with exit code $LASTEXITCODE" }
    }

    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    $phoenixExe = Join-Path $cargoBin 'phoenix.exe'
    if (-not (Test-Path -LiteralPath $phoenixExe)) {
        $onPath = Get-Command phoenix.exe -ErrorAction SilentlyContinue
        if ($onPath) { $phoenixExe = $onPath.Source }
    }
    if (-not (Test-Path -LiteralPath $phoenixExe)) {
        throw "phoenix.exe was not found after the install (looked in $cargoBin)."
    }
    Write-Ok "Phoenix is installed at $phoenixExe"

    # `cargo install` puts the binary in the cargo bin directory but does not
    # add that directory to PATH. Without it, `phoenix` is not a command.
    $pathEntries = $env:Path -split ';'
    if ($pathEntries -notcontains $cargoBin) {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if ([string]::IsNullOrEmpty($userPath)) {
            [Environment]::SetEnvironmentVariable('Path', $cargoBin, 'User')
        }
        elseif (($userPath -split ';') -notcontains $cargoBin) {
            [Environment]::SetEnvironmentVariable('Path', "$userPath;$cargoBin", 'User')
        }
        $env:Path = "$env:Path;$cargoBin"
        Write-Ok "Added $cargoBin to your PATH (a new shell picks it up)"
    }
}
else {
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    $phoenixExe = Join-Path $cargoBin 'phoenix.exe'
    if (-not (Test-Path -LiteralPath $phoenixExe)) {
        $onPath = Get-Command phoenix.exe -ErrorAction SilentlyContinue
        if ($onPath) { $phoenixExe = $onPath.Source }
    }
}

# ---------------------------------------------------------------------------
# Health check
# ---------------------------------------------------------------------------
Write-Step "Running health check (phoenix doctor)"
if ($phoenixExe -and (Test-Path -LiteralPath $phoenixExe)) {
    & $phoenixExe doctor
    $doctorExit = $LASTEXITCODE
    if ($doctorExit -ne 0) {
        Write-Note "phoenix doctor reported problems (exit code $doctorExit). Fix them before trusting a run."
    }
    else {
        Write-Ok "phoenix doctor is happy"
    }
}
else {
    Write-Note "phoenix.exe was not found; skipping the health check."
}

Write-Host "`nPhoenix is installed!" -ForegroundColor Green

if (-not $NoLaunch) {
    Write-Step "Installing & starting always-on self-healing service + tray icon"
    & $phoenixExe service install --with-tray
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "phoenix service install --with-tray exited with code $LASTEXITCODE; falling back to 'phoenix tray' + foreground start."
        & $phoenixExe tray --install
        # --install only writes the Run-key launcher; it does not start anything.
        # Launch the tray (which also starts the supervisor when the server is down).
        & $phoenixExe tray
    }

    Write-Step "Waiting for backend & SurrealDB at $(Get-PhoenixHealthUrl)"
    $ready = $false
    for ($i = 0; $i -lt 60; $i++) {
        try {
            $resp = Invoke-WebRequest -Uri (Get-PhoenixHealthUrl) -UseBasicParsing -TimeoutSec 2
            if ($resp.StatusCode -eq 200) {
                $ready = $true
                break
            }
        }
        catch {
            Start-Sleep -Seconds 1
        }
    }

    if ($ready) {
        Write-Host "Phoenix is running (always-on + tray icon active)!" -ForegroundColor Green
        Start-Process (Get-PhoenixUrl)
    }
    else {
        Write-Warning "Server did not answer within 60s; check 'phoenix service status' or 'phoenix service logs'."
        Write-Host "  - Always-on + Tray: phoenix service install --with-tray"
        Write-Host "  - Web UI:           $(Get-PhoenixUrl)"
    }
}
else {
    Write-Host "  - Always-on + Tray: phoenix service install --with-tray"
    Write-Host "  - Web UI:           $(Get-PhoenixUrl)"
    Write-Host "  - CLI TUI:          phoenix tui"
}
