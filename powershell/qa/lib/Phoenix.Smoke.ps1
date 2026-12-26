. (Join-Path $PSScriptRoot '../../shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../../shared/Phoenix.Console.ps1')
. (Join-Path $PSScriptRoot '../../shared/Phoenix.Process.ps1')
. (Join-Path $PSScriptRoot '../../shared/Phoenix.Build.ps1')
. (Join-Path $PSScriptRoot '../../shared/Phoenix.Surreal.ps1')
. (Join-Path $PSScriptRoot '../../tests/TestStore.ps1')

# Shared context for CLI smoke checks launched through Run-IsolatedDbTests.ps1.
function New-PhoenixSmokeContext {
    param([int]$Port = 0, [switch]$Authentication, [switch]$Service)
    $endpoint = $env:PHOENIX_TEST_SURREAL_ENDPOINT
    if (-not $endpoint -or $endpoint -ne $env:PHOENIX_SURREAL_ENDPOINT -or
        $endpoint -notmatch "^ws://$([regex]::Escape($script:PhoenixHost)):(\d+)$" -or $env:PHOENIX_SURREAL_PATH) {
        throw 'Use powershell/tests/Run-IsolatedDbTests.ps1 with a dedicated loopback test store.'
    }
    $storePort = ([uri]$endpoint).Port
    if ($storePort -eq $script:SurrealPort -or $endpoint -ne (Get-TestStoreEndpoint -Port $storePort)) {
        throw 'Refusing a live or unexpected SurrealDB endpoint.'
    }
    Assert-TestStoreServerIdentity -Port $storePort
    $binary = if ($env:PHOENIX_BIN) { $env:PHOENIX_BIN } else { Join-Path (Get-PhoenixCargoTarget) 'debug/phoenix.exe' }
    $binary = (Resolve-Path -LiteralPath $binary).ProviderPath
    if (-not $Port -and $env:PHOENIX_PROBE_PORT) { $Port = [int]$env:PHOENIX_PROBE_PORT }
    if (-not $Port) { $Port = Get-PhoenixSmokePort }
    if ($Port -lt 1 -or $Port -gt 65535 -or $Port -in @($script:PhoenixPort,$storePort) -or (Test-PhoenixListener $Port)) {
        throw 'Smoke port must be free and separate from the configured service and test store.'
    }
    $id = 'test_' + [guid]::NewGuid().ToString('N')
    $nanos = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() * 1000000L
    $database = "test_${PID}_${nanos}_$Port"
    $work = Join-Path ([IO.Path]::GetTempPath()) $id
    $config = Join-Path $work 'phoenix.toml'
    $values = @{
        PHOENIX_CONFIG = $config
        PHOENIX_HOME = $work
        PHOENIX_HOST = $script:PhoenixHost
        PHOENIX_PORT = "$Port"
        PHOENIX_SURREAL_NAMESPACE = $script:TestStoreNamespace
        PHOENIX_SURREAL_DATABASE = $database
        PHOENIX_URL = "http://$($script:PhoenixHost):$Port"
        PHOENIX_SMOKE_KEY = [guid]::NewGuid().ToString('N')
    }
    $saved = @{}
    foreach ($key in $values.Keys) { $saved[$key] = [Environment]::GetEnvironmentVariable($key) }
    $ctx = [pscustomobject]@{ Directory=$work; Binary=$binary; Port=$Port; Url=$values.PHOENIX_URL; Saved=$saved; Id=$id }
    $null = New-Item -ItemType Directory -Path $work -ErrorAction Stop
    try {
        $text = @"
default_model = "smoke-chat"
[server]
bind = "$($script:PhoenixHost)"
port = $Port
[auth]
enabled = $($Authentication.IsPresent.ToString().ToLowerInvariant())
secure_cookies = false
[database]
engine = "surreal"
[database.surreal]
endpoint = "$endpoint"
namespace = "$script:TestStoreNamespace"
database = "$database"
[[providers]]
id = "smoke"
enabled = true
kind = "open_ai_compatible"
base_url = "$(Get-OllamaUrl)/v1"
api_key = "env:PHOENIX_SMOKE_KEY"
[[models]]
id = "smoke-chat"
provider = "smoke"
model = "smoke"
"@
        if ($Service) { $text += "`n[service]`nenabled = true`n" }
        [IO.File]::WriteAllText($config,$text,[Text.UTF8Encoding]::new($false))
        foreach ($key in $values.Keys) { [Environment]::SetEnvironmentVariable($key,$values[$key]) }
        return $ctx
    } catch {
        Remove-PhoenixSmokeContext $ctx
        throw
    }
}

function Remove-PhoenixSmokeContext($Context) {
    Restore-TestStoreEnvironment -Saved $Context.Saved
    $expected = Join-Path ([IO.Path]::GetTempPath()) $Context.Id
    $dir = Get-Item -LiteralPath $Context.Directory -Force
    if ($Context.Id -notmatch '^test_[0-9a-f]{32}$' -or $dir.FullName -ne [IO.Path]::GetFullPath($expected) -or
        ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected smoke fixture directory.' }
    Remove-Item -LiteralPath $dir.FullName -Recurse -Force -ErrorAction Stop
}

function Get-PhoenixSmokePort {
    $socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    try {
        $socket.Start()
        return $socket.LocalEndpoint.Port
    } finally { $socket.Stop() }
}
