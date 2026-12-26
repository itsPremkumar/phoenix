<#
.SYNOPSIS
Starts an optional public share for a local Phoenix port.

.DESCRIPTION
Opt-in only: nothing else in the project calls this script and no default
configuration changes. Two providers:

  kiri        Kiri Share, built into Kiri. Needs a free Kiri Cloud account
              (GitHub device sign-in) and a password unless -NoAuth is given.
  cloudflare  Cloudflare Quick Tunnel. No account, random URL per run.
              Uses an already installed cloudflared; it never downloads one.

The port defaults to the Phoenix port in config/endpoints.json. Every value is
an input or an environment variable, so nothing is hardcoded here.

.EXAMPLE
./powershell/runtime/share-frontend.ps1 -Provider kiri -Auth '<passcode>'

.EXAMPLE
./powershell/runtime/share-frontend.ps1 -Provider cloudflare -Port 3000

.EXAMPLE
./powershell/runtime/share-frontend.ps1 -Provider cloudflare -DurationSeconds 60

.EXAMPLE
# Show what would run without starting anything:
./powershell/runtime/share-frontend.ps1 -Provider cloudflare -WhatIf
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    # 0 means the Phoenix port from config/endpoints.json.
    [int]$Port = 0,
    [ValidateSet('kiri', 'cloudflare')]
    [string]$Provider = $env:PHOENIX_SHARE_PROVIDER,
    [string]$Auth = $env:PHOENIX_SHARE_AUTH,
    [switch]$NoAuth,
    [string]$Name = $env:PHOENIX_SHARE_NAME,
    [string]$CloudflaredPath = $env:CLOUDFLARED_PATH,
    # 0 keeps sharing until Ctrl+C. A positive value stops automatically,
    # which is useful for a timed demo or an automated check.
    [int]$DurationSeconds = 0
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $Root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $Root 'powershell/shared/ShareFrontend.ps1')

if ($Port -eq 0) { $Port = $script:PhoenixPort }
$chosen = Resolve-ShareProvider -Provider $Provider -EnvironmentValue $env:PHOENIX_SHARE_PROVIDER

$listeners = @(Get-NetTCPConnection -State Listen | Where-Object { $_.LocalPort -eq $Port })
if ($listeners.Count -eq 0) {
    Write-Warning "Nothing is listening on port $Port yet; visitors will see an error until the service starts."
}

if ($chosen -eq 'kiri') {
    $arguments = New-KiriShareArguments -Port $Port -Auth $Auth -Name $Name -NoAuth:$NoAuth
    if (-not $PSCmdlet.ShouldProcess("http://$($script:PhoenixHost):$Port", 'kiri share')) { return }
    if (-not (Get-Command kiri -CommandType Application)) { throw "The 'kiri' command is missing. Install Kiri first." }
    # Read-only probe: Kiri Share needs a signed-in Kiri Cloud account.
    $statusRaw = & kiri share status --json
    if ($LASTEXITCODE -ne 0) { throw 'kiri share status failed. Run: kiri share login' }
    $status = $statusRaw | ConvertFrom-Json
    if (-not $status.signed_in) {
        throw 'Kiri Share is not signed in. Run: kiri share login (GitHub device sign-in), then retry.'
    }
    Write-Host "Sharing http://$($script:PhoenixHost):$Port through Kiri Share. Press Ctrl+C to stop."
    & kiri @arguments
    if ($LASTEXITCODE -ne 0) { throw "kiri share exited with code $LASTEXITCODE." }
    return
}

# cloudflare provider
$pathCommand = ''
try {
    $pathCommand = (Get-Command cloudflared -CommandType Application | Select-Object -First 1).Source
} catch {
    Write-Verbose 'cloudflared is not on PATH.'
}
$cloudflared = Resolve-CloudflaredPath -ExplicitPath $CloudflaredPath -EnvironmentValue $env:CLOUDFLARED_PATH -PathCommand $pathCommand

if (-not $PSCmdlet.ShouldProcess("http://$($script:PhoenixHost):$Port", 'Cloudflare Quick Tunnel')) { return }

# Only processes started by this run are stopped afterwards.
$existing = @(Get-CimInstance Win32_Process -Filter "Name='cloudflared.exe'" | ForEach-Object { $_.ProcessId })
$job = Start-Job -ArgumentList $cloudflared, $script:PhoenixHost, $Port -ScriptBlock {
    param([string]$exe, [string]$bindHost, [int]$port)
    & $exe tunnel --url "http://${bindHost}:$port" --no-autoupdate 2>&1
}
try {
    $url = $null
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Seconds 2
        $url = Select-CloudflareTunnelUrl -Lines @(Receive-Job -Job $job -Keep)
        if ($url) { break }
        if ($job.State -in @('Failed', 'Completed', 'Stopped')) { break }
    }
    if (-not $url) { throw 'cloudflared did not print a Quick Tunnel URL within 60 seconds.' }
    Write-Host "Public URL: $url"
    if ($DurationSeconds -gt 0) {
        Write-Host "Stopping automatically in $DurationSeconds seconds."
        Start-Sleep -Seconds $DurationSeconds
    } else {
        Write-Host 'Press Ctrl+C to stop sharing.'
        while ($job.State -notin @('Failed', 'Completed', 'Stopped')) { Start-Sleep -Seconds 2 }
    }
} finally {
    Stop-Job -Job $job
    Remove-Job -Job $job
    Get-CimInstance Win32_Process -Filter "Name='cloudflared.exe'" |
        Where-Object { $_.ProcessId -notin $existing } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
}
