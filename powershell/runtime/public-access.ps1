<#
.SYNOPSIS
Reports whether this machine can serve a public link, and optionally tests an inbound port.

.DESCRIPTION
Read-only by default. It collects the local interfaces, the public IPv4 address,
global IPv6 addresses, CGNAT evidence from a traceroute, the router admin status,
UPnP IGD discovery, firewall profiles and the listeners on the test port.

With -LiveTest and -AllowFirewallChange (elevated) it adds a temporary inbound
firewall rule, starts a temporary listener, checks the port from the internet with
check-host.net, then removes the rule and the listener in every case.

Nothing is hardcoded: the test port defaults to the Phoenix port in
config/endpoints.json, and the router URL comes from the default gateway.

.EXAMPLE
./powershell/runtime/public-access.ps1

.EXAMPLE
./powershell/runtime/public-access.ps1 -Json

.EXAMPLE
./powershell/runtime/public-access.ps1 -LiveTest -AllowFirewallChange -Port 8899
#>
[CmdletBinding()]
param(
    # 0 means the Phoenix port from config/endpoints.json.
    [int]$Port = 0,
    [int]$TimeoutSeconds = 10,
    [switch]$LiveTest,
    [switch]$AllowFirewallChange,
    [switch]$SkipExternalCheck,
    [switch]$Json
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $Root 'powershell/shared/Phoenix.Config.ps1')
. (Join-Path $Root 'powershell/shared/PublicAccess.ps1')

# Stable service constants. One owning list; nothing else repeats these.
$PublicIpv4Services = @('https://api.ipify.org', 'https://ifconfig.me/ip')
$ExternalCheckService = 'https://check-host.net'
$ExternalCheckWaitSeconds = 6
$TraceTarget = '1.1.1.1'      # public resolver used only as a traceroute landmark
$TraceMaxHops = 6
$TraceHopTimeoutMs = 500
$UpnpSearchTarget = 'urn:schemas-upnp-org:device:InternetGatewayDevice:1'
$SsdpAddress = '239.255.255.250'
$SsdpPort = 1900

if ($Port -eq 0) { $Port = $script:PhoenixPort }
if ($Port -lt 1 -or $Port -gt 65535) { throw "Port $Port is outside 1..65535." }

function Get-PublicIpv4 {
    param([int]$TimeoutSeconds, [string[]]$Services)
    foreach ($service in $Services) {
        try {
            $value = [string](Invoke-RestMethod -Uri $service -TimeoutSec $TimeoutSeconds)
            if (-not [string]::IsNullOrWhiteSpace($value)) { return $value.Trim() }
        } catch {
            Write-Verbose "public IPv4 lookup failed at ${service}: $($_.Exception.Message)"
        }
    }
    return $null
}

function Get-InteractiveNetwork {
    $interfaces = @()
    foreach ($configuration in (Get-NetIPConfiguration)) {
        if ($configuration.NetAdapter.Status -ne 'Up') { continue }
        $interfaces += [pscustomobject]@{
            Interface = $configuration.InterfaceAlias
            MacAddress = $configuration.NetAdapter.MacAddress
            LinkSpeed = $configuration.NetAdapter.LinkSpeed
            IPv4 = @($configuration.IPv4Address.IPAddress)
            Gateway = @($configuration.IPv4DefaultGateway.NextHop)
            Dns = @($configuration.DNSServer.ServerAddresses)
        }
    }
    return $interfaces
}

function Get-GlobalIpv6 {
    $addresses = @()
    foreach ($address in (Get-NetIPAddress -AddressFamily IPv6)) {
        $addresses += [pscustomobject]@{
            AddressFamily = $address.AddressFamily.ToString()
            AddressState = $address.AddressState.ToString()
            PrefixOrigin = $address.PrefixOrigin.ToString()
            SuffixOrigin = $address.SuffixOrigin.ToString()
            IPAddress = $address.IPAddress
        }
    }
    return @(Select-GlobalIpv6Address -Addresses $addresses)
}

