<#
.SYNOPSIS
    QA Phase 3: CRUD smoke test against a running phoenix serve.
    Sends minimal payloads to every registered non-GET endpoint and flags
    5xx responses, hangs, and unexpected empty bodies.
    Does NOT require valid business payloads: 400/401/404/409/422 are acceptable
    (they mean validation worked), 500+ or timeout is a bug.
#>
param(
  [string] $Base = '',
  [string] $Manifest = 'qa/endpoint-manifest.json',
  [string] $Out = 'qa/crud-smoke.json',
  [int] $TimeoutSec = 5
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../../shared/Phoenix.Config.ps1')
if (-not $Base) { throw 'Pass -Base explicitly for an isolated test gateway.' }
$uri = [uri]$Base
if (-not $uri.IsLoopback -or $uri.Scheme -notin @('http','https') -or $uri.UserInfo -or
    $uri.Port -eq $script:PhoenixPort -or $uri.AbsolutePath -ne '/' -or $uri.Query -or $uri.Fragment) {
    throw 'Refusing to run write probes against a non-isolated target.'
}
$Base = $Base.TrimEnd('/')
if (-not [IO.Path]::IsPathRooted($Manifest)) { $Manifest = Join-Path $script:RepoRoot $Manifest }
if (-not [IO.Path]::IsPathRooted($Out)) { $Out = Join-Path $script:RepoRoot $Out }

if (-not (Test-Path -LiteralPath $Manifest)) {
  throw "endpoint manifest not found: $Manifest"
}
$items = (Get-Content $Manifest -Raw | ConvertFrom-Json).endpoints
if (-not $items -or @($items).Count -eq 0) {
  # An empty/stale manifest used to make this gate pass without sending a
  # single request. Fail closed.
  throw "endpoint manifest $Manifest has no endpoints"
}
$writes = @($items | Where-Object { $_.method -in @('POST','PUT','PATCH','DELETE') -and $_.path -notmatch '\{' })
if ($writes.Count -eq 0) {
  throw "endpoint manifest $Manifest has no write endpoints; refusing to report a green smoke run"
}
"testing $($writes.Count) write endpoints..."

$results = @()
foreach ($e in $writes) {
  $status = 0; $err = ''; $len = 0
  $payload = switch ($e.method) { 'DELETE' { $null }; default { '{}' } }
  try {
    if ($e.method -eq 'DELETE') {
      $r = Invoke-WebRequest -UseBasicParsing -MaximumRedirection 0 -Uri ($Base + $e.path) -Method DELETE -TimeoutSec $TimeoutSec -ErrorAction Stop
    } else {
      $r = Invoke-WebRequest -UseBasicParsing -MaximumRedirection 0 -Uri ($Base + $e.path) -Method $e.method -Body $payload -ContentType 'application/json' -TimeoutSec $TimeoutSec -ErrorAction Stop
    }
    $status = [int]$r.StatusCode; $len = $r.Content.Length
  } catch {
    if ($_.Exception.Response) { $status = [int]$_.Exception.Response.StatusCode.value__ }
    $err = $_.Exception.Message.Substring(0, [math]::Min(120, $_.Exception.Message.Length))
  }
  # A request that never received an HTTP response (status 0: connection
  # refused, DNS/TLS failure, server down) used to be recorded as non-bug, so
  # the smoke test could report success against a completely dead server.
  # A 2xx with an empty body on a method that must return JSON is also a bug;
  # the script's contract promises to flag "unexpected empty bodies".
  $noResponse = ($status -eq 0)
  $emptyJson = ($e.method -ne 'DELETE' -and $status -ge 200 -and $status -lt 300 -and $len -eq 0)
  $results += [pscustomobject]@{
    method=$e.method; path=$e.path; crate=$e.crate; status=$status; len=$len
    bug=(($status -ge 300 -and $status -lt 400) -or $noResponse -or $emptyJson -or $status -ge 500 -or $err -match 'timeout|timed out|connection refused|could not connect|name resolution'); error=$err
  }
}
$bugs = @($results | Where-Object { $_.bug })
$outObj = [ordered]@{ generated=(Get-Date).ToUniversalTime().ToString('o'); total=$results.Count; bugs=$bugs.Count; results=@($results) }
[System.IO.File]::WriteAllText($Out, ($outObj | ConvertTo-Json -Depth 5), [System.Text.UTF8Encoding]::new($false))
"=== status distribution ==="
$results | Group-Object status | ForEach-Object { "  $($_.Name) = $($_.Count)" } | Sort-Object
"=== BUGS (5xx / timeout): $($bugs.Count) ==="
$bugs | Select-Object -First 30 | ForEach-Object { "  $($_.method) $($_.path) status=$($_.status) $($_.error)" }
if ($bugs.Count -gt 0) { exit 1 } else { exit 0 }
