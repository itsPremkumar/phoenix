# Plain-assertion tests for powershell/build/Enable-Cranelift.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')

$scriptPath = Join-Path $root 'powershell/build/Enable-Cranelift.ps1'


$hadEnv = Test-Path Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND
$previousEnv = $env:CARGO_PROFILE_DEV_CODEGEN_BACKEND
try {
    if (Test-Path Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND) {
        Remove-Item Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND
    }

    # Status should run without error when disabled.
    $null = & $scriptPath -Status
    Write-Host 'ok - status exits successfully when disabled'

    # Disable is safe/idempotent when unset.
    . $scriptPath -Disable
    Assert-False (Test-Path Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND) 'disable keeps env var unset when already unset'

    # Disable clears a session value.
    $env:CARGO_PROFILE_DEV_CODEGEN_BACKEND = 'cranelift'
    . $scriptPath -Disable
    Assert-False (Test-Path Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND) 'disable removes session env var'
}
finally {
    if ($hadEnv) { $env:CARGO_PROFILE_DEV_CODEGEN_BACKEND = $previousEnv } elseif (Test-Path Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND) { Remove-Item Env:CARGO_PROFILE_DEV_CODEGEN_BACKEND }
}

Write-Host 'Enable-Cranelift tests passed'
