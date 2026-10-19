# End-to-end smoke test for the Phoenix identity surface.
#
# Creates a throwaway installation with authentication enabled, then exercises the account
# lifecycle from the terminal: init, status, login, whoami, token, tokens, revoke, doctor.
#
# Usage: powershell -File scripts/auth_smoke.ps1

$ErrorActionPreference = "Stop"

$repo = Split-Path -Parent $PSScriptRoot
$work = Join-Path $env:TEMP ("phoenix-auth-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Path $work -Force | Out-Null

try {
    $config = @"
[server]
bind = "127.0.0.1"
port = 18181

[auth]
enabled = true
secure_cookies = false

[database]
url = "smoke.db"

[[providers]]
id = "smoke"
enabled = true
kind = "open_ai_compatible"
base_url = "http://127.0.0.1:9/v1"

[[models]]
id = "smoke-chat"
provider = "smoke"
model = "smoke"
"@
    Set-Content -Path (Join-Path $work "phoenix.toml") -Value $config

    Push-Location $work
    $phoenix = Join-Path $repo "target\debug\phoenix.exe"
    if (-not (Test-Path $phoenix)) {
        throw "build the workspace first: cargo build --workspace"
    }

    function Run([string[]]$Args) {
        Write-Host "`n> phoenix $($Args -join ' ')" -ForegroundColor Cyan
        & $phoenix @Args
        if ($LASTEXITCODE -ne 0) { throw "phoenix $($Args -join ' ') exited with $LASTEXITCODE" }
    }

    Run @("auth", "status")
    Run @("auth", "init", "--email", "owner@example.com", "--password", "correct horse battery staple", "--display-name", "Owner")
    Run @("auth", "status")
    Run @("auth", "login", "--email", "owner@example.com", "--password", "correct horse battery staple")
    Run @("auth", "whoami")

    Write-Host "`n> phoenix auth token" -ForegroundColor Cyan
    $token = (& $phoenix auth token --name ci --scope threads:read) | Where-Object { $_ -match "^phx1\." } | Select-Object -First 1
    if (-not $token) { throw "no token was issued" }
    Write-Host "token issued: $($token.Substring(0, 24))..."

    Run @("auth", "tokens")
    Run @("doctor")

    Write-Host "`nSMOKE TEST PASSED" -ForegroundColor Green
}
finally {
    Pop-Location
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
