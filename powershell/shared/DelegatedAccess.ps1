# Side-effect-free helpers for powershell/runtime/delegated-access.ps1.
#
# Dot-source this file from a script or a test. It reads no configuration,
# runs no commands and changes nothing on the machine.

# Normalises the MagicDNS name Tailscale reports. The status JSON ends it
# with a dot ("laptop.tailnet.ts.net.") and hostnames are case-insensitive.
function Get-TailnetHostname {
    param([string]$DnsName)
    if ([string]::IsNullOrWhiteSpace($DnsName)) { return $null }
    return $DnsName.Trim().TrimEnd('.').ToLowerInvariant()
}

# The stable HTTPS origin a tailnet visitor uses for a machine.
function Get-DelegatedAccessUrl {
    param([string]$DnsName)
    $hostName = Get-TailnetHostname -DnsName $DnsName
    if (-not $hostName) { return $null }
    return "https://$hostName"
}

# Summarises `tailscale status --json` into the fields the report needs.
# Missing fields stay null instead of being guessed.
function ConvertFrom-TailscaleStatus {
    param([string]$Json)
    if ([string]::IsNullOrWhiteSpace($Json)) { throw 'tailscale status returned no JSON.' }
    $status = $Json | ConvertFrom-Json
    $self = $status.Self
    return [pscustomobject]@{
        BackendState = $status.BackendState
        Version = $status.Version
        TailnetName = $status.CurrentTailnet.Name
        DnsName = Get-TailnetHostname -DnsName $self.DNSName
        Online = $self.Online
    }
}

# Checks the Phoenix configuration against the delegated-access requirements.
# Returns one entry per finding; an empty list means ready.
function Test-DelegatedAccessConfig {
    param(
        [string]$AuthEnabled,
        [string]$PublicUrl,
        [string]$ExpectedUrl
    )
    $findings = @()
    if ($AuthEnabled -ne 'true') {
        $findings += '[auth] enabled is not true: anyone reaching the port would act as you.'
    }
    if ([string]::IsNullOrWhiteSpace($PublicUrl)) {
        $findings += '[server] public_url is empty: browser Origin checks reject the tailnet URL.'
    }
    elseif (-not [string]::IsNullOrWhiteSpace($ExpectedUrl)) {
        $normalized = $PublicUrl.Trim().TrimEnd('/').ToLowerInvariant()
        $expected = $ExpectedUrl.Trim().TrimEnd('/').ToLowerInvariant()
        if ($normalized -ne $expected) {
            $findings += "[server] public_url is $PublicUrl, expected $ExpectedUrl for this machine."
        }
    }
    return $findings
}
