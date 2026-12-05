<#
.SYNOPSIS
    End-to-end check of the Bot Mode kanban path.

.DESCRIPTION
    Drives a real Phoenix server through the path a person uses when they ask
    a kanban bot to raise a card from a chat:

      1. start the freshly built `phoenix serve`
      2. bind an IM channel to a bot (allowlist + reply callback)
      3. send a signed webhook carrying `/card create <title>`
      4. assert the reply names the card, the card is on the board, and the
         card is owned by the bound bot

    The webhook reply is delivered to a local callback listener, so the reply
    is checked as the platform would receive it — not only in the HTTP
    response of the inbound request.

.EXAMPLE
    ./powershell/qa/smoke/verify-botmode-kanban.ps1
#>
[CmdletBinding()]
param(
    [string]$BaseUrl = '',
    [string]$Channel = 'webhook',
    [string]$BotName = 'kanban-bot',
    [string]$Secret = 'verify-secret',
    [int]$CallbackPort = 8319
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\..\shared\Phoenix.Config.ps1')
if ([string]::IsNullOrWhiteSpace($BaseUrl)) { $BaseUrl = Get-PhoenixUrl }
$repoRoot = Split-Path -Parent $PSScriptRoot | Split-Path -Parent | Split-Path -Parent
$exe = Join-Path $repoRoot 'target\debug\phoenix.exe'

$script:Failures = New-Object System.Collections.Generic.List[string]

function Write-Step([string]$message) {
    Write-Host "==> $message" -ForegroundColor Cyan
}

function Write-Ok([string]$message) {
    Write-Host "    OK  $message" -ForegroundColor Green
}

function Write-Bad([string]$message) {
    Write-Host "    FAIL $message" -ForegroundColor Red
    $script:Failures.Add($message)
}

function Assert-True([bool]$condition, [string]$message) {
    if ($condition) { Write-Ok $message } else { Write-Bad $message }
}

function Get-Signature([byte[]]$body, [string]$secret) {
    $h = [System.Security.Cryptography.HMACSHA256]::new()
    $h.Key = [System.Text.Encoding]::UTF8.GetBytes($secret)
    $hash = $h.ComputeHash($body)
    return 'sha256=' + (($hash | ForEach-Object { $_.ToString('x2') }) -join '')
}

function Invoke-Api([string]$method, [string]$path, $payload = $null) {
    $params = @{
        Uri = "$BaseUrl$path"
        Method = $method
        TimeoutSec = 120
        UseBasicParsing = $true
    }
    if ($null -ne $payload) {
        $params.Body = ($payload | ConvertTo-Json -Depth 12 -Compress)
        $params.ContentType = 'application/json'
    }
    try {
        $response = Invoke-WebRequest @params
        return [pscustomobject]@{
            Status = [int]$response.StatusCode
            Body = $response.Content
        }
    } catch {
        $status = 0
        $body = ''
        if ($_.Exception.PSObject.Properties.Name -contains 'Response' -and $_.Exception.Response) {
            $status = [int]$_.Exception.Response.StatusCode
            try {
                $reader = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream())
                $body = $reader.ReadToEnd()
            } catch { }
        }
        return [pscustomobject]@{ Status = $status; Body = $body }
    }
}

# ── the reply callback ───────────────────────────────────────────────────────
# The reply must reach the channel the way a real platform would receive it.
# A background job owns the listener and writes each received body to a file,
# because a job's output stream is not reachable from the parent process.
$callbackDir = Join-Path $repoRoot '.tmp\kanban-callback'
$listenerJob = $null

function Start-CallbackListener([int]$port) {
    Remove-Item $callbackDir -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $callbackDir | Out-Null
    $prefix = "http://$($script:PhoenixHost):$port/"
    $script:listenerJob = Start-Job -ScriptBlock {
        param($prefix, $outDir)
        $l = New-Object System.Net.HttpListener
        $l.Prefixes.Add($prefix)
        $l.Start()
        $n = 0
        while ($l.IsListening) {
            try {
                $ctx = $l.GetContext()
                $reader = New-Object System.IO.StreamReader($ctx.Request.InputStream)
                $body = $reader.ReadToEnd()
                $n++
                Set-Content -Path (Join-Path $outDir "reply-$n.json") -Value $body -Encoding UTF8
                $bytes = [System.Text.Encoding]::UTF8.GetBytes('{"ok":true}')
                $ctx.Response.StatusCode = 200
                $ctx.Response.OutputStream.Write($bytes, 0, $bytes.Length)
                $ctx.Response.Close()
            } catch { break }
        }
    } -ArgumentList $prefix, $callbackDir
    # Wait for the listener to actually own the port.
    for ($i = 0; $i -lt 30; $i++) {
        Start-Sleep -Milliseconds 300
        if (Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue) { return }
    }
    Write-Bad "the callback listener never bound port $port"
}

