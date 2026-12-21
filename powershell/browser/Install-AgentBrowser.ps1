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

$Version = '0.45.1'
$AssetName = 'agent-browser-win32-x64.exe'
$AssetUrl = "https://github.com/vercel-labs/agent-browser/releases/download/v$Version/$AssetName"
$AssetSha256 = 'a90d64f8b010b0fcba570b4835ccbf8e5b6ca3b0ac9bc325ecb03fa96b19fa29'
$AssetSize = 25354752

if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw "agent-browser $Version is pinned only for Windows x64; this host is $([Environment]::OSVersion.Platform) $($env:PROCESSOR_ARCHITECTURE)."
}
if (-not $env:PHOENIX_BROWSER_INSTALL_ROOT -and -not $env:LOCALAPPDATA) {
    throw 'LOCALAPPDATA is not set; set PHOENIX_BROWSER_INSTALL_ROOT to choose the install root.'
}
$InstallRoot = if ($env:PHOENIX_BROWSER_INSTALL_ROOT) { $env:PHOENIX_BROWSER_INSTALL_ROOT } else { Join-Path $env:LOCALAPPDATA 'phoenix\browser' }
$ToolDir = Join-Path $InstallRoot 'agent-browser'
$Downloads = Join-Path $ToolDir '.downloads'
$Binary = Join-Path $ToolDir 'agent-browser.exe'
$VersionMarker = Join-Path $ToolDir 'VERSION'

function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Assert-Asset([string]$Path) {
    $actual = Get-Sha256 $Path
    if ($actual -ne $AssetSha256) {
        throw "SHA-256 mismatch for $AssetName`: expected $AssetSha256, got $actual ($Path)"
    }
    $size = (Get-Item -LiteralPath $Path).Length
    if ($size -ne $AssetSize) {
        throw "Size mismatch for $AssetName`: expected $AssetSize bytes, got $size ($Path)"
    }
}

$null = New-Item -ItemType Directory -Force -Path $ToolDir, $Downloads

if ((Test-Path -LiteralPath $Binary -PathType Leaf) -and
    (Test-Path -LiteralPath $VersionMarker -PathType Leaf) -and
    ((Get-Content -Raw -LiteralPath $VersionMarker).Trim() -eq $Version) -and
    ((Get-Sha256 $Binary) -eq $AssetSha256)) {
    [Console]::Error.WriteLine("cached agent-browser $Version")
    $Binary
    exit 0
}

if (Test-Path -LiteralPath $Binary) {
    [Console]::Error.WriteLine('replacing agent-browser.exe: version or checksum mismatch')
    Remove-Item -LiteralPath $Binary -Force
}

$Staged = Join-Path $Downloads $AssetName
if ((Test-Path -LiteralPath $Staged) -and ((Get-Sha256 $Staged) -eq $AssetSha256)) {
    [Console]::Error.WriteLine("reusing verified download $AssetName")
}
else {
    if (Test-Path -LiteralPath $Staged) { Remove-Item -LiteralPath $Staged -Force }
    [Console]::Error.WriteLine("downloading $AssetUrl")
    Invoke-WebRequest -Uri $AssetUrl -OutFile $Staged -UseBasicParsing
    Assert-Asset $Staged
}

Copy-Item -LiteralPath $Staged -Destination $Binary -Force
Set-Content -LiteralPath $VersionMarker -Value $Version -NoNewline -Encoding Ascii
[Console]::Error.WriteLine("installed agent-browser $Version")

$Binary
