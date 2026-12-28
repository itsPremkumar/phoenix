# Plain-assertion tests for powershell/shared/DelegatedAccess.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/shared/DelegatedAccess.ps1')



# ---- hostname normalisation ----
Assert-PhoenixEqual (Get-TailnetHostname -DnsName 'Laptop.Example-Tailnet.ts.net.') 'laptop.example-tailnet.ts.net' 'case and trailing dot are normalised'
Assert-PhoenixEqual (Get-TailnetHostname -DnsName '   ') $null 'blank name is null'
Assert-PhoenixEqual (Get-TailnetHostname -DnsName $null) $null 'missing name is null'

# ---- stable URL ----
Assert-PhoenixEqual (Get-DelegatedAccessUrl -DnsName 'laptop.example-tailnet.ts.net.') 'https://laptop.example-tailnet.ts.net' 'stable HTTPS URL'
Assert-PhoenixEqual (Get-DelegatedAccessUrl -DnsName '') $null 'no URL without a name'

# ---- tailscale status summary ----
$statusJson = '{"BackendState":"Running","Version":"1.90.0","CurrentTailnet":{"Name":"example.com"},"Self":{"DNSName":"laptop.example-tailnet.ts.net.","Online":true}}'
$summary = ConvertFrom-TailscaleStatus -Json $statusJson
Assert-PhoenixEqual $summary.BackendState 'Running' 'backend state'
Assert-PhoenixEqual $summary.DnsName 'laptop.example-tailnet.ts.net' 'dns name from status'
Assert-PhoenixEqual $summary.Online $true 'online flag'
Assert-PhoenixEqual $summary.TailnetName 'example.com' 'tailnet name'
$loggedOut = ConvertFrom-TailscaleStatus -Json '{"BackendState":"NeedsLogin","CurrentTailnet":null,"Self":null}'
Assert-PhoenixEqual $loggedOut.DnsName $null 'logged out has no dns name'
Assert-PhoenixException { ConvertFrom-TailscaleStatus -Json '' } 'no JSON' 'empty status is refused'

# ---- Phoenix config readiness ----
Assert-PhoenixEqual @(Test-DelegatedAccessConfig -AuthEnabled 'true' -PublicUrl 'https://laptop.example-tailnet.ts.net' -ExpectedUrl 'https://laptop.example-tailnet.ts.net/').Count 0 'ready config has no findings'
Assert-PhoenixEqual @(Test-DelegatedAccessConfig -AuthEnabled 'false' -PublicUrl 'https://x.ts.net' -ExpectedUrl '').Count 1 'auth disabled is a finding'
Assert-PhoenixEqual @(Test-DelegatedAccessConfig -AuthEnabled 'true' -PublicUrl '' -ExpectedUrl '').Count 1 'empty public_url is a finding'
Assert-PhoenixEqual @(Test-DelegatedAccessConfig -AuthEnabled 'true' -PublicUrl 'https://other.ts.net' -ExpectedUrl 'https://laptop.ts.net').Count 1 'mismatched public_url is a finding'

Write-Host 'DelegatedAccess tests passed'
