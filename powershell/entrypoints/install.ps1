#!/usr/bin/env pwsh
<#
.SYNOPSIS
  One-line binary installer for Phoenix on Windows.
.EXAMPLE
  # The documented bootstrap URL below is the only place the public repository
  # slug is written down: a fresh machine has no checkout from which to read
  # config/repo.json. Fork operators must set PHOENIX_REPO_SLUG (or install from
  # a checkout) so release assets are downloaded from their own repository.
  #   $env:PHOENIX_REPO_SLUG = 'owner/repo'
  #   irm https://raw.githubusercontent.com/itsPremkumar/phoenix/main/powershell/entrypoints/install.ps1 | iex
#>
$ErrorActionPreference = 'Stop'

# The slug is never embedded in executable code. It comes from the operator's
# PHOENIX_REPO_SLUG override or the checked-in config/repo.json; fail closed
# instead of silently downloading a fork's assets from the upstream repository.
# From a local checkout the shared resolver is used, with this script's extra
# ../../config/repo.json candidate passed as -ExtraCandidates so its
# candidate list is unchanged. This script also runs standalone via
# `irm ... | iex` with no checkout and no $PSScriptRoot, so the inline
# definition below is kept unchanged as the fallback for that path.
# From a checkout this script lives in powershell/entrypoints/, two levels
# below the repo root, so the shared helpers are at ../../powershell/shared/.
$repoResolver = if ($PSScriptRoot) { Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Repo.ps1' } else { '' }
if ($repoResolver -and (Test-Path -LiteralPath $repoResolver -PathType Leaf)) {
    . $repoResolver
    $Repo = Resolve-PhoenixRepoSlug -ScriptRoot $PSScriptRoot `
        -ExtraCandidates @((Join-Path $PSScriptRoot '../../config/repo.json'))
}
else {
    function Resolve-PhoenixRepoSlug {
        $override = $env:PHOENIX_REPO_SLUG
        if (-not [string]::IsNullOrWhiteSpace($override)) { return $override.Trim() }
        $candidates = @((Join-Path $PWD 'config/repo.json'))
        if ($PSScriptRoot) {
            $candidates += (Join-Path $PSScriptRoot 'config/repo.json')
            $candidates += (Join-Path $PSScriptRoot '../config/repo.json')
            $candidates += (Join-Path $PSScriptRoot '../../config/repo.json')
        }
        foreach ($candidate in $candidates) {
            if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
            try {
                $metadata = Get-Content -Raw -LiteralPath $candidate | ConvertFrom-Json
                if ($metadata -and -not [string]::IsNullOrWhiteSpace($metadata.slug)) {
                    return $metadata.slug.Trim()
                }
            } catch {
                Write-Warning "Could not read the repository slug from $candidate : $_"
            }
        }
        throw 'Phoenix repository slug is unknown. Set PHOENIX_REPO_SLUG to owner/repo (e.g. your fork), or run the installer from a Phoenix checkout.'
    }
    $Repo = Resolve-PhoenixRepoSlug
}

# Load the shared endpoint/version helpers. From a checkout the local copy is
# used; the published one-liner (`irm .../install.ps1 | iex`) has no checkout,
# so fetch the same three small files from the public repository into TEMP.
# The GitHub URLs below are intentional public URLs, not machine paths.
$configScript = if ($PSScriptRoot) { Join-Path $PSScriptRoot '../../powershell/shared/Phoenix.Config.ps1' } else { '' }
if ($configScript -and -not (Test-Path -LiteralPath $configScript)) { $configScript = Join-Path $PSScriptRoot 'config.ps1' }
if (-not (Test-Path -LiteralPath $configScript)) {
    $configBoot = Join-Path $env:TEMP ("phoenix-config-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force -Path (Join-Path $configBoot 'powershell/shared'), (Join-Path $configBoot 'config') | Out-Null
    Invoke-WebRequest -Uri "https://raw.githubusercontent.com/$Repo/main/powershell/shared/Phoenix.Config.ps1" `
        -OutFile (Join-Path $configBoot 'powershell/shared/Phoenix.Config.ps1') -UseBasicParsing
    foreach ($name in @('endpoints.json', 'versions.json')) {
        Invoke-WebRequest -Uri "https://raw.githubusercontent.com/$Repo/main/config/$name" `
            -OutFile (Join-Path $configBoot "config/$name") -UseBasicParsing
    }
    $configScript = Join-Path $configBoot 'powershell/shared/Phoenix.Config.ps1'
}
. $configScript

$InstallDir = Join-Path $env:LOCALAPPDATA "phoenix\bin"
$ConfigDir = Join-Path $env:APPDATA "phoenix"
$AssetName = "phoenix-x86_64-pc-windows-msvc.zip"

Write-Host "==> Installing Phoenix for Windows..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $InstallDir, $ConfigDir | Out-Null

$Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "phoenix-installer" }
$DesktopAsset = $Release.assets | Where-Object { $_.name -like "Phoenix_*_x64-setup.exe" } | Select-Object -First 1
if ($DesktopAsset) {
    $SetupExe = Join-Path $env:TEMP $DesktopAsset.name
    Write-Host "==> Downloading $($DesktopAsset.name)..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $DesktopAsset.browser_download_url -OutFile $SetupExe
    $installer = Start-Process -FilePath $SetupExe -ArgumentList "/S" -Wait -PassThru
    if ($installer.ExitCode -ne 0) {
        throw "The Phoenix desktop installer failed with exit code $($installer.ExitCode)."
    }
    Remove-Item $SetupExe -Force -ErrorAction SilentlyContinue
    $InstalledExe = Join-Path $env:LOCALAPPDATA "Phoenix\Phoenix.exe"
    if (Test-Path $InstalledExe) {
        Start-Process -FilePath $InstalledExe
    } else {
        Write-Warning "The installer finished but $InstalledExe was not found; launch Phoenix from the Start menu."
    }
    Write-Host "Phoenix Desktop ($($Release.tag_name)) installed and launched!" -ForegroundColor Green
    return
}

$Asset = $Release.assets | Where-Object { $_.name -eq $AssetName } | Select-Object -First 1
if (-not $Asset) {
    throw "Release asset '$AssetName' not found in $($Release.tag_name). You can build from source with .\setup.cmd."
}

$TmpZip = Join-Path $env:TEMP $AssetName
Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $TmpZip
Expand-Archive -Path $TmpZip -DestinationPath $InstallDir -Force
Remove-Item $TmpZip -Force

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$InstallDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$InstallDir", "User")
    $env:Path = "$env:Path;$InstallDir"
    Write-Host "Added $InstallDir to user PATH." -ForegroundColor Green
}

foreach ($f in @("phoenix.toml.example:phoenix.toml", ".env.example:.env")) {
    $parts = $f -split ":"
    $target = Join-Path $ConfigDir $parts[1]
    if (-not (Test-Path $target)) {
        Invoke-WebRequest -Uri "https://raw.githubusercontent.com/$Repo/main/$($parts[0])" -OutFile $target
    }
}

Write-Host "`nPhoenix $($Release.tag_name) installed to $InstallDir" -ForegroundColor Green
Write-Host "==> Installing & starting always-on self-healing service + tray icon..." -ForegroundColor Cyan
& (Join-Path $InstallDir "phoenix.exe") service install --with-tray
if ($LASTEXITCODE -ne 0) {
    throw "phoenix service install --with-tray failed with exit code $LASTEXITCODE."
}

$healthy = $false
for ($i = 0; $i -lt 30; $i++) {
    try {
        $resp = Invoke-WebRequest -Uri (Get-PhoenixHealthUrl) -UseBasicParsing -TimeoutSec 2
        if ($resp.StatusCode -eq 200) {
            $healthy = $true
            Start-Process (Get-PhoenixUrl)
            break
        }
    } catch {
        Start-Sleep -Seconds 1
    }
}
if (-not $healthy) {
    throw "Phoenix did not answer at $(Get-PhoenixHealthUrl) within 30 attempts; check 'phoenix service status'."
}
Write-Host "Phoenix is running (always-on + tray icon) at $(Get-PhoenixUrl)" -ForegroundColor Green
