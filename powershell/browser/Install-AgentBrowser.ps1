# Installs the pinned Vercel agent-browser CLI for the current user, outside the
# repository:
#
#   <root>\agent-browser\agent-browser.exe
#
# <root> is $env:PHOENIX_BROWSER_INSTALL_ROOT when set, otherwise
# %LOCALAPPDATA%\phoenix\browser. Nothing is written into the repository.
#
# The Windows x64 asset is pinned by version, URL, byte size and SHA-256. The
# SHA-256 is the digest GitHub publishes for the release asset. A file is used
# only after its hash and size match; an existing verified binary is reused, so
# a re-run downloads nothing. The verified download is kept under
# <root>\agent-browser\.downloads so a deleted binary can be restored without
# network access.
#
# The script prints only the installed binary path on stdout; progress goes to
# stderr.
#
# Source: https://github.com/vercel-labs/agent-browser (Apache-2.0)
# agent-browser is the agent driver/harness. It can launch other engines,
# including Obscura (`--engine obscura`); see docs/user/BROWSER_ENGINES.md.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Asset.ps1')

$Version = '0.45.1'
$AssetName = 'agent-browser-win32-x64.exe'
$AssetUrl = "https://github.com/vercel-labs/agent-browser/releases/download/v$Version/$AssetName"
$AssetSha256 = 'a90d64f8b010b0fcba570b4835ccbf8e5b6ca3b0ac9bc325ecb03fa96b19fa29'
$AssetSize = 25354752

Assert-PhoenixWindowsX64Asset -ProductName 'agent-browser' -Version $Version
$InstallRoot = Resolve-PhoenixBrowserInstallRoot
$ToolDir = Join-Path $InstallRoot 'agent-browser'
$Downloads = Join-Path $ToolDir '.downloads'
$Binary = Join-Path $ToolDir 'agent-browser.exe'
$VersionMarker = Join-Path $ToolDir 'VERSION'

$null = New-Item -ItemType Directory -Force -Path $ToolDir, $Downloads

if ((Test-Path -LiteralPath $Binary -PathType Leaf) -and
    (Test-Path -LiteralPath $VersionMarker -PathType Leaf) -and
    ((Get-Content -Raw -LiteralPath $VersionMarker).Trim() -eq $Version) -and
    ((Get-PhoenixFileSha256 -Path $Binary) -eq $AssetSha256)) {
    [Console]::Error.WriteLine("cached agent-browser $Version")
    $Binary
    exit 0
}

if (Test-Path -LiteralPath $Binary) {
    [Console]::Error.WriteLine('replacing agent-browser.exe: version or checksum mismatch')
    Remove-Item -LiteralPath $Binary -Force
}

$Staged = Join-Path $Downloads $AssetName
Resolve-PhoenixVerifiedDownload -Path $Staged -Uri $AssetUrl -Name $AssetName `
    -Sha256 $AssetSha256 -Size $AssetSize

Copy-Item -LiteralPath $Staged -Destination $Binary -Force
Set-Content -LiteralPath $VersionMarker -Value $Version -NoNewline -Encoding Ascii
[Console]::Error.WriteLine("installed agent-browser $Version")

$Binary
