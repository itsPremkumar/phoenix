<#
.SYNOPSIS
  Preview or clean Phoenix's Cargo artifacts for the selected build profile.

.DESCRIPTION
  Defaults to the dev profile and Cargo's dry-run. Use -CargoProfile fast to
  select Phoenix's fast profile. An actual cleanup requires -Apply, and a target
  directory outside the checkout also requires -AcknowledgeSharedTarget because
  Cargo may remove profile artifacts created by other workspaces using that target.
  The script never stops build or application processes and refuses cleanup
  while Cargo/rustc or a process launched from the selected profile directory is running.

.EXAMPLE
  pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1

.EXAMPLE
  pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1 -CargoProfile fast

.EXAMPLE
  pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1 -Apply -AcknowledgeSharedTarget -Confirm:$false

.EXAMPLE
  pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1 -CargoProfile fast -Apply -AcknowledgeSharedTarget -Confirm:$false
#>
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'High')]
param(
    [ValidateSet('dev', 'fast')]
    [string]$CargoProfile = 'dev',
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

function Assert-ProfileExecutablesIdle([string]$TargetDirectory, [string]$Profile) {
    $profileOutputDirectory = if ($Profile -eq 'dev') { 'debug' } else { $Profile }
    $profileDirectory = Join-Path $TargetDirectory $profileOutputDirectory
    $profilePrefix = $profileDirectory.TrimEnd('\') + '\'
    $active = @(Get-CimInstance -ClassName Win32_Process | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith(
            $profilePrefix,
            [StringComparison]::OrdinalIgnoreCase
        )
    })
    if ($active.Count -gt 0) {
        $details = ($active | ForEach-Object { '{0} PID {1}' -f $_.Name, $_.ProcessId }) -join ', '
        throw "Cargo cleanup stopped because executables in profile '$Profile' are running: $details. Close them and retry."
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
    $profileOutputDirectory = if ($CargoProfile -eq 'dev') { 'debug (includes test artifacts)' } else { $CargoProfile }
    Write-Host "Profile: $CargoProfile (Cargo output directory: $profileOutputDirectory)"

    if (-not (Test-Path -LiteralPath $targetDirectory -PathType Container)) {
        Write-Host 'Target directory does not exist; nothing to clean.'
        return
    }

    Assert-CargoIdle
    Assert-ProfileExecutablesIdle -TargetDirectory $targetDirectory -Profile $CargoProfile
    $dryRunArguments = @('clean', '--profile', $CargoProfile, '--manifest-path', $manifestPath, '--dry-run')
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
    Assert-ProfileExecutablesIdle -TargetDirectory $targetDirectory -Profile $CargoProfile
    $description = if ($sharedTarget) {
        "Cargo $CargoProfile artifacts in shared target $targetDirectory"
    } else {
        "Cargo $CargoProfile artifacts in $targetDirectory"
    }
    $action = if ($CargoProfile -eq 'dev') {
        'Remove generated dev/test build artifacts'
    } else {
        "Remove generated $CargoProfile build artifacts"
    }
    if ($PSCmdlet.ShouldProcess($description, $action)) {
        $cleanArguments = @('clean', '--profile', $CargoProfile, '--manifest-path', $manifestPath)
        & cargo @cleanArguments
        $cleanExitCode = $LASTEXITCODE
        if ($cleanExitCode -ne 0) {
            throw "cargo clean failed with exit code $cleanExitCode. Source files and features were not changed."
        }
        Write-Host "Cargo $CargoProfile artifacts cleaned. Source files and feature definitions remain intact."
    }
} finally {
    Pop-Location
}
