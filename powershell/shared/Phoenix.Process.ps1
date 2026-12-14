# Shared process helpers. Dot-source after Phoenix.Config.ps1.
# Moved from start.ps1 / dev-backend.ps1 (WMI detached launch) and
# setup.ps1 (health-wait loop), behavior preserved.

# Launch detached through WMI so the child is parented by WmiPrvSE.exe and
# survives harness/session restarts. Returns the Win32_ProcessCreate result;
# Callers must check ReturnValue.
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
            $resp = Invoke-WebRequest -Uri $Url -UseBasicParsing -MaximumRedirection 0 -TimeoutSec $TimeoutSec
            if ($resp.StatusCode -eq 200) { return $true }
        }
        catch {
            # Not answering yet; fall through to the wait below.
        }
        if ($i -lt ($Attempts - 1)) { Start-Sleep -Seconds 1 }
    }
    return $false
}

# A port identifies a listener, never permission to terminate it.
function Stop-BackendOnPort {
    param([int]$listenPort, [System.Diagnostics.Process]$OwnedProcess)
    if ($OwnedProcess -and -not $OwnedProcess.HasExited) {
        $OwnedProcess.Kill()
        $OwnedProcess.WaitForExit()
    }
    if (Test-PhoenixListener -Port $listenPort) {
        throw "Port $listenPort is occupied by another process. Choose a different development port."
    }
}

function Test-PhoenixListener {
    param([ValidateRange(1,65535)][int]$Port)
    $listeners = [Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners()
    return $listeners.Port -contains $Port
}
