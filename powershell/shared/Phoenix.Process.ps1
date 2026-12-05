# Shared process helpers. Dot-source after Phoenix.Config.ps1.
# Moved from start.ps1 / dev-backend.ps1 (WMI detached launch) and
# setup.ps1 (health-wait loop), behavior preserved.

# Launch detached through WMI so the child is parented by WmiPrvSE.exe and
# survives harness/session restarts. Returns the Win32_ProcessCreate result;
# callers decide whether a nonzero ReturnValue is fatal (start.ps1 checks,
# dev-backend.ps1 logs the PID either way — both preserved).
function Start-DetachedViaWmi {
    param(
        [Parameter(Mandatory = $true)][string]$CommandLine,
        [Parameter(Mandatory = $true)][string]$WorkingDirectory
    )
    return Invoke-CimMethod -ClassName Win32_Process -MethodName Create `
        -Arguments @{ CommandLine = $CommandLine; CurrentDirectory = $WorkingDirectory }
}

# Poll a health URL until it answers HTTP 200. Returns $true when ready.
# Sleeps one second between attempts (including non-200 responses, which the
# old inline loops retried immediately).
function Wait-PhoenixHealth {
    param(
        [Parameter(Mandatory = $true)][string]$Url,
        [int]$Attempts = 60,
        [int]$TimeoutSec = 2
    )
    for ($i = 0; $i -lt $Attempts; $i++) {
        try {
            $resp = Invoke-WebRequest -Uri $Url -UseBasicParsing -TimeoutSec $TimeoutSec
            if ($resp.StatusCode -eq 200) { return $true }
        }
        catch {
            # Not answering yet; fall through to the wait below.
        }
        if ($i -lt ($Attempts - 1)) { Start-Sleep -Seconds 1 }
    }
    return $false
}

# Stop whatever is listening on a port (dev-backend.ps1 behavior, preserved).
function Stop-BackendOnPort([int]$listenPort) {
    $conns = Get-NetTCPConnection -State Listen -LocalPort $listenPort -ErrorAction SilentlyContinue
    foreach ($conn in $conns) {
        if ($conn.OwningProcess -gt 0) {
            Write-DevStep "Stopping existing backend (PID $($conn.OwningProcess)) on port $listenPort"
            Stop-Process -Id $conn.OwningProcess -Force -ErrorAction SilentlyContinue
        }
    }
}
