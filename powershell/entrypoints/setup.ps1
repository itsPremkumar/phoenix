#!/usr/bin/env pwsh
<#
.SYNOPSIS
  One-command local PC setup for Phoenix (frontend + backend + standalone SurrealDB).
.DESCRIPTION
  Sets up Phoenix from source on Windows with zero external database installation:
    1. Verifies Rust (cargo), Node.js, and Bun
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
  .\powershell\entrypoints\setup.ps1
.EXAMPLE
  .\powershell\entrypoints\setup.ps1 -NoLaunch
.EXAMPLE
  .\powershell\entrypoints\setup.ps1 -SkipFrontend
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

# This script lives in powershell/entrypoints/, two levels below the repo
# root. Walk up until both Cargo.toml and config/endpoints.json exist so the
# repository root, scripts/, and powershell/entrypoints/ all resolve to the
# same root; fail closed if no ancestor is a Phoenix checkout.
if (-not $PSScriptRoot) {
    throw 'setup.ps1 must run from a Phoenix checkout (no $PSScriptRoot available).'
}
$RepoRoot = $PSScriptRoot
while (-not ((Test-Path -LiteralPath (Join-Path $RepoRoot 'Cargo.toml') -PathType Leaf) -and
             (Test-Path -LiteralPath (Join-Path $RepoRoot 'config/endpoints.json') -PathType Leaf))) {
    $parent = Split-Path -Parent $RepoRoot
    if ([string]::IsNullOrWhiteSpace($parent) -or $parent -eq $RepoRoot) {
        throw "Could not locate the Phoenix repository root (Cargo.toml + config/endpoints.json) above '$PSScriptRoot'."
    }
    $RepoRoot = $parent
}
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Console.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Build.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Process.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Toml.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.DotEnv.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Frontend.ps1')
. (Join-Path $RepoRoot 'powershell/shared/Phoenix.Surreal.ps1')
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

# Write-Step/Write-Ok/Write-Info/Write-Note/Write-Fail come from
# powershell/shared/Phoenix.Console.ps1 (dot-sourced above).

function Require-Tool($name, $hint) {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) {
        Write-Fail "Missing required tool '$name'."
        Write-Host "    $hint" -ForegroundColor DarkGray
        exit 1
    }
}

# Get-TomlString/Get-TomlStringArray come from
# powershell/shared/Phoenix.Toml.ps1 (dot-sourced above), and
# Get-DotEnvValue/Set-DotEnvValue/Expand-PhoenixVariables come from
# powershell/shared/Phoenix.DotEnv.ps1 (dot-sourced above).

# New-SecurePassword/Get-EndpointAuthority/Test-LoopbackEndpoint/Test-PortListening
# come from powershell/shared/Phoenix.Surreal.ps1 (dot-sourced above).

# Resolve-PhoenixBuildTargetDir and Get-SafeJobCount come from
# powershell/shared/Phoenix.Build.ps1 (dot-sourced above).

# Resolve-SurrealExe/Get-SurrealCommandPrefix/Test-SurrealVersion/
# Install-SurrealDB/Test-SurrealAuth/Start-SurrealServer come from
# powershell/shared/Phoenix.Surreal.ps1 (dot-sourced above).

# ---------------------------------------------------------------------------

Write-Step "Checking prerequisites"
Require-Tool "cargo" "Install Rust via: winget install Rustlang.Rustup"
if (-not $SkipFrontend -and -not $NoBuild) {
    Require-Tool "node" "Install Node.js 24+ via: winget install OpenJS.NodeJS.LTS"
    Require-Tool "bun" "Install the pinned Bun version from https://bun.sh/docs/installation"
    $frontendPackage = Get-Content -Raw (Join-Path $repoRoot 'frontend/package.json') | ConvertFrom-Json
    $actualBun = (& bun --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $actualBun -ne $frontendPackage.engines.bun) {
        throw "Use Bun $($frontendPackage.engines.bun) for this frontend; found '$actualBun'."
    }
}
if ($SkipFrontend -or $NoBuild) {
    Write-Ok "cargo is available (the frontend was skipped)"
}
else {
    Write-Ok "cargo, node and bun are available"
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
        # Re-verify the pinned component after installing: the installer can
        # succeed while a different version stays first on PATH, and the
        # storage format is not safe to run across versions.
        if (-not $surrealExe -or -not (Test-SurrealVersion -SurrealExe $surrealExe -Version $SurrealVersion)) {
            throw ("SurrealDB $SurrealVersion was installed but the pinned component could not be verified. " +
                   "Run powershell/entrypoints/install-surrealdb.ps1 -Version $SurrealVersion, check $(Get-SurrealComponentRoot), and retry.")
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
    Invoke-PhoenixFrontendBuild
    Write-Ok "frontend/dist is up to date"
}

# ---------------------------------------------------------------------------
# Backend
# ---------------------------------------------------------------------------
$phoenixExe = ''
if (-not $NoBuild) {
    Write-Step "Building & installing Phoenix backend (standalone SurrealDB server)"
    $targetDir = Resolve-PhoenixBuildTargetDir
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
    $ready = Wait-PhoenixHealth (Get-PhoenixHealthUrl) -Attempts 60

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
