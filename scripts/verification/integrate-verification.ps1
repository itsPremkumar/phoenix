#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Integrate the formal verification engine into the Phoenix CI/CD pipeline.
    
    This script runs the verification engine against the workspace and produces
    a report that can be used by the CI system to gate changes.
#>

param(
    [Parameter(Mandatory=$true)]
    [string]$RootDirectory,
    
    [Parameter(Mandary=$false)]
    [string]$Profile = "standard",
    
    [Parameter(Mandatory=$false)]
    [string]$OutputPath,
    
    [Parameter(Mandatory=$false)]
    [bool]$FailOnUnverified = $true
)

$ErrorActionPreference = 'Stop'

Write-Output "=== Phoenix Formal Verification Engine Integration ==="
Write-Output "Root: $RootDirectory"
Write-Output "Profile: $Profile"

# Change to the root directory
Push-Location $RootDirectory

# Initialize results
$allResults = @()
$gateResults = @()

# 1. Run integrity ratchet
Write-Output "`n[1/6] Running integrity ratchet..."
try {
    $verificationDir = Join-Path $RootDirectory 'crates/verification'
    $dotnetTool = Join-Path $RootDirectory 'scripts/integrity/check-integrity.mjs'
    
    if (Test-Path $dotnetTool) {
        $integrityResult = & node $dotnetTool --root $RootDirectory
        $integrityExitCode = $LASTEXITCODE
        
        $allResults += [pscustomobject]@{
            Name = "Integrity Ratchet"
            ExitCode = $integrityExitCode
            Passed = $integrityExitCode -eq 0
            Details = "Checked unsafe sites and allow/expect attributes"
        }
        
        if ($integrityExitCode -ne 0) {
            Write-Warning "Integrity ratchet: inventory increased - new unsafe code or suppressions detected"
        }
    } else {
        Write-Output "Skipping integrity ratchet: script not found at $dotnetTool"
    }
} catch {
    Write-Output "Failed to run integrity ratchet: $($_.Exception.Message)"
}

# 2. Run Clippy static analysis
Write-Output "`n[2/6] Running Clippy static analysis..."
try {
    $clippyResult = & cargo clippy --workspace -- -D warnings 2>&1
    $clippyExitCode = $LASTEXITCODE
    
    $allResults += [pscustomobject]@{
        Name = "Clippy"
        ExitCode = $clippyExitCode
        Passed = $clippyExitCode -eq 0
        Details = "Static analysis with Clippy"
    }
    
    if ($clippyExitCode -ne 0) {
        Write-Warning "Clippy found warnings or errors"
    }
} catch {
    Write-Output "Failed to run Clippy: $($_.Exception.Message)"
}

# 3. Run cargo audit for vulnerability detection
Write-Output "`n[3/6] Running cargo-audit..."
try {
    $auditResult = & cargo audit 2>&1
    $auditExitCode = $LASTEXITCODE
    
    $allResults += [pscustomobject]@{
        Name = "cargo-audit"
        ExitCode = $auditExitCode
        Passed = $auditExitCode -eq 0
        Details = "Dependency vulnerability check"
    }
    
    if ($auditExitCode -ne 0) {
        Write-Warning "cargo-audit found vulnerabilities"
    }
} catch {
    Write-Output "Failed to run cargo-audit: $($_.Exception.Message)"
}

# 4. Run cargo-deny for license/policy checks
Write-Output "`n[4/6] Running cargo-deny..."
try {
    $denyResult = & cargo deny check 2>&1
    $denyExitCode = $LASTEXITCODE
    
    $allResults += [pscustomobject]@{
        Name = "cargo-deny"
        ExitCode = $denyExitCode
        Passed = $denyExitCode -eq 0
        Details = "License and policy compliance check"
    }
    
    if ($denyExitCode -ne 0) {
        Write-Warning "cargo-deny found policy violations"
    }
} catch {
    Write-Output "Failed to run cargo-deny: $($_.Exception.Message)"
}

# 5. Run formal verification (if available and profile allows)
Write-Output "`n[5/6] Running formal verification..."
$formalVerified = $false

if ($Profile -ge "deep" -or $Profile -eq "standard") {
    # Try to run Kani if available
    Write-Output "  Checking Kani verification..."
    $cargoKani = & cargo kani 2>&1
    $kaniExitCode = $LASTEXITCODE
    
    $allResults += [pscustomobject]@{
        Name = "Kani"
        ExitCode = $kaniExitCode
        Passed = $kaniExitCode -eq 0
        Details = "Formal verification with Kani"
    }
    
    if ($kaniExitCode -eq 0) {
        $formalVerified = $true
        Write-Output "  Kani verification passed"
    } else {
        Write-Output "  Kani verification skipped or failed (may be unavailable or too resource-intensive)"
    }
    
    # Try Creusot if available
    Write-Output "  Checking Creusot verification..."
    $cargoCreusot = & cargo creusot --check 2>&1
    $creusotExitCode = $LASTEXITCODE
    
    $allResults += [pscustomobject]@{
        Name = "Creusot"
        ExitCode = $creusotExitCode
        Passed = $creusotExitCode -eq 0
        Details = "Formal verification with Creusot"
    }
    
    if ($creusotExitCode -ne 0) {
        Write-Output "  Creusot verification skipped or failed"
    }
    
    # Try Verus if available
    Write-Output "  Checking Verus verification..."
    # Verus requires special compilation; skip if not set up
    Write-Output "  Verus: skipped (requires special setup)"
} catch {
    Write-Output "Failed during formal verification: $($_.Exception.Message)"
}

# 6. Run Miri memory safety checks (if profile allows)
Write-Output "`n[6/6] Running Miri memory safety checks..."
if ($Profile -ge "high") {
    Write-Output "  Running Miri..."
    $cargoMiri = & cargo test --test miri 2>&1
    $miriExitCode = $LASTEXITCODE
    
    $allResults += [pscustomobject]@{
        Name = "Miri"
        ExitCode = $miriExitCode
        Passed = $miriExitCode -eq 0
        Details = "Memory safety check with Miri"
    }
    
    if ($miriExitCode -ne 0) {
        Write-Warning "Miri found memory safety issues"
    }
} else {
    Write-Output "  Skipping Miri (profile: $Profile - requires 'high' risk level)"
}

# Generate summary report
Write-Output "`n=== Verification Summary ==="

$passedCount = ($allResults | Where-Object { $_.Passed }).Count
$totalCount = $allResults.Count

$summary = [pscustomobject]@{
    TotalChecks = $totalCount
    PassedChecks = $passedCount
    FailedChecks = $totalCount - $passedCount
    OverallPassed = $passedCount -eq $totalCount
    Results = $allResults
}

Write-Output ("Total checks: $totalCount")
Write-Output ("Passed: $passedCount")
Write-Output ("Failed: $($totalCount - $passedCount)")
Write-Output ("Overall: $($if ($passedCount -eq $totalCount) { 'PASS' } else { 'FAIL' })")

# Save report if output path specified
if (-not [string]::IsNullOrEmpty($OutputPath)) {
    $reportJson = $summary | ConvertTo-Json -Depth 4
    $reportDir = Split-Path $OutputPath
    if (-not (Test-Path $reportDir)) {
        New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
    }
    Set-Content -Path $OutputPath -Value $reportJson
    Write-Output "Report saved to $OutputPath"
}

# Determine exit code
if ($FailOnUnverified -and ($passedCount -ne $totalCount)) {
    Write-Output "`nVerification failed: not all checks passed. Use -FailOnUnverified \$false to allow partial passes."
    exit 1
} else {
    Write-Output "`nVerification completed."
    exit 0
}