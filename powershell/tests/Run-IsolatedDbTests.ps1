<#
.SYNOPSIS
    Runs a DB-backed command against an isolated SurrealDB test store.

.DESCRIPTION
    Starts (or reuses) a SECOND SurrealDB instance on 127.0.0.1:18000 with its
    data under %TEMP%\phoenix-test-store, removes age-bounded test_* databases
    left in the isolated phoenix_test namespace by earlier runs, exports the
    endpoint variables the tests read, runs -Command, and always tears the
    store down in a finally block. The production store (config/endpoints.json
    port, data under %APPDATA%\phoenix\surreal-data) is never a test host and
    is never stopped.

    This wrapper does not take the shared build lock itself: the -Command it
    runs (normally cargo) is responsible for whatever locking it needs.

.PARAMETER Command
    The PowerShell command line to run, for example:
    "cargo test -p phoenix-storage-surrealdb --test backup_restore a_surreal_kv_backup_restores_records_into_a_new_store -j 1"

.PARAMETER Port
    Test-store port. Defaults to PHOENIX_TEST_SURREAL_PORT, then the
    test_surreal entry in config/endpoints.json, then 18000.

.PARAMETER KeepStore
    Leave a store started by this run alive for a follow-up command. The next
    run on the same port reuses it.

.PARAMETER SkipDatabaseCleanup
    Keep stale test_* databases in the phoenix_test namespace instead of
    reclaiming them before the run. Use only to inspect them; a normal run
    always cleans up after itself.

.EXAMPLE
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 `
        -Command "cargo test -p phoenix-storage-surrealdb --test backup_restore a_surreal_kv_backup_restores_records_into_a_new_store -j 1"
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Command,
    [int]$Port = 0,
    [switch]$KeepStore,
    [switch]$SkipDatabaseCleanup
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Console.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Build.ps1')
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Surreal.ps1')
. (Join-Path $PSScriptRoot 'TestStore.ps1')

if ($Port -le 0) { $Port = Get-TestStorePort }

$store = $null
$savedEnvironment = $null
$previousSherpa = $env:SHERPA_ONNX_LIB_DIR
$exitCode = 1
try {
    $sherpaLibDir = Resolve-PhoenixSherpaNativeLib
    if (-not [string]::IsNullOrWhiteSpace($sherpaLibDir)) {
        $env:SHERPA_ONNX_LIB_DIR = $sherpaLibDir
    }
    $store = Start-TestStore -Port $Port
    if (-not $SkipDatabaseCleanup) {
        [void](Remove-StaleTestDatabases -Endpoint $store.Endpoint -Username $store.Username -Password $store.Password)
    }
    $savedEnvironment = Set-TestStoreEnvironment -Store $store

    Write-Info "Test store endpoint: $($store.Endpoint)"
    Write-Info "Running: $Command"

    # A stale native exit code from starting the store must not become the
    # command's result when the command is a PowerShell-only pipeline.
    $global:LASTEXITCODE = 0
    & ([scriptblock]::Create($Command))
    $exitCode = if ($null -eq $LASTEXITCODE) { 0 } else { [int]$LASTEXITCODE }
}
catch {
    Write-Fail $_.Exception.Message
    $exitCode = 1
}
finally {
    $env:SHERPA_ONNX_LIB_DIR = $previousSherpa
    if ($null -ne $savedEnvironment) { Restore-TestStoreEnvironment -Saved $savedEnvironment }
    if ($KeepStore) {
        if ($null -ne $store -and $store.Started) {
            Write-Note "Keeping the test store on $($store.Endpoint) (PID $($store.Process.Id)) for the next command."
        }
    }
    else {
        Stop-TestStore -Store $store
    }
}

exit $exitCode
