[CmdletBinding()]
param(
    # Keep this aligned with the SurrealDB SDK version pinned in Cargo.lock.
    [Parameter()]
    [ValidatePattern('^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$')]
    [string] $Version = '0.0.0'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
# The repository slug is never embedded here. It comes from the operator's
# PHOENIX_REPO_SLUG override or the checked-in config/repo.json; fail closed
# instead of fetching shared helpers from the upstream repository in a fork.
# From a local checkout the shared resolver is used, with this script's extra
# ../../config/repo.json candidate passed as -ExtraCandidates so its
# candidate list is unchanged. This script also runs standalone with no
# checkout (as a Tauri resource), so the inline definition below is kept
# unchanged as the fallback for that path.
# From a checkout this script lives in powershell/entrypoints/, two levels
# below the repo root, so the shared helpers are at ../../powershell/shared/.
# In the standalone Tauri resource layout neither helper exists there and the
# inline resolver / sibling config.ps1 / download fallbacks below apply.
$repoResolver = if ($PSScriptRoot) { Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Repo.ps1' } else { '' }
if ($repoResolver -and (Test-Path -LiteralPath $repoResolver -PathType Leaf)) {
    . $repoResolver
    $RepoSlug = Resolve-PhoenixRepoSlug -ScriptRoot $PSScriptRoot `
        -ExtraCandidates @((Join-Path $PSScriptRoot '../../config/repo.json')) `
        -UnknownSlugMessage 'Phoenix repository slug is unknown. Set PHOENIX_REPO_SLUG to owner/repo (e.g. your fork), or install from a Phoenix checkout.'
}
else {
    function Resolve-PhoenixRepoSlug {
        $override = $env:PHOENIX_REPO_SLUG
        if (-not [string]::IsNullOrWhiteSpace($override)) { return $override.Trim() }
        $candidates = @((Join-Path $PWD 'config/repo.json'))
        if ($PSScriptRoot) {
            $candidates += (Join-Path $PSScriptRoot 'config/repo.json')
            $candidates += (Join-Path $PSScriptRoot '../config/repo.json')
            $candidates += (Join-Path $PSScriptRoot '../../config/repo.json')
        }
        foreach ($candidate in $candidates) {
            if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
            try {
                $metadata = Get-Content -Raw -LiteralPath $candidate | ConvertFrom-Json
                if ($metadata -and -not [string]::IsNullOrWhiteSpace($metadata.slug)) {
                    return $metadata.slug.Trim()
                }
            } catch {
                Write-Warning "Could not read the repository slug from $candidate : $_"
            }
        }
        throw 'Phoenix repository slug is unknown. Set PHOENIX_REPO_SLUG to owner/repo (e.g. your fork), or install from a Phoenix checkout.'
    }
    $RepoSlug = Resolve-PhoenixRepoSlug
}
$RawBase = "https://raw.githubusercontent.com/$RepoSlug/main"

# Shared version/endpoint helpers. This installer is shipped both inside a
# checkout and as a standalone Tauri resource; in the latter case fetch the
# three small config files from the public repository into TEMP. The GitHub URL
# below is an intentional public URL, not a machine path.
$configScript = if ($PSScriptRoot) { Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Config.ps1' } else { '' }
if ($configScript -and -not (Test-Path -LiteralPath $configScript)) { $configScript = Join-Path $PSScriptRoot 'config.ps1' }
if (-not (Test-Path -LiteralPath $configScript)) {
    $configBoot = Join-Path $env:TEMP ("phoenix-config-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force -Path (Join-Path $configBoot 'powershell/shared'), (Join-Path $configBoot 'config') | Out-Null
    Invoke-WebRequest -Uri "$RawBase/powershell/shared/Phoenix.Config.ps1" `
        -OutFile (Join-Path $configBoot 'powershell/shared/Phoenix.Config.ps1') -UseBasicParsing
    foreach ($name in @('endpoints.json', 'versions.json')) {
        Invoke-WebRequest -Uri "$RawBase/config/$name" `
            -OutFile (Join-Path $configBoot "config/$name") -UseBasicParsing
    }
    $configScript = Join-Path $configBoot 'powershell/shared/Phoenix.Config.ps1'
}
. $configScript

# An explicit -Version still wins (the sidecar passes one); otherwise use the
# version pinned in config/versions.json.
if (-not $PSBoundParameters.ContainsKey('Version')) { $Version = $script:SurrealVersion }

# SurrealDB's official Windows launcher verifies downloaded components against
# their published SHA-256 digests and installs the CLI plus database component.
# Download it as text first, then execute that official script with a pinned
# version instead of running the unversioned `latest` bootstrap command.
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$installerUri = 'https://download.surrealdb.com/cli/launcher/install.ps1'
$response = Invoke-WebRequest -Uri $installerUri -UseBasicParsing
if ($response.StatusCode -ne 200 -or [string]::IsNullOrWhiteSpace($response.Content)) {
    throw "Could not download the official SurrealDB installer from $installerUri"
}

$officialSource = $response.Content
# The official launcher's top-level `Db` switch conflicts with PowerShell's
# built-in `db` alias for `-Debug` when the script is invoked as a script block.
# Rename just that top-level parameter, and fail closed if upstream changes the
# expected source shape. Its internal install logic and checksum validation stay
# untouched.
$dbDeclarations = [regex]::Matches($officialSource, '(?m)^\s*\[switch\]\s+\$Db,\s*$')
if ($dbDeclarations.Count -ne 3) {
    throw "The official SurrealDB installer changed its parameter layout; refusing an unreviewed patch (found $($dbDeclarations.Count) Db switches)."
}
$patchedSource = [regex]::Replace(
    $officialSource,
    '(?m)^(\s*\[switch\]\s+)\$Db,\s*$',
    '${1}$InstallDatabase,',
    3
)
$patchedSource = [regex]::Replace($patchedSource, '\$Db(?=[\s,):])', '$InstallDatabase')
$patchedSource = $patchedSource.Replace('-Db:', '-InstallDatabase:')
if ($patchedSource -eq $officialSource) {
    throw 'Could not apply the PowerShell Db-parameter compatibility fix to the official installer.'
}
$installerTempPath = Join-Path ([System.IO.Path]::GetTempPath()) "phoenix-surreal-install-$([guid]::NewGuid().ToString('N')).ps1"
[System.IO.File]::WriteAllText($installerTempPath, $patchedSource, [System.Text.UTF8Encoding]::new($false))
try {
    # The official script relies on normal file scope for its temporary-work
    # cleanup and reliable exit codes, so run it in a child PowerShell process.
    $installerHost = (Get-Process -Id $PID).Path
    $installerArgs = @('-NoProfile', '-File', $installerTempPath, '-Version', $Version)
    & $installerHost @installerArgs
    $installerExitCode = $LASTEXITCODE
} finally {
    Remove-Item -LiteralPath $installerTempPath -Force -ErrorAction SilentlyContinue
}
if ($installerExitCode -ne 0) {
    throw "The SurrealDB installer failed with exit code $installerExitCode"
}

# The installer updates PATH for future shells. Look in the pinned component
# directory and both documented default locations as well, so verification
# works in the shell that launched this file.
$candidatePaths = @()
$homeRoot = if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) { $env:USERPROFILE } elseif (-not [string]::IsNullOrWhiteSpace($env:HOME)) { $env:HOME } else { $null }
if ($homeRoot) {
    $componentRoot = Join-Path $homeRoot ".surrealdb/components/db/$Version"
    $candidatePaths += (Join-Path $componentRoot 'surreal-db.exe')
    $candidatePaths += (Join-Path $componentRoot 'surreal.exe')
}
if (-not [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
    $candidatePaths += (Join-Path $env:LOCALAPPDATA 'SurrealDB\surreal.exe')
}
if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
    $candidatePaths += (Join-Path $env:ProgramFiles 'SurrealDB\surreal.exe')
}
$candidates = @()
foreach ($candidatePath in $candidatePaths) {
    if ($candidatePath -and (Test-Path -LiteralPath $candidatePath -PathType Leaf)) {
        $candidates += $candidatePath
    }
}

# Prefer the pinned component under the user profile: verifying a launcher on
# PATH can silently check a different version than the one Phoenix will run.
$pinnedExe = $null
if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
    $componentRoot = Join-Path $env:USERPROFILE ".surrealdb\components\db\$Version"
    foreach ($name in @('surreal-db.exe', 'surreal.exe')) {
        $componentExe = Join-Path $componentRoot $name
        if (Test-Path -LiteralPath $componentExe -PathType Leaf) { $pinnedExe = $componentExe; break }
    }
}

$surrealCommand = Get-Command surreal.exe -ErrorAction SilentlyContinue
$surrealExe = if ($pinnedExe) { $pinnedExe } elseif ($candidates.Count -gt 0) { $candidates[0] } elseif ($surrealCommand) { $surrealCommand.Source } else { $null }
if (-not $surrealExe) {
    throw 'SurrealDB installation returned, but surreal.exe was not found in the documented install locations or PATH.'
}

# The umbrella launcher reports the database version from `db --version`, while
# the dedicated database binary answers `--version` directly. Probe both, then
# require the exact version token: a substring match would accept 4.0.10 for
# 4.0.1.
function Get-SurrealDatabaseVersion([string]$Exe) {
    try {
        $output = (& $Exe db --version 2>&1 | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $output -match '\d+\.\d+\.\d+') { return $output }
    }
    catch {
        # Dedicated database binaries have no `db` subcommand; try `--version`.
    }
    try {
        $output = (& $Exe --version 2>&1 | Out-String).Trim()
        if ($LASTEXITCODE -eq 0) { return $output }
    }
    catch {
        return $_.Exception.Message
    }
    return ''
}

$versionOutput = Get-SurrealDatabaseVersion -Exe $surrealExe
$versionPattern = '(?<![\d.])' + [regex]::Escape($Version) + '(?![\d.])'
if ($versionOutput -notmatch $versionPattern) {
    throw "SurrealDB database component verification failed. Expected $Version; got: $versionOutput"
}

Write-Host "SurrealDB $Version is installed at $surrealExe" -ForegroundColor Green
$surrealAuthority = ([Uri](Get-SurrealUrl)).Authority
Write-Host "Phoenix-compatible server command (keep the password in the environment, never in argv):"
Write-Host "  `$env:SURREAL_PASS = '<store-this-secret-securely>'"
Write-Host "  surreal db start --bind $surrealAuthority --user root surrealkv://<data-directory>"
