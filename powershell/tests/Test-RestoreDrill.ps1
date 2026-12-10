# Backup/restore drill for Phoenix's external SurrealDB store.
#
# `surreal export` does not work against the WebSocket transport with the
# SurrealKV storage engine on this build ("The protocol or storage engine does
# not support backups on this architecture"). The documented fallback is a
# file-level copy of the data directory while the store is stopped, restored by
# starting a server on a copy of that directory. This script proves that method
# end-to-end on the ISOLATED test store:
#
#   1. start a test store, write records with a unique marker string;
#   2. stop only the store this drill started;
#   3. copy its data directory to a backup directory and verify the copy
#      byte-for-byte (SHA-256);
#   4. start a store on a copy of the backup and verify the marker is there;
#   5. restart the original directory and verify the marker is still there;
#   6. start a fresh empty store and verify the marker is ABSENT (negative
#      control, so a match cannot come from an always-matching query);
#   7. stop every store it started and delete its temporary directories.
#
# It never touches port 8000 or the production SurrealDB port: every port is
# checked up front, and it refuses to reuse a store it did not start (a reused
# process could not be safely stopped and copied).
#
# Example:
#   powershell.exe -NoProfile -ExecutionPolicy Bypass `
#       -File powershell/tests/Test-RestoreDrill.ps1
#
# Exit code 0 means every assertion passed; 1 means the drill failed.

