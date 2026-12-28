# Plain-assertion tests for powershell/shared/Phoenix.Process.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Console.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Process.ps1')

function Assert-True($Value, $Label) {
    if (-not $Value) { throw "ASSERT FAIL [$Label]" }
    Write-Host "ok - $Label"
}
function Assert-False($Value, $Label) {
    if ($Value) { throw "ASSERT FAIL [$Label]" }
    Write-Host "ok - $Label"
}

Assert-True ([bool](Get-Command Start-DetachedViaWmi -ErrorAction Stop)) 'Start-DetachedViaWmi exists'
Assert-True ([bool](Get-Command Wait-PhoenixHealth -ErrorAction Stop)) 'Wait-PhoenixHealth exists'
Assert-True ([bool](Get-Command Stop-BackendOnPort -ErrorAction Stop)) 'Stop-BackendOnPort exists'
Assert-True ([bool](Get-Command Wait-PhoenixReady -ErrorAction Stop)) 'Wait-PhoenixReady exists'
Assert-True (Test-PhoenixCommandAvailable -Name 'Get-Location') 'PowerShell command lookup succeeds'
$missingCommand = 'phoenix-command-missing-' + [guid]::NewGuid().ToString('N')
Assert-False (Test-PhoenixCommandAvailable -Name $missingCommand) 'missing command lookup returns false'
Assert-True ($null -eq (Get-PhoenixCommandOrNull -Name $missingCommand)) 'missing command lookup returns null'
$shellName = [System.IO.Path]::GetFileName((Get-Process -Id $PID).Path)
Assert-True ((Resolve-PhoenixFirstAvailableCommand -Names @($missingCommand, $shellName) `
    -UnavailableMessage 'no command') -eq $shellName) 'first available command follows caller priority'

# A closed port never becomes ready; attempts are bounded.
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$ready = Wait-PhoenixHealth 'http://127.0.0.1:1/api/health' -Attempts 2 -TimeoutSec 1
Assert-False $ready 'closed port stays not-ready'
Assert-True ($sw.Elapsed.TotalSeconds -lt 15) 'bounded attempts finish promptly'

# A server that answers 200 on the third attempt becomes ready.
$script:attempts = 0
function Invoke-WebRequest {
    param([string]$Uri, [switch]$UseBasicParsing, [int]$TimeoutSec, [int]$MaximumRedirection)
    $script:attempts++
    if ($script:attempts -lt 3) { throw 'not yet' }
    return [pscustomobject]@{ StatusCode = 200 }
}
$ready = Wait-PhoenixHealth (Get-PhoenixHealthUrl) -Attempts 5 -TimeoutSec 1
Assert-True $ready 'third-attempt 200 becomes ready'
Assert-True ($script:attempts -eq 3) 'stopped at the first 200'

# The desktop readiness loop shares its configured-port probe and returns the
# attempt that first succeeded, while keeping the 500 ms cadence injectable.
$script:attempts = 0
$readyAttempt = Wait-PhoenixReady -Port $script:PhoenixPort -Attempts 5 -IntervalMilliseconds 1
Assert-True ($readyAttempt -eq 3) 'readiness probe returns its first successful attempt'
Assert-True ($script:attempts -eq 3) 'readiness loop stops at the first 200'

Write-Host 'Phoenix.Process tests passed'

# Never terminate a process just because it owns the requested development port.
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
try {
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $denied = $false
    try { Stop-BackendOnPort -listenPort $port }
    catch { $denied = $_.Exception.Message -match 'occupied' }
    Assert-True $denied 'unowned port rejected'
    Assert-True (Test-PhoenixListener -Port $port) 'unowned listener survived'
} finally { $listener.Stop() }
