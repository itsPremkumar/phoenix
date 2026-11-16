[CmdletBinding()]
param(
    # Keep this aligned with the SurrealDB SDK version pinned in Cargo.lock.
    [Parameter()]
    [ValidatePattern('^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$')]
    [string] $Version = '4.0.1'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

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

# The installer updates PATH for future shells. Look in both documented default
# locations as well, so verification works in the shell that launched this file.
$candidatePaths = @(
    (Join-Path $env:LOCALAPPDATA 'SurrealDB\surreal.exe'),
    (Join-Path $env:ProgramFiles 'SurrealDB\surreal.exe')
)
$candidates = @()
foreach ($candidatePath in $candidatePaths) {
    if ($candidatePath -and (Test-Path -LiteralPath $candidatePath -PathType Leaf)) {
        $candidates += $candidatePath
    }
}

$surrealCommand = Get-Command surreal.exe -ErrorAction SilentlyContinue
$surrealExe = if ($candidates.Count -gt 0) { $candidates[0] } elseif ($surrealCommand) { $surrealCommand.Source } else { $null }
if (-not $surrealExe) {
    throw 'SurrealDB installation returned, but surreal.exe was not found in the documented install locations or PATH.'
}

$versionOutput = (& $surrealExe db --version 2>&1 | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $versionOutput -notmatch [regex]::Escape($Version)) {
    throw "SurrealDB database component verification failed. Expected $Version; got: $versionOutput"
}

Write-Host "SurrealDB $Version is installed at $surrealExe" -ForegroundColor Green
Write-Host 'Phoenix-compatible server command: surreal start --bind 127.0.0.1:8000 --user root --pass <store-this-secret-securely> surrealkv://<data-directory>'
