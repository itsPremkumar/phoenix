# Exercise crash recovery only on the supervisor and child owned by this fixture.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../lib/Phoenix.Smoke.ps1')

function Get-SmokeChild {
    if ($supervisor.HasExited) { throw "Supervisor exited ($($supervisor.ExitCode))." }
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($supervisor.Id)" |
        Where-Object { $_.ExecutablePath -eq $ctx.Binary })
    if ($children.Count -ne 1) { throw 'Expected exactly one owned Phoenix child.' }
    $child = Get-Process -Id $children[0].ProcessId -ErrorAction Stop
    if ($child.Path -ne $ctx.Binary -or $child.StartTime -lt $supervisor.StartTime -or
        $child.StartTime.ToString('yyyyMMddHHmmss') -ne $children[0].CreationDate.ToString('yyyyMMddHHmmss')) {
        throw 'Supervisor child identity changed.'
    }
    return $child
}

function Assert-SmokeService {
    if (-not (Wait-PhoenixHealth -Url "$($ctx.Url)/api/ready")) { throw 'Service did not reach readiness.' }
    $status = & $ctx.Binary service status --json
    if ($LASTEXITCODE -ne 0 -or ($status | Out-String | ConvertFrom-Json).state -ne 'running') {
        throw 'Expected a running supervisor.'
    }
    & $ctx.Binary service health
    if ($LASTEXITCODE -ne 0) { throw 'Service health failed.' }
}

$ctx = New-PhoenixSmokeContext -Service
$supervisor = $null
try {
    Push-Location -LiteralPath $ctx.Directory
    try {
        $supervisor = Start-Process -FilePath $ctx.Binary -ArgumentList @('service','run') -PassThru -WindowStyle Hidden `
            -WorkingDirectory $ctx.Directory -RedirectStandardOutput (Join-Path $ctx.Directory 'supervisor.out') `
            -RedirectStandardError (Join-Path $ctx.Directory 'supervisor.err')
        try {
            Assert-SmokeService
            $child = Get-SmokeChild
            $child.Kill()
            if (-not $child.WaitForExit(5000)) { throw 'Fixture child did not exit.' }
            Assert-SmokeService
            $replacement = Get-SmokeChild
            if ($replacement.Id -eq $child.Id) { throw 'Child was not replaced.' }
            $journal = Join-Path $ctx.Directory 'service/journal.json'
            $parsed = Get-Content -LiteralPath $journal -Raw | ConvertFrom-Json
            if ($parsed.total_starts -lt 2) { throw 'Missing recovery journal entry.' }
        } finally {
            if (-not $supervisor.HasExited) {
                & $ctx.Binary service stop
                if ($LASTEXITCODE -ne 0 -or -not $supervisor.WaitForExit(15000)) {
                    throw 'Owned service failed clean shutdown. Fixture retained for diagnosis.'
                }
            }
        }
    } finally { Pop-Location }
} finally {
    if ($supervisor -and -not $supervisor.HasExited) {
        Restore-TestStoreEnvironment -Saved $ctx.Saved
        Write-Warning "Inspect the owned fixture at $($ctx.Directory)."
    } else { Remove-PhoenixSmokeContext $ctx }
}
Write-Ok 'Supervisor recovery passed'
