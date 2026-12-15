# Run with pwsh -NoProfile -File. Only the temporary server is stopped.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
$compilerPath = & rustup which rustc
if ($LASTEXITCODE -ne 0) { throw 'Cannot locate the active Rust compiler.' }
$base = [IO.Path]::GetTempPath()
# CreateTempSubdirectory is .NET 6+; Windows PowerShell 5.1 runs on .NET
# Framework, so create the uniquely named directory explicitly.
$fixture = [IO.Directory]::CreateDirectory((Join-Path $base ('phx-cache-' + [Guid]::NewGuid().ToString('N'))))
$started = $false
$before = @{}
foreach ($key in 'PHOENIX_SCCACHE','SCCACHE_SERVER_PORT','SCCACHE_DIR','SCCACHE_SERVER_UDS','SCCACHE_CONF','SCCACHE_RECACHE') {
    $before[$key] = [Environment]::GetEnvironmentVariable($key)
}
try {
    $env:PHOENIX_SCCACHE = 'required'
    $env:SCCACHE_DIR = Join-Path $fixture.FullName 'cache'
    $env:SCCACHE_SERVER_UDS = $null
    $env:SCCACHE_RECACHE = $null
    $env:SCCACHE_CONF = Join-Path $fixture.FullName 'config'
    Set-Content -LiteralPath $env:SCCACHE_CONF -Value '# Local cache probe'
    $socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    try {
        $socket.Start()
        $env:SCCACHE_SERVER_PORT = "$($socket.LocalEndpoint.Port)"
    } finally { $socket.Stop() }
    & sccache --start-server
    if ($LASTEXITCODE -ne 0) { throw 'Could not start the isolated cache server.' }
    $started = $true
    $source = Join-Path $fixture.FullName 'lib.rs'
    Invoke-PhoenixDevBuild {
        $expectedHits = 0
        foreach ($value in 41,41,42,42) {
            Set-Content -LiteralPath $source -Value "pub fn answer() -> u32 { $value }"
            & $env:RUSTC_WRAPPER $compilerPath --crate-name phoenix_cache_probe --crate-type lib '--emit=dep-info,link' --out-dir $fixture.FullName $source
            if ($LASTEXITCODE -ne 0) { throw "Rust probe failed (exit $LASTEXITCODE)." }
            $stats = & $env:RUSTC_WRAPPER --show-stats --stats-format=json
            if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect cache statistics.' }
            $counts = ($stats | ConvertFrom-Json).stats
            $hits = [int]$counts.cache_hits.counts.Rust
            $misses = [int]$counts.cache_misses.counts.Rust
            Write-Host "Rust value $value - hits $hits, misses $misses"
            if ($misses -ne ($value - 40) -or $hits -ne $expectedHits) { throw 'Unexpected Rust cache behavior.' }
            $expectedHits = $misses
        }
    }
} finally {
    try {
        if ($started) {
            & sccache --stop-server
            if ($LASTEXITCODE -ne 0) { throw 'Failed to stop the isolated probe server.' }
        }
    } finally {
        foreach ($key in $before.Keys) { [Environment]::SetEnvironmentVariable($key,$before[$key]) }
        if ($fixture.Parent.FullName -eq [IO.DirectoryInfo]::new($base).FullName.TrimEnd('\','/') -and $fixture.Name.StartsWith('phx-cache-')) {
            Remove-Item -LiteralPath $fixture.FullName -Recurse -Force
        }
    }
}
