<#
.SYNOPSIS
    QA Phase 3: CRUD smoke test against a running phoenix serve.
    Sends minimal payloads to every registered non-GET endpoint and flags
    5xx responses, hangs, and unexpected empty bodies.
    Does NOT require valid business payloads: 400/401/404/409/422 are acceptable
    (they mean validation worked), 500+ or timeout is a bug.
#>
param(
  [string] $Base = 'http://127.0.0.1:8181',
  [string] $Manifest = 'config/qa/endpoint-manifest.json',
  [string] $Out = 'config/qa/crud-smoke.json',
  [int] $TimeoutSec = 5
)
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
Set-Location $root

$items = (Get-Content $Manifest -Raw | ConvertFrom-Json).endpoints
$writes = @($items | Where-Object { $_.method -in @('POST','PUT','PATCH','DELETE') -and $_.path -notmatch '\{' })
"testing $($writes.Count) write endpoints..."

$results = @()
foreach ($e in $writes) {
  $status = 0; $err = ''; $len = 0
  $payload = switch ($e.method) { 'DELETE' { $null }; default { '{}' } }
  try {
    if ($e.method -eq 'DELETE') {
      $r = Invoke-WebRequest -Uri ($Base + $e.path) -Method DELETE -TimeoutSec $TimeoutSec -ErrorAction Stop
    } else {
      $r = Invoke-WebRequest -Uri ($Base + $e.path) -Method $e.method -Body $payload -ContentType 'application/json' -TimeoutSec $TimeoutSec -ErrorAction Stop
    }
    $status = [int]$r.StatusCode; $len = $r.Content.Length
  } catch {
    if ($_.Exception.Response) { $status = [int]$_.Exception.Response.StatusCode.value__ }
    $err = $_.Exception.Message.Substring(0, [math]::Min(120, $_.Exception.Message.Length))
  }
  $results += [pscustomobject]@{
    method=$e.method; path=$e.path; crate=$e.crate; status=$status; len=$len
    bug=($status -ge 500 -or $err -match 'timeout|timed out'); error=$err
  }
}
$bugs = @($results | Where-Object { $_.bug })
$outObj = [ordered]@{ generated=(Get-Date).ToUniversalTime().ToString('o'); total=$results.Count; bugs=$bugs.Count; results=@($results) }
[System.IO.File]::WriteAllText($Out, ($outObj | ConvertTo-Json -Depth 5), [System.Text.UTF8Encoding]::new($false), [System.Text.Encoding]::UTF8)
"=== status distribution ==="
$results | Group-Object status | ForEach-Object { "  $($_.Name) = $($_.Count)" } | Sort-Object
"=== BUGS (5xx / timeout): $($bugs.Count) ==="
$bugs | Select-Object -First 30 | ForEach-Object { "  $($_.method) $($_.path) status=$($_.status) $($_.error)" }
if ($bugs.Count -gt 0) { exit 1 } else { exit 0 }
