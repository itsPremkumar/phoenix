<#
.SYNOPSIS
    Update the Windows scheduled service binary from a verified release package.
.DESCRIPTION
    This is a binary-only update for the existing repository-backed service.
    The served frontend must already match the package. Use -WhatIf to preflight.
    Provide the independently approved digest of build-manifest.json.
#>
[CmdletBinding(SupportsShouldProcess, ConfirmImpact='High')]
param(
    [string]$BaseUrl = '',
    [string]$TaskName = '',
    [ValidateRange(1,3600)][int]$TimeoutSeconds = 180,
    [string]$PackageDirectory,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ManifestSha256
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../shared/Phoenix.Config.ps1')
. (Join-Path $PSScriptRoot '../shared/Phoenix.Process.ps1')
if ([string]::IsNullOrWhiteSpace($TaskName)) { $TaskName = $script:PhoenixScheduledTaskName }

# Deployment layout constants (service install layout).
$PhoenixInstallRoot = Join-Path $env:APPDATA 'phoenix'
$PhoenixInstalledBinaryRelativePath = 'bin/phoenix.exe'
$PhoenixFrontendDistPrefix = 'frontend/dist/'
$PhoenixFrontendEntryPoint = 'frontend/dist/index.html'

if (-not $PackageDirectory -or -not $ManifestSha256) {
    throw 'Supply -PackageDirectory and the reviewed -ManifestSha256. A debug build cannot be deployed.'
}
if (-not $BaseUrl) { $BaseUrl = Get-PhoenixUrl }
$uri = [uri]$BaseUrl
if (-not $uri.IsLoopback -or $uri.Scheme -notin @('http','https') -or $uri.UserInfo -or
    $uri.AbsolutePath -ne '/' -or $uri.Query -or $uri.Fragment -or $uri.Port -ne $script:PhoenixPort) {
    throw 'Expected the configured loopback service URL without a path or credentials.'
}
$package = (Resolve-Path -LiteralPath $PackageDirectory).ProviderPath
$manifestPath = Join-Path $package 'build-manifest.json'
if ((Get-FileHash -LiteralPath $manifestPath -Algorithm SHA256).Hash -ne $ManifestSha256) {
    throw 'The package manifest does not match the approved digest.'
}
$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
if ($manifest.platform -ne 'win32' -or $manifest.profile -ne 'release') {
    throw 'Expected a Windows release package.'
}
& node (Join-Path $script:RepoRoot 'scripts/packaging/package-production.mjs') --verify $package
if ($LASTEXITCODE -ne 0) { throw "Package verification failed (exit $LASTEXITCODE)." }
$binary = @($manifest.files | Where-Object { $_.path -eq 'phoenix.exe' })
$assets = @($manifest.files | Where-Object { $_.path -like "$PhoenixFrontendDistPrefix*" })
if ($binary.Count -ne 1 -or $PhoenixFrontendEntryPoint -notin $assets.path) {
    throw 'Missing release binary or frontend entry point.'
}
foreach ($asset in $assets) {
    $served = Join-Path $script:RepoRoot $asset.path
    if ((Get-FileHash -LiteralPath $served -Algorithm SHA256).Hash -ne $asset.sha256) {
        throw "Repository frontend differs from the package at $($asset.path)."
    }
}
$installRoot = $PhoenixInstallRoot
$installed = Join-Path $installRoot $PhoenixInstalledBinaryRelativePath
if (Test-Path -LiteralPath (Join-Path $installRoot 'frontend/dist')) {
    throw 'A legacy duplicate frontend exists. Resolve the deployment layout before upgrading.'
}
$task = @(Get-ScheduledTask -TaskName $TaskName -ErrorAction Stop)
if ($task.Count -ne 1 -or $task[0].TaskName -ne $TaskName) { throw 'Expected a unique scheduled task.' }
$task = $task[0]
if ($task.Actions.Count -ne 1 -or $task.Actions[0].Execute.Trim('"') -ne $installed -or
    $task.Actions[0].WorkingDirectory -ne $script:RepoRoot -or
    $task.Actions[0].Arguments -notmatch '^service\s+run(\s|$)' -or $task.State -ne 'Running') {
    throw 'Unexpected task action, working directory or state. Refusing to replace the service.'
}
$oldHash = (Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash
if (-not $PSCmdlet.ShouldProcess($installed, "Replace and restart $TaskName")) { return }

function Stop-PhoenixDeploymentTask {
    Stop-ScheduledTask -InputObject $task -ErrorAction Stop
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $current = Get-ScheduledTask -TaskName $TaskName -TaskPath $task.TaskPath -ErrorAction Stop
        if ($current.State -eq 'Ready' -and -not (Test-PhoenixListener -Port $uri.Port)) { return }
        Start-Sleep -Seconds 1
    } while ($timer.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw 'The service did not stop or its port is still occupied.'
}

function Start-PhoenixDeploymentTask {
    Start-ScheduledTask -InputObject $task -ErrorAction Stop
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $ready = $true
        foreach ($endpoint in 'health','ready','live') {
            $remaining = [int][Math]::Ceiling($TimeoutSeconds - $timer.Elapsed.TotalSeconds)
            if ($remaining -le 0 -or -not (Wait-PhoenixHealth -Url "$($uri.AbsoluteUri)api/$endpoint" -Attempts 1 -TimeoutSec ([Math]::Min(5,$remaining)))) {
                $ready = $false
                break
            }
        }
        if ($ready -and (Get-ScheduledTask -TaskName $TaskName -TaskPath $task.TaskPath).State -eq 'Running') { return }
        Start-Sleep -Seconds 1
    } while ($timer.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw 'Scheduled task or service health checks failed.'
}

$id = [guid]::NewGuid().ToString('N')
$stage = "$installed.$id.new"
$backup = "$installed.$id.bak"
$replaced = $false
try {
    [IO.File]::Copy((Join-Path $package $binary[0].path), $stage, $false)
    if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $binary[0].sha256) {
        throw 'Staged executable digest mismatch.'
    }
    Stop-PhoenixDeploymentTask
    try {
        if ((Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash -ne $oldHash) {
            throw 'Installed binary changed during staging.'
        }
        [IO.File]::Replace($stage, $installed, $backup)
        $replaced = $true
        Start-PhoenixDeploymentTask
        Write-Host "Release health checks passed. Backup retained at $backup"
    } catch {
        $failure = $_.Exception.Message
        try {
            if ($replaced) {
                Stop-PhoenixDeploymentTask
                [IO.File]::Replace($backup, $installed, "$installed.$id.failed")
            }
            if ((Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash -ne $oldHash) {
                throw 'Previous executable digest mismatch.'
            }
            Start-PhoenixDeploymentTask
        } catch {
            throw "Deployment failed ($failure). Recovery failed ($($_.Exception.Message)). Inspect $installed and $backup."
        }
        throw "Deployment failed ($failure). Previous binary restored and checked."
    }
} finally {
    if (Test-Path -LiteralPath $stage -PathType Leaf) { Remove-Item -LiteralPath $stage -Force }
}
