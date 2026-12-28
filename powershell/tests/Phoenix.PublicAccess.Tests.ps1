# Plain-assertion tests for powershell/shared/PublicAccess.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/shared/PublicAccess.ps1')


# ---- IPv4 scope classification ----
Assert-PhoenixEqual (Get-Ipv4Scope '100.64.0.1') 'Cgnat' 'CGNAT lower edge'
Assert-PhoenixEqual (Get-Ipv4Scope '100.127.255.254') 'Cgnat' 'CGNAT upper edge'
Assert-PhoenixEqual (Get-Ipv4Scope '100.63.255.255') 'Public' 'just below the CGNAT range'
Assert-PhoenixEqual (Get-Ipv4Scope '100.128.0.1') 'Public' 'just above the CGNAT range'
Assert-PhoenixEqual (Get-Ipv4Scope '10.1.2.3') 'Private' '10/8 is private'
Assert-PhoenixEqual (Get-Ipv4Scope '172.16.0.1') 'Private' '172.16/12 is private'
Assert-PhoenixEqual (Get-Ipv4Scope '172.32.0.1') 'Public' '172.32 is outside 172.16/12'
Assert-PhoenixEqual (Get-Ipv4Scope '192.168.1.1') 'Private' '192.168/16 is private'
Assert-PhoenixEqual (Get-Ipv4Scope '127.0.0.1') 'Loopback' 'loopback'
Assert-PhoenixEqual (Get-Ipv4Scope '169.254.10.20') 'LinkLocal' 'link-local'
Assert-PhoenixEqual (Get-Ipv4Scope '8.8.8.8') 'Public' 'public address'
Assert-PhoenixEqual (Get-Ipv4Scope 'not-an-ip') 'Invalid' 'invalid input'
Assert-PhoenixEqual (Get-Ipv4Scope '2001:db8::1') 'Invalid' 'IPv6 is not an IPv4 scope'

# ---- tracert parsing ----
$trace = @(
    '',
    'Tracing route to 1.1.1.1 over a maximum of 6 hops',
    '',
    '  1     2 ms     1 ms     1 ms  192.168.1.1',
    '  2     4 ms     4 ms     5 ms  117.247.99.1',
    '  3     *        *        *     Request timed out.',
    ''
)
$hops = @(ConvertFrom-TracertOutput -Lines $trace)
Assert-PhoenixEqual $hops.Count 3 'three hop lines parsed'
Assert-PhoenixEqual $hops[0].Hop 1 'hop numbers are kept'
Assert-PhoenixEqual $hops[0].Addresses[0] '192.168.1.1' 'first hop address'
Assert-PhoenixEqual $hops[1].Addresses[0] '117.247.99.1' 'second hop address'
Assert-PhoenixEqual $hops[2].HasReply $false 'a timeout hop has no reply'

# ---- CGNAT verdict heuristic ----
Assert-PhoenixEqual (Get-CgnatVerdict -Hops $hops).Likely $false 'public second hop means CGNAT unlikely'
$cgnatHops = @(ConvertFrom-TracertOutput -Lines @('  1     1 ms  192.168.1.1', '  2     1 ms  100.72.0.1'))
Assert-PhoenixEqual (Get-CgnatVerdict -Hops $cgnatHops).Likely $true '100.64/10 second hop means CGNAT likely'
$privateHops = @(ConvertFrom-TracertOutput -Lines @('  1     1 ms  192.168.1.1', '  2     1 ms  10.0.0.1'))
Assert-PhoenixEqual (Get-CgnatVerdict -Hops $privateHops).Likely $null 'private second hop is inconclusive'
Assert-PhoenixEqual (Get-CgnatVerdict -Hops @()).Likely $null 'no replies is inconclusive'

# ---- global IPv6 selection ----
$ipv6 = @(
    [pscustomobject]@{ AddressFamily = 'IPv6'; AddressState = 'Preferred'; PrefixOrigin = 'RouterAdvertisement'; SuffixOrigin = 'InterfaceIdentifier'; IPAddress = '2001:db8::1' },
    [pscustomobject]@{ AddressFamily = 'IPv6'; AddressState = 'Preferred'; PrefixOrigin = 'WellKnown'; SuffixOrigin = 'WellKnown'; IPAddress = 'fe80::1' },
    [pscustomobject]@{ AddressFamily = 'IPv6'; AddressState = 'Deprecated'; PrefixOrigin = 'RouterAdvertisement'; SuffixOrigin = 'InterfaceIdentifier'; IPAddress = '2001:db8::2' },
    [pscustomobject]@{ AddressFamily = 'IPv4'; AddressState = 'Preferred'; PrefixOrigin = 'Dhcp'; SuffixOrigin = 'Dhcp'; IPAddress = '192.168.1.33' }
)
$global = @(Select-GlobalIpv6Address -Addresses $ipv6)
Assert-PhoenixEqual $global.Count 1 'only the global IPv6 address is kept'
Assert-PhoenixEqual $global[0] '2001:db8::1' 'the kept IPv6 address'

# ---- check-host result conversion ----
$openNode = '[{"address":"1.2.3.4","time":0.01}]' | ConvertFrom-Json
$closedNode = 'null' | ConvertFrom-Json
$checkResult = [pscustomobject]@{ 'a.node.check-host.net' = $openNode; 'b.node.check-host.net' = $closedNode }
$summary = ConvertFrom-CheckHostResult -Result $checkResult
Assert-PhoenixEqual $summary.Reachable $true 'one open node means reachable'
Assert-PhoenixEqual $summary.OpenNodes.Count 1 'one open node counted'
Assert-PhoenixEqual $summary.ClosedNodes.Count 1 'one closed node counted'
Assert-PhoenixEqual (ConvertFrom-CheckHostResult -Result $null).Reachable $false 'no result means unreachable'

Write-Host 'PublicAccess tests passed'
