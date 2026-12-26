# The tray's state-file helpers are exercised without starting WinForms or
# probing a user session.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$trayPath = Join-Path $root 'powershell/runtime/tray.ps1'
$tokens = $null
$parseErrors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($trayPath, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors -and $parseErrors.Count -gt 0) { throw "Tray parse failed: $($parseErrors[0].Message)" }

foreach ($name in @('Get-PhoenixStateFileContent', 'Remove-PhoenixStateFileIfOwned')) {
    $function = $ast.Find({
        param($node)
        $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $name
    }, $true)
    if (-not $function) { throw "Tray state helper is missing: $name" }
    . ([scriptblock]::Create($function.Extent.Text))
}

$stateDir = Join-Path ([System.IO.Path]::GetTempPath()) ("phoenix-tray-state-" + [guid]::NewGuid().ToString('N'))
[void][System.IO.Directory]::CreateDirectory($stateDir)
try {
    $missing = Join-Path $stateDir 'missing.state'
    if ($null -ne (Get-PhoenixStateFileContent -Path $missing -Description 'missing fixture')) {
        throw 'A missing state file must be reported as absent.'
    }

    $pidPath = Join-Path $stateDir 'tray.pid'
    [System.IO.File]::WriteAllText($pidPath, $PID.ToString())
    Remove-PhoenixStateFileIfOwned -Path $pidPath -OwnerMarker $PID.ToString() -Description 'pid fixture' -ExactMatch
    if (Test-Path -LiteralPath $pidPath) { throw 'The owning tray pid file was not removed.' }

    [System.IO.File]::WriteAllText($pidPath, '987654321')
    Remove-PhoenixStateFileIfOwned -Path $pidPath -OwnerMarker $PID.ToString() -Description 'foreign pid fixture' -ExactMatch
    if (-not (Test-Path -LiteralPath $pidPath)) { throw 'A foreign tray pid file must be preserved.' }

    $heartbeatPath = Join-Path $stateDir 'tray.heartbeat'
    [System.IO.File]::WriteAllText($heartbeatPath, "1234567890 pid=$PID icon=present ready=1")
    Remove-PhoenixStateFileIfOwned -Path $heartbeatPath -OwnerMarker "pid=$PID" -Description 'heartbeat fixture'
    if (Test-Path -LiteralPath $heartbeatPath) { throw 'The owning tray heartbeat was not removed.' }

    [System.IO.File]::WriteAllText($heartbeatPath, '1234567890 pid=987654321 icon=present ready=1')
    Remove-PhoenixStateFileIfOwned -Path $heartbeatPath -OwnerMarker "pid=$PID" -Description 'foreign heartbeat fixture'
    if (-not (Test-Path -LiteralPath $heartbeatPath)) { throw 'A foreign tray heartbeat must be preserved.' }

    $source = [System.IO.File]::ReadAllText($trayPath)
    if ($source -notmatch 'Stop-Process -Id \$recordedPid -Force -ErrorAction Stop') {
        throw 'Stale tray takeover must report a failed stop instead of silently continuing.'
    }
    if ($source -notmatch 'the tray quit marker could not be written') {
        throw 'A failed tray quit marker write must be reported.'
    }
    Write-Host 'Phoenix.Tray tests passed'
}
finally {
    Remove-Item -LiteralPath $stateDir -Recurse -Force -ErrorAction Stop
}
