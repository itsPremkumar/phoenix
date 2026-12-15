# Session-only setup for direct cargo commands. Use a fresh shell to undo.
[CmdletBinding()]
param([ValidatePattern('^[1-9][0-9]*[KMGT]$')][string]$CacheSize, [string]$CacheDir)

& {
    $ErrorActionPreference = 'Stop'
    . (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
    $oldSize = $env:SCCACHE_CACHE_SIZE
    $oldPort = $env:SCCACHE_SERVER_PORT
    $oldDir = $env:SCCACHE_DIR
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
