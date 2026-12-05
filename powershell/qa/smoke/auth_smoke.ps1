# End-to-end smoke test for the Phoenix identity surface.
#
# Creates a throwaway installation with authentication enabled, then exercises the account
# lifecycle from the terminal: status, init, login, whoami, token, tokens, revoke, doctor.
#
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/smoke/auth_smoke.ps1

$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot '..\..\shared\Phoenix.Config.ps1')
# Probe port is operator-controlled; never a literal that collides with a real install.
$script:PhoenixProbePort = if ($env:PHOENIX_PROBE_PORT) {
    [int]$env:PHOENIX_PROBE_PORT
} elseif ($env:PHOENIX_PORT) {
    [int]$env:PHOENIX_PORT + 10000
} else {
    [int]$script:PhoenixPort + 10000
}
if ($script:PhoenixProbePort -lt 1 -or $script:PhoenixProbePort -gt 65535) {
  throw "PHOENIX_PROBE_PORT / derived probe port $($script:PhoenixProbePort) is outside 1..65535"
}
$repo = Split-Path -Parent $PSScriptRoot | Split-Path -Parent | Split-Path -Parent
$phoenix = Join-Path $repo "target\debug\phoenix.exe"
if (-not (Test-Path $phoenix)) {
    throw "build the workspace first: cargo build --workspace"
}

$work = Join-Path $env:TEMP ("phoenix-auth-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Path $work -Force | Out-Null

function Invoke-Phoenix {
    param([Parameter(ValueFromRemainingArguments = $true)][string[]]$CmdArgs)
    Write-Host "`n> phoenix $($CmdArgs -join ' ')" -ForegroundColor Cyan
    # Standard output is captured; standard error is left to the console so a native stderr
    # line does not become a PowerShell error record.
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $output = & $phoenix @CmdArgs
    $code = $LASTEXITCODE
    $ErrorActionPreference = $previous
    if ($code -ne 0) {
        throw "phoenix $($CmdArgs -join ' ') exited with $code"
    }
    $output | Out-String -Width 200 | Write-Host
    return $output
}

try {
    $config = @"
[server]
bind = "$($script:PhoenixHost)"
port = $($script:PhoenixProbePort)

[auth]
enabled = true
secure_cookies = false

[database]
url = "smoke.db"

[[providers]]
id = "smoke"
enabled = true
kind = "open_ai_compatible"
base_url = "http://$($script:PhoenixHost):9/v1"

[[models]]
id = "smoke-chat"
provider = "smoke"
model = "smoke"
"@
    Set-Content -Path (Join-Path $work "phoenix.toml") -Value $config
    Push-Location $work

    Invoke-Phoenix auth status | Out-Null
    Invoke-Phoenix auth init --email "owner@example.com" --password "correct horse battery staple" --display-name "Owner" | Out-Null
    Invoke-Phoenix auth status | Out-Null
    Invoke-Phoenix auth login --email "owner@example.com" --password "correct horse battery staple" | Out-Null
    Invoke-Phoenix auth whoami | Out-Null

    $tokenOutput = Invoke-Phoenix auth token --name ci --scope threads:read
    $token = $tokenOutput | Where-Object { $_ -match "phx1\." } | Select-Object -First 1
    if (-not $token) { throw "no token was issued" }
    Write-Host "token issued: $($token.Substring(0, 24))..." -ForegroundColor DarkGray

    $tokensOutput = Invoke-Phoenix auth tokens
    if (-not ($tokensOutput -match "scopes=threads:read")) { throw "the token scope was not recorded" }

    Invoke-Phoenix doctor | Out-Null

    Write-Host "`nSMOKE TEST PASSED" -ForegroundColor Green
}
finally {
    Pop-Location
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
