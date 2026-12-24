#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const DOWNLOAD_AND_INSTALL_PS: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$form = New-Object System.Windows.Forms.Form
$form.Text = 'Phoenix AI Agent'
$form.Size = New-Object System.Drawing.Size(440, 175)
$form.StartPosition = 'CenterScreen'
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false
$form.MinimizeBox = $false
$form.TopMost = $true
try {
    $form.Icon = [System.Drawing.Icon]::ExtractAssociatedIcon([System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName)
} catch {}

$label = New-Object System.Windows.Forms.Label
$label.Location = New-Object System.Drawing.Point(20, 22)
$label.Size = New-Object System.Drawing.Size(390, 44)
$label.Font = New-Object System.Drawing.Font('Segoe UI', 10)
$label.Text = 'Checking for Phoenix AI Agent...'
$form.Controls.Add($label)

$bar = New-Object System.Windows.Forms.ProgressBar
$bar.Location = New-Object System.Drawing.Point(20, 76)
$bar.Size = New-Object System.Drawing.Size(385, 22)
$bar.Style = 'Marquee'
$bar.MarqueeAnimationSpeed = 25
$form.Controls.Add($bar)

function Set-Status([string]$text) {
    $label.Text = $text
    [System.Windows.Forms.Application]::DoEvents()
}

# Resolve the Phoenix UI URL. The port comes from PHOENIX_PORT, then the
# generated .endpoints.env (when present), then the historical fallback below
# for fully offline installs. No port is hardcoded in the launch calls.
function Get-PhoenixUrl {
    $launcherDir = [System.IO.Path]::GetDirectoryName([System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName)
    $hostName = '127.0.0.1'
    if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_HOST)) { $hostName = $env:PHOENIX_HOST }

    $port = $null
    if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_PORT)) {
        $candidate = $env:PHOENIX_PORT.Trim()
        if ($candidate -match '^\d+$') { $port = [int]$candidate }
    }
    if (-not $port) {
        # .endpoints.env is generated from config/endpoints.json by
        # powershell/build/generate-endpoint-env.ps1 and is gitignored.
        $envCandidates = @(
            (Join-Path (Get-Location) '.endpoints.env'),
            (Join-Path $launcherDir '.endpoints.env')
        )
        if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_WORKSPACE)) {
            $envCandidates += (Join-Path $env:PHOENIX_WORKSPACE '.endpoints.env')
        }
        $envCandidates += @(
            (Join-Path $env:USERPROFILE 'Videos\phoenix\.endpoints.env'),
            (Join-Path $env:USERPROFILE 'phoenix\.endpoints.env')
        )
        foreach ($envFile in $envCandidates) {
            if (-not (Test-Path $envFile)) { continue }
            foreach ($line in Get-Content $envFile) {
                if ($line -match '^\s*PHOENIX_PORT\s*=\s*(\d+)\s*$') {
                    $port = [int]$Matches[1]
                    break
                }
            }
            if ($port) { break }
        }
    }
    if (-not $port -or $port -lt 1 -or $port -gt 65535) {
        # Read the shared endpoint file when the checkout is available.
        foreach ($endpointFile in @((Join-Path (Get-Location) 'config\endpoints.json'), (Join-Path $launcherDir 'config\endpoints.json'))) {
            if (-not (Test-Path $endpointFile)) { continue }
            $raw = Get-Content -Raw $endpointFile
            $hostMatch = [regex]::Match($raw, '"host"\s*:\s*"([^"]+)"')
            if ($hostMatch.Success) { $hostName = $hostMatch.Groups[1].Value }
            $portMatch = [regex]::Match($raw, '"phoenix"\s*:\s*(\d+)')
            if ($portMatch.Success) { $port = [int]$portMatch.Groups[1].Value; break }
        }
    }
    if (-not $port -or $port -lt 1 -or $port -gt 65535) {
        # Final documented fallback: the historical Phoenix port, used only when
        # no configuration source is available (fully offline install).
        $port = 8181
    }
    return "http://$($hostName):$($port)"
}

