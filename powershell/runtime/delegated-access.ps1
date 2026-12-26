<#
.SYNOPSIS
Checks the private Tailscale path for letting chosen people control Phoenix.

.DESCRIPTION
Read-only by default. It reports whether Tailscale is installed and signed in,
the stable tailnet URL of this machine, the current `tailscale serve` status,
and whether phoenix.toml is ready ([auth] enabled and [server] public_url).
It never edits phoenix.toml - it prints what to change.

With -EnableServe (explicit) it runs `tailscale serve --bg <port>` so the
tailnet can reach Phoenix over HTTPS. Nothing else changes.

.EXAMPLE
./powershell/runtime/delegated-access.ps1

.EXAMPLE
./powershell/runtime/delegated-access.ps1 -EnableServe -WhatIf

.EXAMPLE
./powershell/runtime/delegated-access.ps1 -EnableServe
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    # 0 means the Phoenix port from config/endpoints.json.
    [int]$Port = 0,
    [string]$PhoenixConfig = '',
    [switch]$EnableServe
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $Root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $Root 'powershell/shared/Phoenix.Toml.ps1')
. (Join-Path $Root 'powershell/shared/DelegatedAccess.ps1')

if ($Port -eq 0) { $Port = $script:PhoenixPort }
if ([string]::IsNullOrWhiteSpace($PhoenixConfig)) { $PhoenixConfig = Join-Path $Root 'phoenix.toml' }
if (-not (Test-Path -LiteralPath $PhoenixConfig)) { throw "Missing Phoenix configuration: $PhoenixConfig" }

# Tailscale first on PATH, then its default Windows install locations.
$tailscale = ''
try {
    $tailscale = (Get-Command tailscale -CommandType Application | Select-Object -First 1).Source
} catch {
    Write-Verbose 'tailscale is not on PATH.'
}
if (-not $tailscale) {
    foreach ($candidate in @(
            (Join-Path $env:ProgramFiles 'Tailscale/tailscale.exe'),
            (Join-Path ${env:ProgramFiles(x86)} 'Tailscale/tailscale.exe')
        )) {
        if ($candidate -and (Test-Path -LiteralPath $candidate)) { $tailscale = $candidate; break }
    }
}

$status = $null
$serveText = 'not checked (Tailscale is not installed)'
if ($tailscale) {
    $statusRaw = & $tailscale status --json
    if ($LASTEXITCODE -ne 0) { throw "tailscale status exited with $LASTEXITCODE." }
    $status = ConvertFrom-TailscaleStatus -Json ($statusRaw -join "`n")
    $serveRaw = & $tailscale serve status 2>&1
    $serveCode = $LASTEXITCODE
    $serveText = (@($serveRaw) -join ' ').Trim()
    if ($serveCode -ne 0) { $serveText = "not configured (tailscale serve status exited $serveCode): $serveText" }
    if ([string]::IsNullOrWhiteSpace($serveText)) { $serveText = 'not configured' }
}

$delegatedUrl = if ($status) { Get-DelegatedAccessUrl -DnsName $status.DnsName } else { $null }
$authEnabled = Get-TomlString -Path $PhoenixConfig -Section 'auth' -Key 'enabled' -Default 'false'
$publicUrl = Get-TomlString -Path $PhoenixConfig -Section 'server' -Key 'public_url' -Default ''
$findings = @(Test-DelegatedAccessConfig -AuthEnabled $authEnabled -PublicUrl $publicUrl -ExpectedUrl $delegatedUrl)

Write-Host ''
Write-Host 'Delegated access report (Tailscale)' -ForegroundColor Cyan
Write-Host "  Tailscale      : $(if ($tailscale) { $tailscale } else { 'not installed' })"
if ($status) {
    Write-Host "  Backend state  : $($status.BackendState) (Tailscale $($status.Version))"
    Write-Host "  Tailnet        : $($status.TailnetName)"
    Write-Host "  This machine   : $($status.DnsName)"
}
Write-Host "  Tailnet URL    : $(if ($delegatedUrl) { $delegatedUrl } else { 'unknown until Tailscale is signed in' })"
Write-Host "  Serve status   : $serveText"
Write-Host "  Phoenix port   : $Port (config/endpoints.json)"
Write-Host "  [auth] enabled : $authEnabled"
Write-Host "  public_url     : $(if ($publicUrl) { $publicUrl } else { '(empty)' })"

if ($findings.Count -gt 0) {
    Write-Host ''
    Write-Host 'Findings:' -ForegroundColor Yellow
    foreach ($finding in $findings) { Write-Host "  - $finding" -ForegroundColor Yellow }
} else {
    Write-Host ''
    Write-Host 'Configuration looks ready.' -ForegroundColor Green
}

Write-Host ''
Write-Host 'Next steps (see docs/development/DELEGATED_ACCESS.md):' -ForegroundColor DarkGray
if (-not $tailscale) { Write-Host '  1. Install Tailscale: https://tailscale.com/download/windows' -ForegroundColor DarkGray }
if ($tailscale -and $status -and $status.BackendState -ne 'Running') { Write-Host '  1. Sign in: tailscale up' -ForegroundColor DarkGray }
if (-not $serveText.StartsWith('https://') -and -not $serveText.Contains('proxy')) { Write-Host "  2. Serve Phoenix to the tailnet: tailscale serve --bg $Port" -ForegroundColor DarkGray }
if ($authEnabled -ne 'true') { Write-Host '  3. Enable [auth] in phoenix.toml and run: phoenix auth init' -ForegroundColor DarkGray }
if ($delegatedUrl -and ($publicUrl.TrimEnd('/').ToLowerInvariant() -ne $delegatedUrl.TrimEnd('/').ToLowerInvariant())) { Write-Host "  4. Set [server] public_url = `"$delegatedUrl`" in phoenix.toml, then restart phoenix serve" -ForegroundColor DarkGray }

if ($EnableServe) {
    if ($PSCmdlet.ShouldProcess("$($script:PhoenixHost):$Port", 'tailscale serve --bg')) {
        if (-not $tailscale) { throw 'Tailscale is not installed. Install it from https://tailscale.com/download/windows first.' }
        & $tailscale serve --bg $Port
        if ($LASTEXITCODE -ne 0) { throw "tailscale serve exited with $LASTEXITCODE." }
    }
}
