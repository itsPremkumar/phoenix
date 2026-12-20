# Side-effect-free helpers for powershell/runtime/public-access.ps1.
#
# Dot-source this file from a script or a test. It reads no configuration,
# runs no commands and changes nothing on the machine.

# Classifies an IPv4 literal. 'Cgnat' is the carrier-grade NAT range
# 100.64.0.0/10 (RFC 6598), which is the one that blocks port forwarding.
function Get-Ipv4Scope {
    param([string]$Address)
    $parsed = $null
    if (-not [System.Net.IPAddress]::TryParse([string]$Address, [ref]$parsed)) { return 'Invalid' }
    if ($parsed.AddressFamily -ne [System.Net.Sockets.AddressFamily]::InterNetwork) { return 'Invalid' }
    $bytes = $parsed.GetAddressBytes()
    if ($bytes[0] -eq 100 -and $bytes[1] -ge 64 -and $bytes[1] -le 127) { return 'Cgnat' }
    if ($bytes[0] -eq 127) { return 'Loopback' }
    if ($bytes[0] -eq 10) { return 'Private' }
    if ($bytes[0] -eq 172 -and $bytes[1] -ge 16 -and $bytes[1] -le 31) { return 'Private' }
    if ($bytes[0] -eq 192 -and $bytes[1] -eq 168) { return 'Private' }
    if ($bytes[0] -eq 169 -and $bytes[1] -eq 254) { return 'LinkLocal' }
    return 'Public'
}

# Parses `tracert` output into hop records. Lines without a reply (timeouts)
# are kept with HasReply = $false so hop numbers stay truthful.
function ConvertFrom-TracertOutput {
    param([string[]]$Lines)
    $hops = @()
    foreach ($line in $Lines) {
        $match = [regex]::Match([string]$line, '^\s*(\d+)\s+(.*)$')
        if (-not $match.Success) { continue }
        $addresses = @(
            [regex]::Matches($match.Groups[2].Value, '\b\d{1,3}(?:\.\d{1,3}){3}\b') |
                ForEach-Object { $_.Value }
        )
        $hops += [pscustomobject]@{
            Hop = [int]$match.Groups[1].Value
            Addresses = $addresses
            HasReply = ($addresses.Count -gt 0)
        }
    }
    return $hops
}

# Heuristic only: the second responding hop is the first ISP-side address.
# It cannot see the router's WAN address from the shell, so the router page
# remains the authoritative check.
function Get-CgnatVerdict {
    param([object[]]$Hops)
    $replied = @($Hops | Where-Object { $_.HasReply } | Sort-Object Hop)
    if ($replied.Count -eq 0) {
        return [pscustomobject]@{ Likely = $null; Reason = 'No traceroute replies; cannot tell from this machine.' }
    }
    $second = $replied | Where-Object { $_.Hop -ge 2 } | Select-Object -First 1
    if (-not $second) {
        return [pscustomobject]@{ Likely = $null; Reason = 'Only the local router replied.' }
    }
    $address = $second.Addresses[0]
    switch (Get-Ipv4Scope -Address $address) {
        'Cgnat' { return [pscustomobject]@{ Likely = $true; Reason = "Hop $($second.Hop) is $address in 100.64.0.0/10 (carrier-grade NAT)." } }
        'Private' { return [pscustomobject]@{ Likely = $null; Reason = "Hop $($second.Hop) is private ($address): possible double NAT; check the router WAN address." } }
        'Public' { return [pscustomobject]@{ Likely = $false; Reason = "Hop $($second.Hop) is public ($address); no CGNAT at the first ISP hop." } }
        default { return [pscustomobject]@{ Likely = $null; Reason = "Hop $($second.Hop) is $address." } }
    }
}

# Keeps only globally routable IPv6 addresses: not link-local, not the
# well-known fe80::/10 placeholder, and in a preferred state.
function Select-GlobalIpv6Address {
    param([object[]]$Addresses)
    $kept = @()
    foreach ($address in $Addresses) {
        if ([string]$address.AddressFamily -ne 'IPv6') { continue }
        if ([string]$address.AddressState -ne 'Preferred') { continue }
        if ([string]$address.PrefixOrigin -eq 'WellKnown') { continue }
        $parsed = $null
        if (-not [System.Net.IPAddress]::TryParse([string]$address.IPAddress, [ref]$parsed)) { continue }
        if ($parsed.IsIPv6LinkLocal) { continue }
        $kept += [string]$address.IPAddress
    }
    return $kept
}

# Turns a check-host.net check-result payload into open/closed node lists.
# A node is reachable when it reports a connection object, and closed when
# the service reports null (no connection was made).
function ConvertFrom-CheckHostResult {
    param([object]$Result)
    $open = @()
    $closed = @()
    if ($null -ne $Result) {
        foreach ($property in $Result.PSObject.Properties) {
            if ($null -eq $property.Value) { $closed += $property.Name } else { $open += $property.Name }
        }
    }
    return [pscustomobject]@{
        OpenNodes = $open
        ClosedNodes = $closed
        Reachable = ($open.Count -gt 0)
    }
}