function Get-RouterStatus {
    param([string]$Gateway, [int]$TimeoutSeconds)
    foreach ($scheme in @('http', 'https')) {
        $url = "${scheme}://$Gateway/"
        $request = [System.Net.WebRequest]::Create($url)
        $request.Method = 'GET'
        $request.Timeout = $TimeoutSeconds * 1000
        $request.AllowAutoRedirect = $false
        try {
            $response = $request.GetResponse()
            $status = [int]$response.StatusCode
            $response.Close()
            return [pscustomobject]@{ Url = $url; Status = $status; Reachable = $true }
        } catch [System.Net.WebException] {
            $webResponse = $_.Exception.Response
            if ($webResponse) {
                $status = [int]$webResponse.StatusCode
                $webResponse.Close()
                return [pscustomobject]@{ Url = $url; Status = $status; Reachable = $true }
            }
            Write-Verbose "router probe failed at ${url}: $($_.Exception.Message)"
        }
    }
    return [pscustomobject]@{ Url = "http://$Gateway/"; Status = $null; Reachable = $false }
}

function Get-UpnpIgd {
    param([int]$TimeoutSeconds)
    $result = [ordered]@{ Found = $false; Location = $null; Server = $null }
    $udp = New-Object System.Net.Sockets.UdpClient(0)
    try {
        $udp.Client.ReceiveTimeout = $TimeoutSeconds * 1000
        $message = "M-SEARCH * HTTP/1.1`r`nHOST: ${SsdpAddress}:${SsdpPort}`r`nMAN: `"ssdp:discover`"`r`nMX: 2`r`nST: $UpnpSearchTarget`r`n`r`n"
        $bytes = [System.Text.Encoding]::ASCII.GetBytes($message)
        $sent = $udp.Send($bytes, $bytes.Length, $SsdpAddress, $SsdpPort)
        if ($sent -le 0) { throw 'The SSDP search could not be sent.' }
        $remote = New-Object System.Net.IPEndPoint([System.Net.IPAddress]::Any, 0)
        $data = $udp.Receive([ref]$remote)
        $text = [System.Text.Encoding]::ASCII.GetString($data)
        $result.Found = $true
        $result.Location = [regex]::Match($text, '(?im)^LOCATION:\s*(.+)$').Groups[1].Value.Trim()
        $result.Server = [regex]::Match($text, '(?im)^SERVER:\s*(.+)$').Groups[1].Value.Trim()
    } catch {
        Write-Verbose "no UPnP IGD response: $($_.Exception.Message)"
    } finally {
        $udp.Close()
    }
    return [pscustomobject]$result
}

function Get-ProcessName {
    param([int]$Id)
    try {
        return (Get-Process -Id $Id).ProcessName
    } catch {
        Write-Verbose "the process $Id exited during the report."
        return 'unknown'
    }
}

function Get-PortListeners {
    param([int]$Port)
    $listeners = @()
    foreach ($connection in (Get-NetTCPConnection -State Listen)) {
        if ($connection.LocalPort -ne $Port) { continue }
        $listeners += [pscustomobject]@{
            Address = $connection.LocalAddress
            Port = $connection.LocalPort
            Process = Get-ProcessName -Id $connection.OwningProcess
            Pid = $connection.OwningProcess
        }
    }
    return $listeners
}

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-TestFirewallRuleName {
    param([int]$Port)
    return "Phoenix public access test $Port"
}

function Add-TestFirewallRule {
    param([int]$Port)
    $name = Get-TestFirewallRuleName -Port $Port
    $existing = @(Get-NetFirewallRule | Where-Object { $_.DisplayName -eq $name })
    if ($existing.Count -gt 0) { throw "A firewall rule named '$name' already exists; remove it first." }
    return New-NetFirewallRule -DisplayName $name -Direction Inbound -Protocol TCP -LocalPort $Port -Action Allow -Profile Any
}

function Remove-TestFirewallRule {
    param([int]$Port)
    $name = Get-TestFirewallRuleName -Port $Port
    $rules = @(Get-NetFirewallRule | Where-Object { $_.DisplayName -eq $name })
    if ($rules.Count -eq 0) { return }
    try {
        Remove-NetFirewallRule -InputObject $rules
    } catch {
        Write-Warning "Could not remove firewall rule '$name': $($_.Exception.Message)"
    }
}

function Start-TestListener {
    param([int]$Port, [int]$TimeoutSeconds)
    $job = Start-Job -ArgumentList $Port -ScriptBlock {
        param([int]$Port)
        $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Any, $Port)
        $listener.Start()
        try {
            while ($true) {
                $client = $listener.AcceptTcpClient()
                $stream = $client.GetStream()
                $body = 'ok'
                $response = "HTTP/1.1 200 OK`r`nContent-Type: text/plain`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n$body"
                $bytes = [System.Text.Encoding]::ASCII.GetBytes($response)
                $stream.Write($bytes, 0, $bytes.Length)
                $client.Close()
            }
        } finally {
            $listener.Stop()
        }
    }
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if (@(Get-NetTCPConnection -State Listen | Where-Object { $_.LocalPort -eq $Port }).Count -gt 0) { return $job }
        Start-Sleep -Milliseconds 250
    }
    Stop-Job -Job $job
    Remove-Job -Job $job
    throw "The temporary listener did not start on port $Port."
}

