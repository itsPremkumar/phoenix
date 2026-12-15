# Run in a disposable shell, without a compiler or daemon dependency.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../shared/Phoenix.Build.ps1')
$env:PHOENIX_SCCACHE = 'off'
$env:RUSTC_WRAPPER = 'sccache'
$env:CARGO_BUILD_RUSTC_WRAPPER = 'sccache'
$env:CARGO_INCREMENTAL = '1'
Invoke-PhoenixDevBuild {
    if ($env:RUSTC_WRAPPER -or $env:CARGO_BUILD_RUSTC_WRAPPER -or $env:CARGO_INCREMENTAL -ne '1') { throw 'Off mode mismatch' }
    & (Get-Process -Id $PID).Path -NoProfile -Command 'exit 23'
}
if ($LASTEXITCODE -ne 23) { throw 'Lost compiler failure' }
if ($env:RUSTC_WRAPPER -ne 'sccache' -or $env:CARGO_BUILD_RUSTC_WRAPPER -ne 'sccache') { throw 'Wrapper state leaked' }
$env:RUSTC_WRAPPER = 'other'
$env:PHOENIX_SCCACHE = 'required'
try { Invoke-PhoenixDevBuild { throw 'Unexpected build' }; throw 'Expected conflict' }
catch { if ($_.Exception.Message -notlike 'Conflicting Rust wrapper*') { throw } }
$env:RUSTC_WRAPPER = $null
$env:CARGO_BUILD_RUSTC_WRAPPER = $null
$originalPath = $env:PATH
try {
    $env:PATH = ''
    try { Invoke-PhoenixDevBuild { throw 'Unexpected build' }; throw 'Expected missing tool' }
    catch { if ($_.Exception.Message -notlike 'Install sccache*') { throw } }
    $env:PHOENIX_SCCACHE = 'auto'
    $result = Invoke-PhoenixDevBuild { 'fallback' }
    if ($result -ne 'fallback') { throw 'Auto fallback failed' }
} finally { $env:PATH = $originalPath }

# Server-port derivation is pure. Windows PowerShell 5.1 runs on .NET Framework
# (no static SHA256.HashData), so this also guards that compatibility path.
$portA = Get-PhoenixSccachePort -CacheDir 'phoenix-cache-a'
$portB = Get-PhoenixSccachePort -CacheDir 'phoenix-cache-a'
$portC = Get-PhoenixSccachePort -CacheDir 'phoenix-cache-b'
if ($portA -ne $portB) { throw 'Server-port derivation is not deterministic' }
if ($portA -lt 49152 -or $portA -gt 65535) { throw "Server port $portA is outside the dynamic range" }
if ($portA -eq $portC) { throw 'Different cache directories derived the same server port' }
Write-Host 'Cache modes, conflict handling, exit propagation, restoration and port derivation passed.'
