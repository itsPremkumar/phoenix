# Shared process helpers. Dot-source after Phoenix.Config.ps1.
# Moved from start.ps1 / dev-backend.ps1 (WMI detached launch) and
# setup.ps1 (health-wait loop), behavior preserved.

# Resolve optional CLI dependencies without letting a missing command interrupt
# a provider's fallback selection.
function Get-PhoenixCommandOrNull {
    param([Parameter(Mandatory)][string]$Name)
    try {
        return Get-Command $Name -ErrorAction Stop
    } catch {
        return $null
    }
}

function Test-PhoenixCommandAvailable {
    param([Parameter(Mandatory)][string]$Name)
    return $null -ne (Get-PhoenixCommandOrNull -Name $Name)
}

# Select the first installed command from a caller's ordered fallback list.
function Resolve-PhoenixFirstAvailableCommand {
    param(
        [Parameter(Mandatory)][string[]]$Names,
        [Parameter(Mandatory)][string]$UnavailableMessage
    )
    foreach ($name in $Names) {
        if (Test-PhoenixCommandAvailable -Name $name) { return $name }
    }
    throw $UnavailableMessage
}

# Test the service's readiness endpoint using the canonical configured host.
function Test-PhoenixReady {
    param([Parameter(Mandatory)][int]$Port)
    try {
        $response = Invoke-WebRequest -Uri (Get-PhoenixReadyUrl -Port $Port) `
            -UseBasicParsing -TimeoutSec 2 -ErrorAction Stop
        return ($response.StatusCode -eq 200)
    } catch {
        return $false
    }
}

# Wait for a service readiness probe. Returns the successful attempt number, or
# zero after all attempts. The caller may make its own final probe for logging.
function Wait-PhoenixReady {
    param(
        [Parameter(Mandatory)][int]$Port,
        [int]$Attempts = 30,
        [int]$IntervalMilliseconds = 500
    )
    for ($i = 0; $i -lt $Attempts; $i++) {
        Start-Sleep -Milliseconds $IntervalMilliseconds
        if (Test-PhoenixReady -Port $Port) { return ($i + 1) }
    }
    return 0
}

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