function Stop-TestListener {
    param([object]$Job)
    try {
        Stop-Job -Job $Job
        Remove-Job -Job $Job
    } catch {
        Write-Warning "Could not stop the temporary listener: $($_.Exception.Message)"
    }
}

function Test-LocalTcp {
    param([string]$TargetHost, [int]$TargetPort, [int]$TimeoutSeconds)
    $client = [System.Net.Sockets.TcpClient]::new()
    try {
        $task = $client.ConnectAsync($TargetHost, $TargetPort)
        if (-not $task.Wait($TimeoutSeconds * 1000)) { return $false }
        return $client.Connected
    } catch {
        Write-Verbose "local TCP probe failed: $($_.Exception.Message)"
        return $false
    } finally {
        $client.Close()
    }
}

function Test-ExternalTcp {
    param([string]$TargetHost, [int]$TargetPort, [int]$TimeoutSeconds)
    $headers = @{ Accept = 'application/json' }
    $query = [uri]::EscapeDataString("${TargetHost}:${TargetPort}")
    $start = Invoke-RestMethod -Uri "$ExternalCheckService/check-tcp?host=$query&max_nodes=2" -Headers $headers -TimeoutSec $TimeoutSeconds
    if (-not $start.request_id) { throw 'The external check service did not return a request id.' }
    Start-Sleep -Seconds $ExternalCheckWaitSeconds
    $result = Invoke-RestMethod -Uri "$ExternalCheckService/check-result/$($start.request_id)" -Headers $headers -TimeoutSec $TimeoutSeconds
    $summary = ConvertFrom-CheckHostResult -Result $result
    return [pscustomobject]@{
        RequestId = $start.request_id
        Report = $start.permanent_link
        OpenNodes = $summary.OpenNodes
        ClosedNodes = $summary.ClosedNodes
        Reachable = $summary.Reachable
    }
}

# ---- Gather the read-only report. ----

$interfaces = @(Get-InteractiveNetwork)
$gateway = @($interfaces | ForEach-Object { $_.Gateway } | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | Select-Object -First 1)
$publicIpv4 = Get-PublicIpv4 -TimeoutSeconds $TimeoutSeconds -Services $PublicIpv4Services
$publicIpv6 = @(Get-GlobalIpv6)

$traceLines = @()
if ($gateway) {
    $traceLines = @(& tracert -d -w $TraceHopTimeoutMs -h $TraceMaxHops $TraceTarget)
    if ($LASTEXITCODE -ne 0) { Write-Warning "tracert exited with $LASTEXITCODE; the CGNAT evidence is incomplete." }
}
$hops = @(ConvertFrom-TracertOutput -Lines $traceLines)
$cgnat = Get-CgnatVerdict -Hops $hops
$router = if ($gateway) { Get-RouterStatus -Gateway $gateway -TimeoutSeconds $TimeoutSeconds } else { $null }
$upnp = Get-UpnpIgd -TimeoutSeconds $TimeoutSeconds
$firewall = @(Get-NetFirewallProfile | Select-Object Name, Enabled, DefaultInboundAction)
$listeners = @(Get-PortListeners -Port $Port)

# ---- Optional live test: temporary listener + firewall rule, always removed. ----

