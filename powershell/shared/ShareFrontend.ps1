# Side-effect-free share helpers for powershell/runtime/share-frontend.ps1 and
# powershell/runtime/container-engine.ps1.
#
# Dot-source this file from a script or a test. It reads no configuration,
# runs no commands and changes nothing on the machine.

# Resolves the share provider: explicit argument first, then the environment
# value, then the built-in default. Unknown values are refused instead of
# silently falling back.
function Resolve-ShareProvider {
    param(
        [string]$Provider,
        [string]$EnvironmentValue,
        [string[]]$Known = @('kiri', 'cloudflare')
    )
    $chosen = if (-not [string]::IsNullOrWhiteSpace($Provider)) { $Provider }
              elseif (-not [string]::IsNullOrWhiteSpace($EnvironmentValue)) { $EnvironmentValue }
              else { 'kiri' }
    $normalized = $chosen.Trim().ToLowerInvariant()
    if ($normalized -notin $Known) {
        throw "Unknown share provider '$chosen'. Use one of: $($Known -join ', ')."
    }
    return $normalized
}

# Builds the `kiri share` argument list. The port and the credentials are
# always inputs, never literals. A public link without a password is refused
# unless -NoAuth is explicit.
function New-KiriShareArguments {
    param(
        [int]$Port,
        [string]$Auth,
        [string]$Name,
        [switch]$NoAuth
    )
    if ($Port -lt 1 -or $Port -gt 65535) { throw "Port $Port is outside 1..65535." }
    if ([string]::IsNullOrWhiteSpace($Auth) -and -not $NoAuth) {
        throw 'Refusing a public link without a password. Pass -Auth <passcode> (or user:pass), set PHOENIX_SHARE_AUTH, or pass -NoAuth.'
    }
    $arguments = @('share', [string]$Port)
    if (-not [string]::IsNullOrWhiteSpace($Name)) { $arguments += @('--name', $Name) }
    if (-not $NoAuth) { $arguments += @('--auth', $Auth) }
    return $arguments
}

# Checks the read-only `kiri share status --json` result used before either
# share entry point starts a public tunnel.
function Assert-KiriShareStatus {
    param(
        [int]$ExitCode,
        [AllowNull()][string[]]$Output
    )
    if ($ExitCode -ne 0) { throw 'kiri share status failed. Run: kiri share login' }
    $status = $Output | ConvertFrom-Json
    if (-not $status.signed_in) {
        throw 'Kiri Share is not signed in. Run: kiri share login (GitHub device sign-in), then retry.'
    }
}

# Finds cloudflared without ever downloading it: explicit path, environment,
# then whatever the PATH lookup found. The caller owns the PATH lookup so the
# helper stays testable.
function Resolve-CloudflaredPath {
    param(
        [string]$ExplicitPath,
        [string]$EnvironmentValue,
        [string]$PathCommand
    )
    foreach ($candidate in @($ExplicitPath, $EnvironmentValue, $PathCommand)) {
        if ([string]::IsNullOrWhiteSpace($candidate)) { continue }
        if (Test-Path -LiteralPath $candidate) { return (Resolve-Path -LiteralPath $candidate).Path }
    }
    throw 'cloudflared was not found. Install it, put it on PATH, or pass -CloudflaredPath (it is never downloaded automatically).'
}

# Extracts the first Quick Tunnel URL from cloudflared output. Returns $null
# until the URL line appears.
function Select-CloudflareTunnelUrl {
    param([string[]]$Lines)
    $text = $Lines -join "`n"
    $match = [regex]::Match($text, 'https://[a-z0-9-]+\.trycloudflare\.com')
    if ($match.Success) { return $match.Value }
    return $null
}