$phoenixUrl = Get-PhoenixUrl

$form.Show()
[System.Windows.Forms.Application]::DoEvents()

try {
    $desktopExe = Join-Path $env:LOCALAPPDATA 'Phoenix\Phoenix.exe'
    if (Test-Path $desktopExe) {
        Set-Status 'Phoenix Desktop is already installed. Launching...'
        Start-Process -FilePath $desktopExe
        Start-Sleep -Milliseconds 800
        $form.Close()
        exit 0
    }

    $exeDir = [System.IO.Path]::GetDirectoryName([System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName)
    # Repository slug: PHOENIX_REPO_SLUG, then config/repo.json beside the
    # checkout or executable, then the historical fallback for bare installs.
    $repo = $env:PHOENIX_REPO_SLUG
    if ([string]::IsNullOrWhiteSpace($repo)) {
        foreach ($repoFile in @((Join-Path (Get-Location) 'config\repo.json'), (Join-Path $exeDir 'config\repo.json'))) {
            if (-not (Test-Path $repoFile)) { continue }
            $repoMatch = [regex]::Match((Get-Content -Raw $repoFile), '"slug"\s*:\s*"([^"]+)"')
            if ($repoMatch.Success) { $repo = $repoMatch.Groups[1].Value; break }
        }
    }
    if ([string]::IsNullOrWhiteSpace($repo)) { $repo = 'itsPremkumar/phoenix' }
    $release = $null
    Set-Status 'Checking latest Phoenix release on GitHub...'
    try {
        $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers @{ 'User-Agent' = 'PhoenixDownloader' } -TimeoutSec 12
    } catch {
        $release = $null
    }

    if ($release -and $release.assets) {
        $setupAsset = $release.assets | Where-Object { $_.name -like 'Phoenix_*_x64-setup.exe' } | Select-Object -First 1
        if ($setupAsset) {
            $setupExe = Join-Path $env:TEMP $setupAsset.name
            Set-Status "Downloading $($setupAsset.name)..."
            Invoke-WebRequest -Uri $setupAsset.browser_download_url -OutFile $setupExe
            Set-Status 'Installing Phoenix Desktop App...'
            Start-Process -FilePath $setupExe -ArgumentList '/S' -Wait
            Remove-Item $setupExe -Force -ErrorAction SilentlyContinue
            if (Test-Path $desktopExe) {
                Set-Status 'Launching Phoenix...'
                Start-Process -FilePath $desktopExe
            }
            $form.Close()
            exit 0
        }

        $cliAsset = $release.assets | Where-Object { $_.name -eq 'phoenix-x86_64-pc-windows-msvc.zip' } | Select-Object -First 1
        if ($cliAsset) {
            $zip = Join-Path $env:TEMP $cliAsset.name
            $dest = Join-Path $env:LOCALAPPDATA 'phoenix\bin'
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            Set-Status "Downloading $($cliAsset.name)..."
            Invoke-WebRequest -Uri $cliAsset.browser_download_url -OutFile $zip
            Expand-Archive -Path $zip -DestinationPath $dest -Force
            Remove-Item $zip -Force
            Set-Status 'Starting always-on service + tray icon...'
            Start-Process -FilePath (Join-Path $dest 'phoenix.exe') -ArgumentList 'service','install','--with-tray' -WindowStyle Hidden
            Start-Sleep -Seconds 3
            Start-Process $phoenixUrl
            $form.Close()
            exit 0
        }
    }

    # No GitHub Release published yet: use local phoenix.exe if installed, or download main branch & run powershell/entrypoints/setup.ps1
    $cliBin = Get-Command phoenix -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1
    if (-not $cliBin) {
        $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin\phoenix.exe'
        if (Test-Path $cargoBin) { $cliBin = $cargoBin }
    }
    if ($cliBin) {
        Set-Status 'Starting installed Phoenix agent + tray icon...'
        Start-Process -FilePath $cliBin -ArgumentList 'service','install','--with-tray' -WindowStyle Hidden
        Start-Sleep -Seconds 3
        Start-Process $phoenixUrl
        $form.Close()
        exit 0
    }

    $localCandidates = @()
    if (-not [string]::IsNullOrWhiteSpace($env:PHOENIX_WORKSPACE)) {
        $localCandidates += (Join-Path $env:PHOENIX_WORKSPACE 'powershell\entrypoints\setup.ps1')
    }
    $localCandidates += @(
        (Join-Path $exeDir 'powershell\entrypoints\setup.ps1'),
        (Join-Path (Get-Location) 'powershell\entrypoints\setup.ps1'),
        (Join-Path $env:USERPROFILE 'Videos\phoenix\powershell\entrypoints\setup.ps1'),
        (Join-Path $env:USERPROFILE 'phoenix\powershell\entrypoints\setup.ps1'),
        (Join-Path $env:USERPROFILE 'source\repos\phoenix\powershell\entrypoints\setup.ps1')
    )
    $localSetup = $localCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($localSetup) {
        Set-Status 'Found local Phoenix repository — running setup...'
        $form.Hide()
        $proc = Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',"`"$localSetup`"" -PassThru -Wait
        if ($proc.ExitCode -ne 0) {
            throw "Setup exited with code $($proc.ExitCode). Ensure Rust, Node.js, and Bun are installed."
        }
        $form.Close()
        exit 0
    }

    Set-Status 'No binary release yet — downloading source & running setup...'
    $srcZip = Join-Path $env:TEMP 'phoenix-main.zip'
    $srcRoot = Join-Path $env:LOCALAPPDATA 'phoenix\source'
    New-Item -ItemType Directory -Force -Path $srcRoot | Out-Null
    try {
        Invoke-WebRequest -Uri "https://github.com/$repo/archive/refs/heads/main.zip" -OutFile $srcZip
    } catch {
        throw "No published GitHub release or public main branch was found at https://github.com/$repo (404). Push main and tag a release on GitHub, or run setup.cmd inside your cloned phoenix folder."
    }
    Expand-Archive -Path $srcZip -DestinationPath $srcRoot -Force
    Remove-Item $srcZip -Force -ErrorAction SilentlyContinue
    $extracted = Join-Path $srcRoot 'phoenix-main\powershell\entrypoints\setup.ps1'
    if (Test-Path $extracted) {
        Set-Status 'Running Phoenix setup (this may take a few minutes)...'
        $form.Hide()
        $proc = Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',"`"$extracted`"" -PassThru -Wait
        if ($proc.ExitCode -ne 0) {
            throw "Setup exited with code $($proc.ExitCode). Ensure Rust, Node.js, and Bun are installed."
        }
        $form.Close()
        exit 0
    }
    throw 'Could not locate powershell/entrypoints/setup.ps1 after downloading repository archive.'
} catch {
    $form.Close()
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'Phoenix Downloader', 'OK', 'Error') | Out-Null
    exit 1
}
"#;

fn main() {
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        DOWNLOAD_AND_INSTALL_PS,
    ]);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match cmd.status() {
        Ok(status) if status.success() => {}
        Ok(_) => std::process::exit(1),
        Err(err) => {
            let escaped = format!("Failed to launch installer: {err}").replace('\'', "''");
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.MessageBox]::Show('{escaped}', 'Phoenix Downloader', 'OK', 'Error') | Out-Null"
            );
            let mut m = Command::new("powershell");
            m.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &script,
            ]);
            #[cfg(target_os = "windows")]
            m.creation_flags(CREATE_NO_WINDOW);
            let _ = m.status();
            std::process::exit(1);
        }
    }
}