$liveReport = $null
if ($LiveTest) {
    if (-not $AllowFirewallChange) {
        throw 'LiveTest opens a temporary inbound firewall rule. Pass -AllowFirewallChange to accept that, or drop -LiveTest for the read-only report.'
    }
    if (-not (Test-Administrator)) {
        throw 'LiveTest needs an elevated PowerShell (Run as Administrator) to add the temporary firewall rule.'
    }
    if (-not $publicIpv4) { throw 'No public IPv4 address was found; inbound reachability cannot be checked.' }
    if ($listeners.Count -gt 0) { throw "Port $Port is already in use; pass another -Port for the live test." }
    $listenerJob = $null
    try {
        $rule = Add-TestFirewallRule -Port $Port
        Write-Host "Temporary firewall rule added: $($rule.DisplayName)" -ForegroundColor Yellow
        $listenerJob = Start-TestListener -Port $Port -TimeoutSeconds $TimeoutSeconds
        $localReachable = Test-LocalTcp -TargetHost $script:PhoenixHost -TargetPort $Port -TimeoutSeconds $TimeoutSeconds
        $external = $null
        if (-not $SkipExternalCheck) {
            $external = Test-ExternalTcp -TargetHost $publicIpv4 -TargetPort $Port -TimeoutSeconds $TimeoutSeconds
        }
        $liveReport = [ordered]@{
            LocalReachable = $localReachable
            External = $external
            Note = if ($SkipExternalCheck) { "External check skipped. Open http://${publicIpv4}:$Port from another network." } else { $null }
        }
    } finally {
        if ($listenerJob) { Stop-TestListener -Job $listenerJob }
        Remove-TestFirewallRule -Port $Port
        Write-Host 'Temporary listener and firewall rule removed.' -ForegroundColor Yellow
    }
}

# ---- Report. ----

$report = [ordered]@{
    Timestamp = (Get-Date).ToString('o')
    Machine = $env:COMPUTERNAME
    User = $env:USERNAME
    PowerShell = $PSVersionTable.PSVersion.ToString()
    Os = [System.Environment]::OSVersion.VersionString
    Port = $Port
    Interfaces = $interfaces
    Gateway = $gateway
    PublicIpv4 = $publicIpv4
    PublicIpv6 = $publicIpv6
    Traceroute = $hops
    Cgnat = $cgnat
    Router = $router
    Upnp = $upnp
    Firewall = $firewall
    PortListeners = $listeners
    LiveTest = $liveReport
}

if ($Json) {
    $report | ConvertTo-Json -Depth 8
    return
}

Write-Host ''
Write-Host 'Public access report' -ForegroundColor Cyan
Write-Host "  When          : $($report.Timestamp)"
Write-Host "  Machine       : $($report.Machine) ($($report.Os), PowerShell $($report.PowerShell))"
Write-Host "  Test port     : $Port"
foreach ($interface in $interfaces) {
    Write-Host "  Interface     : $($interface.Interface) ipv4=$($interface.IPv4 -join ',') gateway=$($interface.Gateway -join ',') dns=$($interface.Dns -join ',')"
}
Write-Host "  Public IPv4   : $(if ($publicIpv4) { $publicIpv4 } else { 'not found' })"
Write-Host "  Public IPv6   : $(if ($publicIpv6.Count -gt 0) { $publicIpv6 -join ', ' } else { 'none' })"
$cgnatText = if ($null -eq $cgnat.Likely) { 'unknown' } elseif ($cgnat.Likely) { 'likely' } else { 'unlikely' }
Write-Host "  CGNAT         : $cgnatText - $($cgnat.Reason)"
if ($router) {
    $routerText = if ($router.Reachable) { "reachable at $($router.Url) (HTTP $($router.Status))" } else { "not reachable at $($router.Url)" }
    Write-Host "  Router admin  : $routerText"
}
$upnpText = if ($upnp.Found) { "IGD found at $($upnp.Location)" } else { 'no UPnP IGD response (UPnP off or unsupported)' }
Write-Host "  UPnP          : $upnpText"
foreach ($profile in $firewall) {
    Write-Host "  Firewall      : $($profile.Name) enabled=$($profile.Enabled) inbound=$($profile.DefaultInboundAction)"
}
if ($listeners.Count -eq 0) {
    Write-Host "  Port $Port       : no local listener"
} else {
    foreach ($listener in $listeners) {
        Write-Host "  Port $Port       : $($listener.Address):$($listener.Port) by $($listener.Process) ($($listener.Pid))"
    }
}
if ($liveReport) {
    Write-Host "  Live test     : local reachable=$($liveReport.LocalReachable)"
    if ($liveReport.External) {
        Write-Host "  From internet : reachable=$($liveReport.External.Reachable) open=$($liveReport.External.OpenNodes -join ',') closed=$($liveReport.External.ClosedNodes -join ',')"
        Write-Host "  Check report  : $($liveReport.External.Report)"
    } else {
        Write-Host "  From internet : $($liveReport.Note)"
    }
}
Write-Host ''
Write-Host 'Next: port forwarding needs a public IPv4 (CGNAT unlikely) and a router rule.' -ForegroundColor DarkGray
Write-Host 'The router page remains the authoritative CGNAT check: compare its WAN IP with the public IPv4 above.' -ForegroundColor DarkGray
