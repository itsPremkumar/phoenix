# Session-only setup for direct cargo commands. Use a fresh shell to undo.
#
# Sets RUSTC_WRAPPER (sccache is the only approved compiler wrapper) and
# CARGO_INCREMENTAL=0 through the shared policy in Phoenix.Build.ps1. Nothing
# is written machine-wide or user-wide.
#
#   . .\powershell\build\Enable-Sccache.ps1
#   . .\powershell\build\Enable-Sccache.ps1 -CacheSize 20G
#   . .\powershell\build\Enable-Sccache.ps1 -CacheDir $env:SCCACHE_DIR
#
# Prove that the cache actually produces hits (isolated target and server):
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\build\Verify-Sccache.ps1
#
# Server settings (SCCACHE_DIR, SCCACHE_CACHE_SIZE, SCCACHE_IDLE_TIMEOUT, ...)
# are read when the server starts. An already running server keeps its startup
# settings: run `sccache --stop-server` before changing them. A long build can
# outlive the default 10-minute idle shutdown; set $env:SCCACHE_IDLE_TIMEOUT =
# '0' before enabling to keep the server alive.
[CmdletBinding()]
param([ValidatePattern('^[1-9][0-9]*[KMGT]$')][string]$CacheSize, [string]$CacheDir)

& {
    $ErrorActionPreference = 'Stop'
    . (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
    $oldSize = $env:SCCACHE_CACHE_SIZE
    $oldPort = $env:SCCACHE_SERVER_PORT
    $oldDir = $env:SCCACHE_DIR
    # sccache's own default cache limit is 10 GiB; set the session value
    # explicitly so the limit is documented and visible in the shell. An
    # explicit -CacheSize or an operator-set variable still wins, and an
    # already running server keeps its startup settings (see above).
    $defaultCacheSize = '10G'
    if (-not $CacheSize -and -not $env:SCCACHE_CACHE_SIZE) { $env:SCCACHE_CACHE_SIZE = $defaultCacheSize }
    try {
        if ($CacheDir) { $env:SCCACHE_DIR = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($CacheDir) }
        if ($CacheSize) { $env:SCCACHE_CACHE_SIZE = $CacheSize }
        Enable-PhoenixDevCache -Mode required
    } catch {
        $env:SCCACHE_CACHE_SIZE = $oldSize
        $env:SCCACHE_SERVER_PORT = $oldPort
        $env:SCCACHE_DIR = $oldDir
        throw
    }
    if ($CacheDir -or $CacheSize) { Write-Host 'Existing servers retain their startup settings. Verify the effective location and size below.' }
    & $env:RUSTC_WRAPPER --show-stats
    if ($LASTEXITCODE -ne 0) { throw "sccache statistics failed (exit $LASTEXITCODE)." }
}
