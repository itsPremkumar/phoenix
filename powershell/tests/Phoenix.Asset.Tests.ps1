# Plain-assertion tests for the shared pinned-asset integrity helpers.
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSHOME 'Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1') -ErrorAction Stop
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.Asset.ps1')



$fixture = Join-Path $env:TEMP ('phoenix-asset-test-' + [guid]::NewGuid().ToString('N'))
try {
    [System.IO.File]::WriteAllBytes($fixture, [System.Text.Encoding]::UTF8.GetBytes('pinned asset'))
    $sha256 = (Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-PhoenixEqual (Get-PhoenixFileSha256 -Path $fixture) $sha256 'file hash is lowercase SHA-256'
    Assert-PhoenixWindowsX64Asset -ProductName 'asset fixture' -Version '1.0' `
        -Platform Win32NT -Architecture AMD64
    Assert-PhoenixException {
        Assert-PhoenixWindowsX64Asset -ProductName 'asset fixture' -Version '1.0' `
            -Platform Unix -Architecture AMD64
    } 'pinned only for Windows x64' 'unsupported asset platform is rejected'
    Assert-PhoenixEqual (Resolve-PhoenixBrowserInstallRoot -ConfiguredRoot 'E:\phoenix' -LocalAppData 'C:\local') `
        'E:\phoenix' 'explicit browser root wins'
    Assert-PhoenixEqual (Resolve-PhoenixBrowserInstallRoot -ConfiguredRoot '' -LocalAppData 'C:\local') `
        'C:\local\phoenix\browser' 'browser root uses LocalAppData fallback'
    Assert-PhoenixException { Resolve-PhoenixBrowserInstallRoot -ConfiguredRoot '' -LocalAppData '' } `
        'LOCALAPPDATA is not set' 'missing browser root is rejected'
    Assert-PhoenixAsset -Path $fixture -Name 'fixture.bin' -Sha256 $sha256 -Size 12
    Write-Host 'ok - valid asset hash and size are accepted'
    Assert-PhoenixException {
        Assert-PhoenixAsset -Path $fixture -Name 'fixture.bin' -Sha256 ('0' * 64) -Size 12
    } 'SHA-256 mismatch for fixture.bin' 'hash mismatch is rejected'
    Assert-PhoenixException {
        Assert-PhoenixAsset -Path $fixture -Name 'fixture.bin' -Sha256 $sha256 -Size 13
    } 'Size mismatch for fixture.bin' 'size mismatch is rejected'
    Resolve-PhoenixVerifiedDownload -Path $fixture -Uri 'https://invalid.example/fixture.bin' `
        -Name 'fixture.bin' -Sha256 $sha256 -Size 12
    Assert-PhoenixEqual ([System.IO.File]::ReadAllText($fixture)) 'pinned asset' 'verified staged download is reused'
} finally {
    if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture -Force }
}

Write-Host 'Phoenix.Asset tests passed'
