<#
.SYNOPSIS
  Preview or clean Phoenix's Cargo dev/test artifacts.

.DESCRIPTION
  Defaults to Cargo's dry-run. An actual cleanup requires -Apply, and a target
  directory outside the checkout also requires -AcknowledgeSharedTarget because
  Cargo may remove debug artifacts created by other workspaces using that target.
  The script never stops build or application processes and refuses cleanup
  while Cargo/rustc or a process launched from the target directory is running.

.EXAMPLE
  pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1

.EXAMPLE
  pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1 -Apply -AcknowledgeSharedTarget -Confirm:$false
#>
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'High')]
param(
    [switch]$Apply,
    [switch]$AcknowledgeSharedTarget
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$manifestPath = Join-Path $repoRoot 'Cargo.toml'

function Assert-CargoIdle {
    $active = @(Get-CimInstance -ClassName Win32_Process | Where-Object {
        $_.Name -in @('cargo.exe', 'rustc.exe')
    })
    if ($active.Count -gt 0) {
        $details = ($active | ForEach-Object { '{0} PID {1}' -f $_.Name, $_.ProcessId }) -join ', '
        throw "Cargo cleanup stopped because compiler processes are active: $details. Wait for them to finish and retry."
    }
}

function Assert-TargetExecutablesIdle([string]$TargetDirectory) {
    $targetPrefix = $TargetDirectory.TrimEnd('\') + '\'
    $active = @(Get-CimInstance -ClassName Win32_Process | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith(
            $targetPrefix,
            [StringComparison]::OrdinalIgnoreCase
        )
    })
    if ($active.Count -gt 0) {
        $details = ($active | ForEach-Object { '{0} PID {1}' -f $_.Name, $_.ProcessId }) -join ', '
        throw "Cargo cleanup stopped because target executables are running: $details. Close them and retry."
    }
}

Push-Location -LiteralPath $repoRoot
try {
    Assert-CargoIdle

    $metadataOutput = & cargo metadata --no-deps --format-version 1 --locked --manifest-path $manifestPath
    $metadataExitCode = $LASTEXITCODE
    if ($metadataExitCode -ne 0) {
        throw "cargo metadata failed with exit code $metadataExitCode; no cleanup was attempted."
    }
    $metadata = ($metadataOutput -join [Environment]::NewLine) | ConvertFrom-Json
    if ([string]::IsNullOrWhiteSpace([string]$metadata.target_directory)) {
        throw 'Cargo metadata did not report a target directory; no cleanup was attempted.'
    }

    $targetDirectory = [IO.Path]::GetFullPath([string]$metadata.target_directory)
    $targetRoot = [IO.Path]::GetPathRoot($targetDirectory)
    if ($targetDirectory.TrimEnd('\') -eq $targetRoot.TrimEnd('\')) {
        throw "Refusing to clean a drive root: $targetDirectory"
    }

    $repoDirectory = [IO.Path]::GetFullPath($repoRoot).TrimEnd('\')
    if ($targetDirectory.TrimEnd('\') -eq $repoDirectory) {
        throw "Refusing to use the checkout root as Cargo's target directory: $targetDirectory"
    }
    $targetPrefix = $targetDirectory.TrimEnd('\') + '\'
    if ($repoDirectory.StartsWith($targetPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to clean a target directory that contains the checkout: $targetDirectory"
    }

    $repoPrefix = $repoDirectory + '\'
    $sharedTarget = -not $targetDirectory.StartsWith($repoPrefix, [StringComparison]::OrdinalIgnoreCase)
    Write-Host "Cargo target directory: $targetDirectory"
    Write-Host 'Profile: dev (Cargo output directory: debug; includes dev and test artifacts)'

    if (-not (Test-Path -LiteralPath $targetDirectory -PathType Container)) {
        Write-Host 'Target directory does not exist; nothing to clean.'
        return
    }

    Assert-CargoIdle
    Assert-TargetExecutablesIdle -TargetDirectory $targetDirectory
    $dryRunArguments = @('clean', '--profile', 'dev', '--manifest-path', $manifestPath, '--dry-run')
    & cargo @dryRunArguments
    $dryRunExitCode = $LASTEXITCODE
    if ($dryRunExitCode -ne 0) {
        throw "cargo clean dry-run failed with exit code $dryRunExitCode; no cleanup was attempted."
    }

    if (-not $Apply) {
        Write-Host 'Dry-run only. Review the removal scope above; pass -Apply to clean these generated artifacts.'
        return
    }

    if ($sharedTarget -and -not $AcknowledgeSharedTarget) {
        throw 'The target directory is outside the checkout and may be shared. Review the dry-run, then pass -AcknowledgeSharedTarget to proceed.'
    }

    Assert-CargoIdle
    Assert-TargetExecutablesIdle -TargetDirectory $targetDirectory
    $description = if ($sharedTarget) {
        "Cargo dev artifacts in shared target $targetDirectory"
    } else {
        "Cargo dev artifacts in $targetDirectory"
    }
    if ($PSCmdlet.ShouldProcess($description, 'Remove generated dev/test build artifacts')) {
        $cleanArguments = @('clean', '--profile', 'dev', '--manifest-path', $manifestPath)
        & cargo @cleanArguments
        $cleanExitCode = $LASTEXITCODE
        if ($cleanExitCode -ne 0) {
            throw "cargo clean failed with exit code $cleanExitCode. Source files and features were not changed."
        }
        Write-Host 'Cargo dev/test artifacts cleaned. Source files and feature definitions remain intact.'
    }
} finally {
    Pop-Location
}
