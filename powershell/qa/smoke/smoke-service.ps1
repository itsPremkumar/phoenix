# The end-to-end smoke test for the always-on service.
#
# It starts the real supervisor against the real server, checks that the service
# reports itself as running and healthy, kills the server to make it crash, checks
# that the supervisor brings it back, and then stops the service cleanly.
#
#   powershell -File powershell/qa/smoke/smoke-service.ps1
#
# The script needs a built `phoenix` binary. It uses the one in `target/debug` unless
# `PHOENIX_BIN` says otherwise.

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot '..\..\shared\Phoenix.Config.ps1')
$root = Split-Path -Parent $PSScriptRoot | Split-Path -Parent | Split-Path -Parent
$binary = if ($env:PHOENIX_BIN) { $env:PHOENIX_BIN } else { Join-Path $root 'target\debug\phoenix.exe' }
if (-not (Test-Path $binary)) {
    throw "the phoenix binary is not at $binary; build it with: cargo build -p phoenix-cli"
}

$workspace = Join-Path $env:TEMP ("phoenix-smoke-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $workspace -Force | Out-Null
$state = Join-Path $workspace 'state'
New-Item -ItemType Directory -Path $state -Force | Out-Null
$port = 8399

@"
[server]
bind = "127.0.0.1"
port = $port

[database]
url = '$($workspace -replace '\\','/')/phoenix.db'

# A provider is required for the configuration to validate. The smoke test never
# calls it: it is here so the server starts.
[[providers]]
id = "local"
enabled = true
kind = "open_ai_compatible"
base_url = "$(Get-OllamaUrl)/v1"
api_key = "env:PHOENIX_SMOKE_KEY"

[[models]]
id = "local-model"
provider = "local"
model = "local-model"

default_model = "local-model"

[service]
enabled = true
health_check_interval_seconds = 2
health_check_failure_threshold = 2
startup_grace_seconds = 5
shutdown_grace_seconds = 5
backoff_base_ms = 200
backoff_max_ms = 1000
"@ | Set-Content -Path (Join-Path $workspace 'phoenix.toml') -Encoding utf8
$env:PHOENIX_SMOKE_KEY = "smoke-test-key"

$env:PHOENIX_CONFIG = Join-Path $workspace 'phoenix.toml'
$env:PHOENIX_HOME = $state

function Say([string]$message) { Write-Host "==> $message" }

Say "starting the supervisor"
$supervisor = Start-Process -FilePath $binary -ArgumentList @('service', 'run') -PassThru -RedirectStandardOutput (Join-Path $workspace 'supervisor.out') -RedirectStandardError (Join-Path $workspace 'supervisor.err')
Start-Sleep -Seconds 8

Say "the service reports itself"
$status = & $binary service status --json 2>&1 | Out-String
Write-Host $status

Say "the health probe answers"
& $binary service health
if ($LASTEXITCODE -ne 0) { throw "the health probe did not report a healthy server" }

Say "the server is killed, and the supervisor brings it back"
$server = Get-Process -Name phoenix -ErrorAction SilentlyContinue |
    Where-Object { $_.Id -ne $supervisor.Id } |
    Select-Object -First 1
if (-not $server) { throw "the server process was not found" }
Write-Host "killing the server, pid $($server.Id)"
Stop-Process -Id $server.Id -Force
Start-Sleep -Seconds 8

$after = & $binary service status --json 2>&1 | Out-String
Write-Host $after
if ($after -notmatch '"state"\s*:\s*"running"') { throw "the service did not come back" }

Say "the journal recorded the failure"
$journal = Join-Path $state 'service\journal.json'
if (-not (Test-Path $journal)) { throw "the journal was not written" }
$parsed = Get-Content $journal -Raw | ConvertFrom-Json
Write-Host "starts: $($parsed.total_starts)"
if ($parsed.total_starts -lt 2) { throw "the supervisor did not restart the server" }

Say "the service stops cleanly"
& $binary service stop
Start-Sleep -Seconds 3
if (Get-Process -Id $supervisor.Id -ErrorAction SilentlyContinue) {
    Stop-Process -Id $supervisor.Id -Force
    throw "the supervisor did not stop"
}

Say "the smoke test passed"
Remove-Item -Recurse -Force $workspace -ErrorAction SilentlyContinue
