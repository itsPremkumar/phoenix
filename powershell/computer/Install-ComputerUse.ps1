# Installs the pinned lindoelio computer-use CLI for the current user, outside
# the repository:
#
#   <root>\<version>\computer-use.exe
#
# <root> is $env:PHOENIX_COMPUTER_USE_INSTALL_ROOT when set, otherwise
# %LOCALAPPDATA%\phoenix\computer-use. Nothing is written into the repository.
#
# The Windows x64 archive is pinned by version, URL, byte size and SHA-256. The
# SHA-256 is the digest published for the release asset: the
# computer-use-windows-x64.zip.sha256 asset and the combined SHA256SUMS both
# carry this value (verified against the GitHub release v0.3.2 on 2026-12-20).
# The archive is downloaded to a temporary directory and used only after its
# hash and size match; an existing verified install is reused, so a re-run
# downloads nothing.
#
# The script prints only the installed binary path on stdout; progress goes to
# stderr.
#
# Source: https://github.com/lindoelio/computer-use (Apache-2.0 OR MIT)
# computer-use is the desktop automation CLI Phoenix's computer-use plugin
# wraps; see docs/user/COMPUTER_USE.md.

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Asset.ps1')

$Version = '0.3.2'
$AssetName = 'computer-use-windows-x64.zip'
$AssetUrl = "https://github.com/lindoelio/computer-use/releases/download/v$Version/$AssetName"
$AssetSha256 = 'c41173c6d16a97b6454d5ebc386c98260a14d33789bbabbb7364ddff6386ea11'
$AssetSize = 1700674

Assert-PhoenixWindowsX64Asset -ProductName 'computer-use' -Version $Version
if (-not $env:PHOENIX_COMPUTER_USE_INSTALL_ROOT -and -not $env:LOCALAPPDATA) {
    throw 'LOCALAPPDATA is not set; set PHOENIX_COMPUTER_USE_INSTALL_ROOT to choose the install root.'
}
$InstallRoot = if ($env:PHOENIX_COMPUTER_USE_INSTALL_ROOT) { $env:PHOENIX_COMPUTER_USE_INSTALL_ROOT } else { Join-Path $env:LOCALAPPDATA 'phoenix\computer-use' }
$InstallDir = Join-Path $InstallRoot $Version
$Binary = Join-Path $InstallDir 'computer-use.exe'
$Marker = Join-Path $InstallDir '.installed'

# The marker records both the verified archive hash and the extracted binary
# hash, so a cached install is only trusted when the binary still matches what
# was extracted from the verified archive.
function Read-Marker([string]$Path) {
    $values = @{}
    foreach ($line in (Get-Content -LiteralPath $Path)) {
        $parts = $line.Split('=', 2)
        if ($parts.Count -eq 2) { $values[$parts[0].Trim()] = $parts[1].Trim() }
    }
    $values
}

if ((Test-Path -LiteralPath $Binary -PathType Leaf) -and (Test-Path -LiteralPath $Marker -PathType Leaf)) {
    $recorded = Read-Marker $Marker
    if ($recorded['archive-sha256'] -eq $AssetSha256 -and
        $recorded['binary-sha256'] -eq (Get-PhoenixFileSha256 -Path $Binary)) {
        [Console]::Error.WriteLine("cached computer-use $Version")
        $Binary
        exit 0
    }
    [Console]::Error.WriteLine('replacing computer-use: version or checksum mismatch')
}

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ('phoenix-computer-use-' + [guid]::NewGuid().ToString('N'))
$Staging = Join-Path $TempDir 'extract'
try {
    $null = New-Item -ItemType Directory -Force -Path $TempDir, $Staging
    $Downloaded = Join-Path $TempDir $AssetName

    Resolve-PhoenixVerifiedDownload -Path $Downloaded -Uri $AssetUrl -Name $AssetName `
        -Sha256 $AssetSha256 -Size $AssetSize

    [Console]::Error.WriteLine("extracting computer-use $Version")
    Expand-Archive -LiteralPath $Downloaded -DestinationPath $Staging -Force
    $StagedBinary = Get-ChildItem -LiteralPath $Staging -Filter 'computer-use.exe' -Recurse -File | Select-Object -First 1
    if (-not $StagedBinary) {
        throw "The computer-use archive $AssetName does not contain computer-use.exe."
    }

    # Swap in only after a complete extraction, so a failed run never leaves a
    # half-installed tool behind.
    if (Test-Path -LiteralPath $InstallDir) { Remove-Item -LiteralPath $InstallDir -Recurse -Force }
    $null = New-Item -ItemType Directory -Force -Path $InstallDir
    Get-ChildItem -LiteralPath $Staging -Force | Move-Item -Destination $InstallDir -Force
    Set-Content -LiteralPath $Marker -Encoding Ascii -Value @(
        "archive-sha256=$AssetSha256",
        "binary-sha256=$(Get-PhoenixFileSha256 -Path $Binary)"
    )
}
finally {
    if (Test-Path -LiteralPath $TempDir) { Remove-Item -LiteralPath $TempDir -Recurse -Force }
}

if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) {
    throw "computer-use installation finished but $Binary is missing."
}
[Console]::Error.WriteLine("installed computer-use $Version")

$Binary