function Get-CallbackCount {
    if (-not (Test-Path $callbackDir)) { return 0 }
    return (Get-ChildItem $callbackDir -File -ErrorAction SilentlyContinue | Measure-Object).Count
}

# ── 1. start the server ──────────────────────────────────────────────────────
Write-Step 'starting the freshly built phoenix server'
if (-not (Test-Path $exe)) {
    Write-Bad "the binary is missing: $exe"
    exit 1
}

$existing = Get-NetTCPConnection -State Listen -LocalPort $script:PhoenixPort -ErrorAction SilentlyContinue
foreach ($conn in $existing) {
    Write-Step "stopping the server already on $($script:PhoenixPort) (PID $($conn.OwningProcess))"
    Stop-Process -Id $conn.OwningProcess -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Seconds 3

$env:PHOENIX_WEBHOOK_SECRET = $Secret
# An environment variable NAME cannot contain a subexpression, so the
# per-channel name is computed first and set by path.
$secretVar = 'PHOENIX_WEBHOOK_SECRET_' + ($Channel.ToUpper().Replace('-', '_'))
Set-Item -Path "env:$secretVar" -Value $Secret
$serverLog = Join-Path $repoRoot '.tmp\verify-server.log'
$server = Start-Process -FilePath $exe -ArgumentList 'serve' -WorkingDirectory $repoRoot `
    -RedirectStandardOutput $serverLog -RedirectStandardError "$serverLog.err" `
    -WindowStyle Hidden -PassThru

$ready = $false
for ($i = 0; $i -lt 90; $i++) {
    Start-Sleep -Seconds 2
    try {
        $health = Invoke-WebRequest -Uri "$BaseUrl/api/health" -TimeoutSec 5 -UseBasicParsing
        if ($health.StatusCode -eq 200) { $ready = $true; break }
    } catch { }
    if ($server.HasExited) { break }
}
if (-not $ready) {
    Write-Bad 'the server did not become healthy'
    if (Test-Path "$serverLog.err") { Get-Content "$serverLog.err" -Tail 40 }
    exit 1
}
Write-Ok "the server is healthy (PID $($server.Id))"

try {
    # ── 2. the bot ───────────────────────────────────────────────────────────
    Write-Step 'creating the kanban bot'
    $bots = Invoke-Api 'GET' '/api/bots'
    $botId = $null
    if ($bots.Status -eq 200) {
        $parsed = $bots.Body | ConvertFrom-Json
        $rows = if ($parsed.data) { $parsed.data } elseif ($parsed.bots) { $parsed.bots } else { $parsed }
        $existingBot = $rows | Where-Object { $_.name -eq $BotName } | Select-Object -First 1
        if ($existingBot) { $botId = $existingBot.id }
    }
    if (-not $botId) {
        $created = Invoke-Api 'POST' '/api/bots' @{
            name = $BotName
            role = 'kanban'
            soul = 'Raises and tracks kanban cards for the operator.'
        }
        if ($created.Status -ge 400) {
            Write-Bad "could not create the bot: HTTP $($created.Status) $($created.Body)"
        } else {
            $createdJson = $created.Body | ConvertFrom-Json
            $botId = [string]$createdJson.bot.id
            if (-not $botId) { $botId = [string]$createdJson.id }
            if (-not $botId) { $botId = [string]$createdJson.name }
            Write-Ok "created the bot $BotName ($botId)"
        }
    } else {
        Write-Ok "reusing the bot $BotName ($botId)"
    }
    Assert-True ([bool]$botId) 'a bot is available to bind the channel to'

    # ── 3. bind the channel ──────────────────────────────────────────────────
    Write-Step "binding the $Channel channel to the bot"
    Start-CallbackListener $CallbackPort
    $bind = Invoke-Api 'POST' "/api/channels/$Channel/bind-bot" @{
        bot_id = $botId
        allowed_users = @('operator-1')
        allowed_chats = @('ops-room')
        callback_url = "http://$($script:PhoenixHost):$CallbackPort/hook"
        admin_principals = @('operator-1')
    }
    if ($bind.Status -ge 400) {
        Write-Bad "could not bind the channel: HTTP $($bind.Status) $($bind.Body)"
    } else {
        $binding = ($bind.Body | ConvertFrom-Json).binding
        Write-Ok "bound: bot=$($binding.bot_id) users=$($binding.allowed_users -join ',')"
        Assert-True ([bool]$binding.bot_id) 'the binding names a bot'
        Assert-True ($binding.allowed_users.Count -gt 0) 'the binding carries an allowlist'
    }

    $readback = Invoke-Api 'GET' "/api/channels/$Channel/bind-bot"
    Assert-True ($readback.Status -eq 200) 'the binding reads back'

    # ── 4. the kanban command through the channel ────────────────────────────
    $title = 'Bot Mode kanban card'
    $text = "/card create $title"
    Write-Step "sending the signed webhook: $text"
    $payload = @{
        chat_id = 'ops-room'
        text = $text
        sender_id = 'operator-1'
        sender_name = 'Operator One'
        message_id = [guid]::NewGuid().ToString()
    } | ConvertTo-Json -Compress
    $body = [System.Text.Encoding]::UTF8.GetBytes($payload)
    $signature = Get-Signature $body $Secret
    $headers = @{ 'x-phoenix-signature' = $signature }

    $inbound = $null
    try {
        $inbound = Invoke-WebRequest -Uri "$BaseUrl/api/channels/webhook/$Channel" -Method POST `
            -Headers $headers -Body $body -ContentType 'application/json' -TimeoutSec 180 -UseBasicParsing
        $status = [int]$inbound.StatusCode
        $content = $inbound.Content
    } catch {
        $status = 0
        $content = $_.Exception.Message
    }
    Write-Step "the inbound request answered: HTTP $status"
    if ($status -ne 200) {
        Write-Bad "the webhook did not answer 200: $content"
    } else {
        Write-Ok 'the webhook accepted the signed message'
    }

    $reply = ''
    $cardId = ''
    try {
        $parsed = $content | ConvertFrom-Json
        $reply = [string]$parsed.reply
        $cardId = [string]$parsed.card_id
    } catch { }
    Write-Step "the reply was: $reply"

    Assert-True ($reply -match 'Created card') 'the reply says the card was created'
    Assert-True ($reply -notmatch 'not permitted') 'the kanban command was not refused by the channel policy'
    Assert-True ($reply -notmatch 'Unknown command') 'the kanban command was recognised'
    Assert-True ($reply -notmatch 'not implemented') 'the kanban command has a handler'

    # The reply must also reach the channel's callback, not only the response.
    $delivered = $false
    for ($i = 0; $i -lt 30; $i++) {
        Start-Sleep -Milliseconds 500
        if ((Get-CallbackCount) -gt 0) { $delivered = $true; break }
    }
    Assert-True $delivered 'the reply was delivered to the channel callback'
    if ($delivered) {
        $cb = Get-ChildItem $callbackDir -File | Select-Object -First 1
        $cbBody = Get-Content $cb.FullName -Raw
        $preview = $cbBody.Substring(0, [Math]::Min(220, $cbBody.Length))
        Write-Step "the callback received: $preview"
    }

    # ── 5. the card is on the board ──────────────────────────────────────────
    Write-Step 'reading the board back'
    $cards = Invoke-Api 'GET' "/api/plugins/phoenix.kanban.core/v1/cards?board_id=default"
    if ($cards.Status -ne 200) {
        Write-Bad "the board did not answer: HTTP $($cards.Status) $($cards.Body)"
    } else {
        $cardRows = ($cards.Body | ConvertFrom-Json).cards
        $match = $cardRows | Where-Object { $_.title -eq $title } | Select-Object -First 1
        Assert-True ($null -ne $match) 'the card is on the board'
        if ($match) {
            Write-Ok "the card: id=$($match.id) status=$($match.status) assignee=$($match.assignee)"
            Assert-True ($match.assignee -eq $BotName) 'the card is owned by the bound bot'
        }
    }
} finally {
    if ($listenerJob) {
        Stop-Job $listenerJob -ErrorAction SilentlyContinue
        Remove-Job $listenerJob -Force -ErrorAction SilentlyContinue
    }
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
}

Write-Step 'summary'
if ($script:Failures.Count -eq 0) {
    Write-Host 'ALL CHECKS PASSED' -ForegroundColor Green
    exit 0
}
Write-Host "$($script:Failures.Count) CHECK(S) FAILED:" -ForegroundColor Red
foreach ($failure in $script:Failures) { Write-Host " - $failure" -ForegroundColor Red }
exit 1
