# Run in the isolated DB runner. Only fixture credentials are used.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../lib/Phoenix.Smoke.ps1')

function Invoke-PhoenixAuth {
    param([string[]]$Arguments)
    $output = & $ctx.Binary auth @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Authentication operation $($Arguments[0]) failed (exit $LASTEXITCODE)." }
    return $output
}
$ctx = New-PhoenixSmokeContext -Authentication
$previousPassword = $env:PHOENIX_PASSWORD
try {
    Push-Location -LiteralPath $ctx.Directory
    try {
        $env:PHOENIX_PASSWORD = New-SecurePassword
        $email = 'owner@example.com'
        $null = Invoke-PhoenixAuth @('status')
        $null = Invoke-PhoenixAuth @('init','--email',$email,'--display-name','Owner')
        $null = Invoke-PhoenixAuth @('status')
        $null = Invoke-PhoenixAuth @('login','--email',$email)
        $null = Invoke-PhoenixAuth @('whoami')
        $issued = Invoke-PhoenixAuth @('token','--name','ci','--scope','threads:read')
        if (-not ($issued -match 'phx1\.')) { throw 'No token was issued.' }
        $tokens = @(Invoke-PhoenixAuth @('tokens') | Where-Object { $_ -match 'scopes=threads:read' })
        if ($tokens.Count -ne 1) { throw 'Expected one scoped token.' }
        $tokenId = ($tokens[0].Trim() -split '\s+')[0]
        $null = Invoke-PhoenixAuth @('revoke',$tokenId)
        $null = Invoke-PhoenixAuth @('logout')
        $env:PHOENIX_PASSWORD = $null
        & $ctx.Binary doctor
        if ($LASTEXITCODE -ne 0) { throw "Doctor failed (exit $LASTEXITCODE)." }
    } finally { Pop-Location }
} finally {
    $env:PHOENIX_PASSWORD = $previousPassword
    Remove-PhoenixSmokeContext $ctx
}
Write-Ok 'Authentication smoke passed'
