# Shared integrity checks for pinned files installed by Phoenix scripts.
# Dot-source this file from the installer directory. It reads no configuration
# and writes no files.

function Get-PhoenixFileSha256 {
    param([Parameter(Mandatory)][string]$Path)
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Assert-PhoenixAsset {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Sha256,
        [Parameter(Mandatory)][long]$Size
    )

    $actual = Get-PhoenixFileSha256 -Path $Path
    if ($actual -ne $Sha256) {
        throw "SHA-256 mismatch for $Name`: expected $Sha256, got $actual ($Path)"
    }
    $actualSize = (Get-Item -LiteralPath $Path).Length
    if ($actualSize -ne $Size) {
        throw "Size mismatch for $Name`: expected $Size bytes, got $actualSize ($Path)"
    }
}

# Reuse a verified staged file when available, otherwise replace it with a
# freshly downloaded asset and validate both its digest and recorded size.
function Resolve-PhoenixVerifiedDownload {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Uri,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Sha256,
        [Parameter(Mandatory)][long]$Size
    )

    if ((Test-Path -LiteralPath $Path) -and (Get-PhoenixFileSha256 -Path $Path) -eq $Sha256) {
        [Console]::Error.WriteLine("reusing verified download $Name")
        return
    }
    if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path -Force }
    [Console]::Error.WriteLine("downloading $Uri")
    Invoke-WebRequest -Uri $Uri -OutFile $Path -UseBasicParsing
    Assert-PhoenixAsset -Path $Path -Name $Name -Sha256 $Sha256 -Size $Size
}

function Assert-PhoenixWindowsX64Asset {
    param(
        [Parameter(Mandatory)][string]$ProductName,
        [Parameter(Mandatory)][string]$Version,
        [PlatformID]$Platform = [Environment]::OSVersion.Platform,
        [string]$Architecture = $env:PROCESSOR_ARCHITECTURE
    )
    if ($Platform -ne [PlatformID]::Win32NT -or $Architecture -ne 'AMD64') {
        throw "$ProductName $Version is pinned only for Windows x64; this host is $Platform $Architecture."
    }
}

function Resolve-PhoenixBrowserInstallRoot {
    param([string]$ConfiguredRoot = '', [string]$LocalAppData = '')
    if (-not $PSBoundParameters.ContainsKey('ConfiguredRoot')) {
        $ConfiguredRoot = $env:PHOENIX_BROWSER_INSTALL_ROOT
    }
    if (-not $PSBoundParameters.ContainsKey('LocalAppData')) {
        $LocalAppData = $env:LOCALAPPDATA
    }
    if (-not $ConfiguredRoot -and -not $LocalAppData) {
        throw 'LOCALAPPDATA is not set; set PHOENIX_BROWSER_INSTALL_ROOT to choose the install root.'
    }
    if ($ConfiguredRoot) { return $ConfiguredRoot }
    return Join-Path $LocalAppData 'phoenix\browser'
}
