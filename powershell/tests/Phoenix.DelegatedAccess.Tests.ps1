# Plain-assertion tests for powershell/shared/DelegatedAccess.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/DelegatedAccess.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}

function Assert-Throws([scriptblock]$Block, [string]$Pattern, [string]$Label) {
    $message = $null
    try { & $Block } catch { $message = $_.Exception.Message }
    if ($null -eq $message) { throw "ASSERT FAIL [$Label]: expected an error" }
    if ($message -notmatch $Pattern) { throw "ASSERT FAIL [$Label]: '$message' does not match '$Pattern'" }
    Write-Host "ok - $Label"
}

# ---- hostname normalisation ----
Assert-Equal (Get-TailnetHostname -DnsName 'Laptop.Example-Tailnet.ts.net.') 'laptop.example-tailnet.ts.net' 'case and trailing dot are normalised'
Assert-Equal (Get-TailnetHostname -DnsName '   ') $null 'blank name is null'
Assert-Equal (Get-TailnetHostname -DnsName $null) $null 'missing name is null'

# ---- stable URL ----
Assert-Equal (Get-DelegatedAccessUrl -DnsName 'laptop.example-tailnet.ts.net.') 'https://laptop.example-tailnet.ts.net' 'stable HTTPS URL'
Assert-Equal (Get-DelegatedAccessUrl -DnsName '') $null 'no URL without a name'

# ---- tailscale status summary ----
$statusJson = '{"BackendState":"Running","Version":"1.90.0","CurrentTailnet":{"Name":"example.com"},"Self":{"DNSName":"laptop.example-tailnet.ts.net.","Online":true}}'
$summary = ConvertFrom-TailscaleStatus -Json $statusJson
Assert-Equal $summary.BackendState 'Running' 'backend state'
Assert-Equal $summary.DnsName 'laptop.example-tailnet.ts.net' 'dns name from status'
Assert-Equal $summary.Online $true 'online flag'
Assert-Equal $summary.TailnetName 'example.com' 'tailnet name'
$loggedOut = ConvertFrom-TailscaleStatus -Json '{"BackendState":"NeedsLogin","CurrentTailnet":null,"Self":null}'
Assert-Equal $loggedOut.DnsName $null 'logged out has no dns name'
Assert-Throws { ConvertFrom-TailscaleStatus -Json '' } 'no JSON' 'empty status is refused'

# ---- Phoenix config readiness ----
Assert-Equal @(Test-DelegatedAccessConfig -AuthEnabled 'true' -PublicUrl 'https://laptop.example-tailnet.ts.net' -ExpectedUrl 'https://laptop.example-tailnet.ts.net/').Count 0 'ready config has no findings'
Assert-Equal @(Test-DelegatedAccessConfig -AuthEnabled 'false' -PublicUrl 'https://x.ts.net' -ExpectedUrl '').Count 1 'auth disabled is a finding'
Assert-Equal @(Test-DelegatedAccessConfig -AuthEnabled 'true' -PublicUrl '' -ExpectedUrl '').Count 1 'empty public_url is a finding'
Assert-Equal @(Test-DelegatedAccessConfig -AuthEnabled 'true' -PublicUrl 'https://other.ts.net' -ExpectedUrl 'https://laptop.ts.net').Count 1 'mismatched public_url is a finding'

Write-Host 'DelegatedAccess tests passed'