param(
    [int]$Port = 0,
    [int]$RestorePort = 0,
    [int]$NegativePort = 0,
    # Exact disposable directory the drill owns: it is deleted before and
    # after the run (unless -KeepArtifacts). Defaults to
    # %TEMP%\phoenix-restore-drill\<Port>.
    [string]$WorkDirectory = '',
    [int]$TimeoutSeconds = 60,
    [switch]$KeepArtifacts
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Console.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Surreal.ps1')
. (Join-Path $PSScriptRoot 'TestStore.ps1')

if ($Port -le 0) { $Port = Get-TestStorePort }
if ($RestorePort -le 0) { $RestorePort = $Port + 1 }
if ($NegativePort -le 0) { $NegativePort = $Port + 2 }

$script:DrillNamespace = 'phoenix_restore_drill'
$script:DrillDatabase = 'drill'
$script:DrillMarker = 'phoenix-restore-drill-' + [guid]::NewGuid().ToString('N')
$script:DrillRecordCount = 2
$script:DrillStores = New-Object System.Collections.ArrayList

# Refuse the production store even when its configured port is overridden.
function Assert-DrillPort {
    param([int]$Candidate, [string]$Role)
    if ($Candidate -lt 1 -or $Candidate -gt 65535) {
        throw "The $Role port must be in 1..65535, got $Candidate."
    }
    if ($Candidate -eq 8000 -or $Candidate -eq $script:SurrealPort) {
        throw "The $Role port ($Candidate) is the production SurrealDB port; the restore drill never touches it."
    }
}

function Invoke-DrillSql {
    param(
        [Parameter(Mandatory = $true)]$Store,
        [Parameter(Mandatory = $true)][string]$Sql
    )
    $surrealExe = Resolve-SurrealExe
    if ($null -eq $surrealExe) {
        throw 'SurrealDB executable not found; install it with powershell/entrypoints/install-surrealdb.ps1.'
    }
    $arguments = @()
    $arguments += Get-SurrealCommandPrefix -SurrealExe $surrealExe
    $arguments += @('sql', '--endpoint', $Store.Endpoint,
        '--namespace', $script:DrillNamespace, '--database', $script:DrillDatabase,
        '--json', '--hide-welcome')

    # Credentials go through the environment (the CLI reads SURREAL_USER /
    # SURREAL_PASS), never through argv where every local process can see them.
    $saved = @{
        SURREAL_USER = [Environment]::GetEnvironmentVariable('SURREAL_USER')
        SURREAL_PASS = [Environment]::GetEnvironmentVariable('SURREAL_PASS')
    }
    try {
        if ($Store.Username) {
            $env:SURREAL_USER = $Store.Username
            $env:SURREAL_PASS = $Store.Password
        }
        else {
            Remove-Item Env:SURREAL_USER -ErrorAction SilentlyContinue
            Remove-Item Env:SURREAL_PASS -ErrorAction SilentlyContinue
        }
        $previousPreference = $ErrorActionPreference
        try {
            # Native stderr becomes an error record under 'Stop'; capture it in
            # the output instead and decide from the exit code below.
            $ErrorActionPreference = 'Continue'
            $output = $Sql | & $surrealExe @arguments 2>&1 | Out-String
            $sqlExitCode = $LASTEXITCODE
        }
        finally {
            $ErrorActionPreference = $previousPreference
        }
        if ($sqlExitCode -ne 0) {
            throw "surreal sql failed against $($Store.Endpoint) with exit code $sqlExitCode`: $($output.Trim())"
        }
        return $output
    }
    finally {
        foreach ($name in @('SURREAL_USER', 'SURREAL_PASS')) {
            if ($null -eq $saved[$name]) {
                Remove-Item "Env:$name" -ErrorAction SilentlyContinue
            }
            else {
                Set-Item "Env:$name" $saved[$name]
            }
        }
    }
}

function Get-DrillMarkerCount {
    param([Parameter(Mandatory = $true)]$Store)
    $output = Invoke-DrillSql -Store $Store -Sql "RETURN count(SELECT * FROM restore_probe WHERE marker = '$($script:DrillMarker)');"
    try {
        # Windows PowerShell's ConvertFrom-Json returns a JSON array as one
        # Object[] value, so do not wrap it in @() (that would nest it).
        $parsed = $output.Trim() | ConvertFrom-Json
    }
    catch {
        throw "Could not parse the marker-count response from $($Store.Endpoint): $($output.Trim())"
    }
    if ($null -eq $parsed) {
        throw "The marker-count query from $($Store.Endpoint) returned no value: $($output.Trim())"
    }
    $countValue = if ($parsed -is [System.Array]) { $parsed[0] } else { $parsed }
    return [int]$countValue
}

function Assert-DrillMarkerPresent {
    param([Parameter(Mandatory = $true)]$Store, [string]$Context)
    $count = Get-DrillMarkerCount -Store $Store
    if ($count -ne $script:DrillRecordCount) {
        throw "$Context at $($Store.Endpoint): expected $($script:DrillRecordCount) records with the marker, found $count."
    }
    $selected = Invoke-DrillSql -Store $Store -Sql "SELECT * FROM restore_probe WHERE marker = '$($script:DrillMarker)';"
    if ($selected -notmatch [regex]::Escape($script:DrillMarker)) {
        throw "$Context at $($Store.Endpoint): the marker string is missing from the selected records."
    }
    Write-Ok "$Context at $($Store.Endpoint): marker found in $count records."
}

function Assert-DrillMarkerAbsent {
    param([Parameter(Mandatory = $true)]$Store, [string]$Context)
    $count = Get-DrillMarkerCount -Store $Store
    if ($count -ne 0) {
        throw "$Context at $($Store.Endpoint): expected no records with the marker, found $count."
    }
    Write-Ok "$Context at $($Store.Endpoint): marker absent (0 records)."
}

# SurrealDB 4 errors when a query names a table that does not exist, so a
# negative marker query against a truly empty store proves nothing. Assert the
# database is empty first, then the caller adds a decoy record so the marker
# query runs against a real table and still finds nothing.
function Assert-DrillStoreEmpty {
    param([Parameter(Mandatory = $true)]$Store, [string]$Context)
    $output = Invoke-DrillSql -Store $Store -Sql 'INFO FOR DB;'
    try {
        $parsed = $output.Trim() | ConvertFrom-Json
    }
    catch {
        throw "Could not parse INFO FOR DB from $($Store.Endpoint): $($output.Trim())"
    }
    if ($null -eq $parsed) {
        throw "INFO FOR DB from $($Store.Endpoint) returned no value."
    }
    $info = if ($parsed -is [System.Array]) { $parsed[0] } else { $parsed }
    $tableNames = @($info.tables.PSObject.Properties.Name | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    if ($tableNames.Count -ne 0) {
        throw "$Context at $($Store.Endpoint): expected an empty database, found tables: $($tableNames -join ', ')."
    }
    Write-Ok "$Context at $($Store.Endpoint): database has no tables."
}

function Start-DrillStore {
    param([int]$StorePort, [string]$DataDirectory, [string]$Role)
    New-Item -ItemType Directory -Force -Path $DataDirectory | Out-Null
    $store = Start-TestStore -Port $StorePort -DataDirectory $DataDirectory -TimeoutSeconds $TimeoutSeconds
    if (-not $store.Started) {
        throw "The $Role store on port $StorePort was reused instead of started; the drill refuses to stop or copy a store it does not own."
    }
    [void]$script:DrillStores.Add($store)
    Write-Info "$Role store ready on $($store.Endpoint) (PID $($store.Process.Id), data: $DataDirectory)."
    return $store
}

function Wait-DrillPortFree {
    param([int]$StorePort, [int]$WaitSeconds = 15)
    $deadline = (Get-Date).AddSeconds($WaitSeconds)
    while ((Get-Date) -lt $deadline) {
        if (-not (Test-PortListening -Authority (Get-TestStoreAuthority -Port $StorePort))) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "Port $StorePort did not become free after stopping the drill store."
}

function Stop-DrillStore {
    param([Parameter(Mandatory = $true)]$Store, [string]$Role)
    Stop-TestStore -Store $Store
    Wait-DrillPortFree -StorePort $Store.Port
    Write-Info "$Role store on $($Store.Endpoint) stopped."
}

function Copy-DrillDirectory {
    param([string]$Source, [string]$Destination)
    if (Test-Path -LiteralPath $Destination) { Remove-Item -LiteralPath $Destination -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Get-ChildItem -LiteralPath $Source -Force | Copy-Item -Destination $Destination -Recurse -Force
}

function Get-DirectoryFileHashes {
    param([Parameter(Mandatory = $true)][string]$Directory)
    $root = $Directory.TrimEnd('\', '/')
    $hashes = @{}
    foreach ($file in Get-ChildItem -LiteralPath $Directory -Recurse -File -Force) {
        $relative = $file.FullName.Substring($root.Length).TrimStart('\', '/')
        $hashes[$relative] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    }
    return $hashes
}

# Proves a copy is byte-for-byte identical to its source before it is trusted.
function Assert-DirectoryCopy {
    param([string]$Source, [string]$Copy, [string]$Label)
    $sourceHashes = Get-DirectoryFileHashes -Directory $Source
    $copyHashes = Get-DirectoryFileHashes -Directory $Copy
    if ($sourceHashes.Count -eq 0) {
        throw "$($Label): the source directory $Source contains no files."
    }
    if ($sourceHashes.Count -ne $copyHashes.Count) {
        throw "$($Label): expected $($sourceHashes.Count) files, found $($copyHashes.Count) in $Copy."
    }
    foreach ($name in $sourceHashes.Keys) {
        if (-not $copyHashes.ContainsKey($name)) {
            throw "$($Label): $name is missing from $Copy."
        }
        if ($sourceHashes[$name] -ne $copyHashes[$name]) {
            throw "$($Label): $name differs between $Source and $Copy."
        }
    }
    Write-Ok "$($Label): $($sourceHashes.Count) files match byte-for-byte (SHA-256)."
}

$exitCode = 0
$tempRoot = if (-not [string]::IsNullOrWhiteSpace($env:TEMP)) { $env:TEMP } else { [System.IO.Path]::GetTempPath() }
$drillDirectory = if ([string]::IsNullOrWhiteSpace($WorkDirectory)) {
    Join-Path (Join-Path $tempRoot 'phoenix-restore-drill') ([string]$Port)
}
else {
    $WorkDirectory
}
$primaryDirectory = Join-Path $drillDirectory 'primary'
$backupDirectory = Join-Path $drillDirectory 'backup'
$restoredDirectory = Join-Path $drillDirectory 'restored'
$negativeDirectory = Join-Path $drillDirectory 'negative'

try {
    Assert-DrillPort -Candidate $Port -Role 'primary'
    Assert-DrillPort -Candidate $RestorePort -Role 'restore'
    Assert-DrillPort -Candidate $NegativePort -Role 'negative'
    if ($Port -eq $RestorePort -or $Port -eq $NegativePort -or $RestorePort -eq $NegativePort) {
        throw "The drill needs three distinct ports, got $Port, $RestorePort and $NegativePort."
    }
    foreach ($entry in @(@($Port, 'primary'), @($RestorePort, 'restore'), @($NegativePort, 'negative'))) {
        if (Test-PortListening -Authority (Get-TestStoreAuthority -Port $entry[0])) {
            throw "Port $($entry[0]) ($($entry[1])) is already in use; the drill owns and stops its stores, so it never reuses another process's store. Pick free ports with -Port/-RestorePort/-NegativePort."
        }
    }

    if (Test-Path -LiteralPath $drillDirectory) {
        Remove-Item -LiteralPath $drillDirectory -Recurse -Force
    }

    Write-Step "Restore drill (marker $($script:DrillMarker))"
    Write-Info "Primary port $Port, restore port $RestorePort, negative port $NegativePort; work directory: $drillDirectory"

    # 1. Write recognizable data into a store this drill owns.
    $primary = Start-DrillStore -StorePort $Port -DataDirectory $primaryDirectory -Role 'primary'
    $writeSql = @"
CREATE restore_probe:one SET marker = '$($script:DrillMarker)', note = 'alpha';
CREATE restore_probe:two SET marker = '$($script:DrillMarker)', note = 'beta';
CREATE restore_probe:three SET marker = 'unrelated', note = 'gamma';
"@
    [void](Invoke-DrillSql -Store $primary -Sql $writeSql)
    Assert-DrillMarkerPresent -Store $primary -Context 'pre-backup sanity check'
    Stop-DrillStore -Store $primary -Role 'primary'

    # 2. Back up by copying the stopped store's data directory.
    Copy-DrillDirectory -Source $primaryDirectory -Destination $backupDirectory
    Assert-DirectoryCopy -Source $primaryDirectory -Copy $backupDirectory -Label 'backup copy'
    Copy-DrillDirectory -Source $backupDirectory -Destination $restoredDirectory
    Assert-DirectoryCopy -Source $backupDirectory -Copy $restoredDirectory -Label 'restore copy'

    # 3. Restore proof: a store started on the copied backup has the marker.
    $restored = Start-DrillStore -StorePort $RestorePort -DataDirectory $restoredDirectory -Role 'restored'
    Assert-DrillMarkerPresent -Store $restored -Context 'restored store'
    Stop-DrillStore -Store $restored -Role 'restored'

    # 4. The original data directory still has the marker after a restart.
    $primaryAgain = Start-DrillStore -StorePort $Port -DataDirectory $primaryDirectory -Role 'original (restarted)'
    Assert-DrillMarkerPresent -Store $primaryAgain -Context 'original store after restart'
    Stop-DrillStore -Store $primaryAgain -Role 'original (restarted)'

    # 5. Negative control: a fresh empty store must NOT have the marker.
    New-Item -ItemType Directory -Force -Path $negativeDirectory | Out-Null
    $negative = Start-DrillStore -StorePort $NegativePort -DataDirectory $negativeDirectory -Role 'negative'
    Assert-DrillStoreEmpty -Store $negative -Context 'fresh empty store'
    [void](Invoke-DrillSql -Store $negative -Sql "CREATE restore_probe:negative SET marker = 'negative-control';")
    Assert-DrillMarkerAbsent -Store $negative -Context 'negative control store'
    Stop-DrillStore -Store $negative -Role 'negative'

    Write-Step 'Restore drill passed: marker survives a file-level backup/restore and is absent from a fresh store.'
}
catch {
    Write-Fail $_.Exception.Message
    if (-not [string]::IsNullOrWhiteSpace($_.ScriptStackTrace)) {
        Write-Info $_.ScriptStackTrace
    }
    $exitCode = 1
}
finally {
    foreach ($store in $script:DrillStores) {
        Stop-TestStore -Store $store
    }
    if ($KeepArtifacts) {
        Write-Note "Kept drill artifacts in $drillDirectory."
    }
    elseif (Test-Path -LiteralPath $drillDirectory) {
        try {
            Remove-Item -LiteralPath $drillDirectory -Recurse -Force
        }
        catch {
            Write-Note "Could not remove $drillDirectory`: $($_.Exception.Message)"
        }
    }
}

exit $exitCode
