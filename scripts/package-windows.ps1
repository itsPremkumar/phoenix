<#
.SYNOPSIS
    Phoenix Windows Release Packaging Script
.DESCRIPTION
    Creates a production-ready, distributable Windows package in dist\phoenix-windows-x64\
    with automated one-click installer, native launcher, tray host, and pre-built frontend.
#>

$ErrorActionPreference = 'Stop'
$repoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$distDir = Join-Path $repoRoot "dist\phoenix-windows-x64"

Write-Host "=== Packaging Phoenix AI Agent for Windows x64 ===" -ForegroundColor Cyan

# 1. Clean and prepare dist directory
if (Test-Path $distDir) {
    Remove-Item -Path $distDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$distBin = Join-Path $distDir "bin"
$distTray = Join-Path $distDir "tray"
$distFrontend = Join-Path $distDir "apps\frontend\dist"
$distAssets = Join-Path $distDir "assets"

New-Item -ItemType Directory -Force -Path $distBin | Out-Null
New-Item -ItemType Directory -Force -Path $distTray | Out-Null
New-Item -ItemType Directory -Force -Path $distAssets | Out-Null

# 2. Copy Binaries & Scripts
Write-Host "Copying engine binaries and desktop scripts..." -ForegroundColor Yellow
$phoenixExe = Join-Path $repoRoot "target\debug\phoenix.exe"
if (-not (Test-Path $phoenixExe)) {
    $phoenixExe = "$env:APPDATA\phoenix\bin\phoenix.exe"
}
Copy-Item -Path $phoenixExe -Destination (Join-Path $distBin "phoenix.exe") -Force
Copy-Item -Path (Join-Path $repoRoot "apps\desktop\launch-phoenix.ps1") -Destination (Join-Path $distBin "launch-phoenix.ps1") -Force
Copy-Item -Path (Join-Path $repoRoot "apps\desktop\Phoenix.cmd") -Destination (Join-Path $distBin "Phoenix.cmd") -Force
Copy-Item -Path "$env:APPDATA\phoenix\tray\tray.ps1" -Destination (Join-Path $distTray "tray.ps1") -Force

# 3. Copy Icon Assets
Write-Host "Copying icon assets..." -ForegroundColor Yellow
Copy-Item -Path (Join-Path $repoRoot "apps\frontend\src-tauri\icons\icon.ico") -Destination (Join-Path $distAssets "icon.ico") -Force

# 4. Copy Frontend Build
Write-Host "Copying built frontend distribution..." -ForegroundColor Yellow
$frontendDist = Join-Path $repoRoot "apps\frontend\dist"
Copy-Item -Path $frontendDist -Destination $distFrontend -Recurse -Force

# 5. Generate Standalone Installer Script (install.ps1)
Write-Host "Generating one-click installer (install.ps1)..." -ForegroundColor Yellow
$installerContent = @'
# Phoenix AI Agent - One-Click Windows Installer
$ErrorActionPreference = 'Stop'
Write-Host "Installing Phoenix AI Agent..." -ForegroundColor Cyan

$appData = Join-Path $env:APPDATA "phoenix"
$binDir = Join-Path $appData "bin"
$trayDir = Join-Path $appData "tray"
$frontendDir = Join-Path $appData "apps\frontend\dist"
$assetsDir = Join-Path $appData "assets"

New-Item -ItemType Directory -Force -Path $binDir | Out-Null
New-Item -ItemType Directory -Force -Path $trayDir | Out-Null
New-Item -ItemType Directory -Force -Path $assetsDir | Out-Null

$scriptDir = $PSScriptRoot

# Copy files
Copy-Item -Path "$scriptDir\bin\*" -Destination $binDir -Recurse -Force
Copy-Item -Path "$scriptDir\tray\*" -Destination $trayDir -Recurse -Force
Copy-Item -Path "$scriptDir\assets\*" -Destination $assetsDir -Recurse -Force
if (Test-Path "$scriptDir\apps\frontend\dist") {
    Copy-Item -Path "$scriptDir\apps\frontend\dist" -Destination (Join-Path $appData "apps\frontend\dist") -Recurse -Force
}

# Create Shortcuts
$wsh = New-Object -ComObject WScript.Shell
$cmdPath = Join-Path $binDir "Phoenix.cmd"
$iconPath = Join-Path $assetsDir "icon.ico"

# Start Menu
$startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Phoenix"
New-Item -ItemType Directory -Force -Path $startMenu | Out-Null
$shortcut = $wsh.CreateShortcut("$startMenu\Phoenix AI Agent.lnk")
$shortcut.TargetPath = $cmdPath
$shortcut.WorkingDirectory = $binDir
$shortcut.Description = "Phoenix AI Agent - Local-first Autonomous AI Platform"
$shortcut.IconLocation = "$iconPath,0"
$shortcut.WindowStyle = 7
$shortcut.Save()

# Desktop
$desktopShortcut = $wsh.CreateShortcut("$env:USERPROFILE\Desktop\Phoenix AI Agent.lnk")
$desktopShortcut.TargetPath = $cmdPath
$desktopShortcut.WorkingDirectory = $binDir
$desktopShortcut.Description = "Phoenix AI Agent - Local-first Autonomous AI Platform"
$desktopShortcut.IconLocation = "$iconPath,0"
$desktopShortcut.WindowStyle = 7
$desktopShortcut.Save()

# Configure Windows Run Key for Autostart Tray
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
Set-ItemProperty -Path $runKey -Name "PhoenixTray" -Value "`"$cmdPath`""

Write-Host "Phoenix AI Agent installed successfully!" -ForegroundColor Green
Write-Host "Launching Phoenix..." -ForegroundColor Cyan
& "$cmdPath"
'@

$installerPath = Join-Path $distDir "install.ps1"
$installerContent | Out-File -FilePath $installerPath -Encoding utf8

Write-Host "=== Package created successfully at: $distDir ===" -ForegroundColor Green
