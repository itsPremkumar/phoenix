# Installs the pinned Obscura headless browser engine for the current user,
# outside the repository:
#
#   <root>\obscura\<version>\obscura.exe
#
# <root> is $env:PHOENIX_BROWSER_INSTALL_ROOT when set, otherwise
# %LOCALAPPDATA%\phoenix\browser. Nothing is written into the repository.
#
# The Windows x64 render-enabled archive is pinned by version, URL, byte size
# and SHA-256. The SHA-256 is the digest GitHub publishes for the release asset
# (the release also publishes SHA256SUMS). A file is used only after its hash
# and size match; an existing verified install is reused, so a re-run downloads
# nothing. The verified archive is kept under <root>\obscura\.downloads so a
# deleted install can be restored without network access.
#
# The script prints only the installed binary path on stdout; progress goes to
# stderr.
#
# Source: https://github.com/h4ckf0r0day/obscura (Apache-2.0)
# Obscura is the lightweight Rust engine. It runs standalone (`obscura fetch`,
# `obscura serve`) or as agent-browser's engine (`--engine obscura`); see
# docs/user/BROWSER_ENGINES.md.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Asset.ps1')

$Version = '0.2.9'
$AssetName = 'obscura-x86_64-windows.zip'
$AssetUrl = "https://github.com/h4ckf0r0day/obscura/releases/download/v$Version/$AssetName"
$AssetSha256 = '3f0b770e5eee4aa2f3de8c0fff871cab47f5ec3c315312f7659b420acc9554e9'
$AssetSize = 72908826

Assert-PhoenixWindowsX64Asset -ProductName 'Obscura' -Version $Version
$InstallRoot = Resolve-PhoenixBrowserInstallRoot
$ToolDir = Join-Path $InstallRoot 'obscura'
$Downloads = Join-Path $ToolDir '.downloads'
$InstallDir = Join-Path $ToolDir $Version
$Binary = Join-Path $InstallDir 'obscura.exe'
$Marker = Join-Path $InstallDir '.installed'

$null = New-Item -ItemType Directory -Force -Path $ToolDir, $Downloads

if ((Test-Path -LiteralPath $Binary -PathType Leaf) -and
    (Test-Path -LiteralPath $Marker -PathType Leaf) -and
    ((Get-Content -Raw -LiteralPath $Marker).Trim() -eq $AssetSha256)) {
    [Console]::Error.WriteLine("cached obscura $Version")
    $Binary
    exit 0
}

$Staged = Join-Path $Downloads $AssetName
Resolve-PhoenixVerifiedDownload -Path $Staged -Uri $AssetUrl -Name $AssetName `
    -Sha256 $AssetSha256 -Size $AssetSize

# Extract next to the target, then swap in, so a failed extraction never leaves
# a half-installed engine behind.
$Staging = Join-Path $ToolDir ('.staging-' + [guid]::NewGuid().ToString('N'))
try {
    [Console]::Error.WriteLine("extracting obscura $Version")
    Expand-Archive -LiteralPath $Staged -DestinationPath $Staging -Force
    $StagedBinary = Get-ChildItem -LiteralPath $Staging -Filter 'obscura.exe' -Recurse -File | Select-Object -First 1
    if (-not $StagedBinary) {
        throw "The Obscura archive $AssetName does not contain obscura.exe."
    }
    if (Test-Path -LiteralPath $InstallDir) { Remove-Item -LiteralPath $InstallDir -Recurse -Force }
    $null = New-Item -ItemType Directory -Force -Path $InstallDir
    Get-ChildItem -LiteralPath $Staging -Force | Move-Item -Destination $InstallDir -Force
    Set-Content -LiteralPath $Marker -Value $AssetSha256 -NoNewline -Encoding Ascii
}
finally {
    if (Test-Path -LiteralPath $Staging) { Remove-Item -LiteralPath $Staging -Recurse -Force }
}

if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) {
    throw "Obscura installation finished but $Binary is missing."
}
[Console]::Error.WriteLine("installed obscura $Version")

$Binary
