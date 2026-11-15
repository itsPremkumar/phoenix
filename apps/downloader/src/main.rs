#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const DOWNLOAD_AND_INSTALL_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$repo = 'itsPremkumar/phoenix'
$rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers @{ 'User-Agent' = 'PhoenixDownloader' }
$asset = $rel.assets | Where-Object { $_.name -like 'Phoenix_*_x64-setup.exe' } | Select-Object -First 1
if (-not $asset) {
    $asset = $rel.assets | Where-Object { $_.name -eq 'phoenix-x86_64-pc-windows-msvc.zip' } | Select-Object -First 1
    if (-not $asset) { throw 'No Windows release asset found.' }
    $zip = Join-Path $env:TEMP $asset.name
    $dest = Join-Path $env:LOCALAPPDATA 'phoenix\bin'
    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip
    Expand-Archive -Path $zip -DestinationPath $dest -Force
    Remove-Item $zip -Force
    Start-Process -FilePath (Join-Path $dest 'phoenix.exe') -ArgumentList 'service','install','--with-tray' -WindowStyle Hidden
    Start-Sleep -Seconds 3
    Start-Process 'http://127.0.0.1:8181'
    exit 0
}
$setupExe = Join-Path $env:TEMP $asset.name
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $setupExe
Start-Process -FilePath $setupExe -ArgumentList '/S' -Wait
Remove-Item $setupExe -Force -ErrorAction SilentlyContinue
$installed = Join-Path $env:LOCALAPPDATA 'Phoenix\Phoenix.exe'
if (Test-Path $installed) {
    Start-Process -FilePath $installed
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
        Ok(status) => {
            show_error(&format!(
                "Phoenix installation exited with status {status}. Check your internet connection or install from https://github.com/itsPremkumar/phoenix/releases"
            ));
            std::process::exit(1);
        }
        Err(err) => {
            show_error(&format!("Failed to launch PowerShell installer: {err}"));
            std::process::exit(1);
        }
    }
}

fn show_error(message: &str) {
    let escaped = message.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show('{escaped}', 'Phoenix Downloader', 'OK', 'Error') | Out-Null"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.status();
}
