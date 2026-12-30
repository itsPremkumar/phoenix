# Shared plain-assertion helpers for isolated PowerShell test suites.

function Assert-PhoenixEqual {
    param($Actual, $Expected, [Parameter(Mandatory)][string]$Label)
    if ($Actual -ne $Expected) {
        throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'"
    }
    Write-Host "ok - $Label"
}

function Assert-PhoenixException {
    param(
        [Parameter(Mandatory)][scriptblock]$Block,
        [Parameter(Mandatory)][string]$Pattern,
        [Parameter(Mandatory)][string]$Label
    )
    $message = $null
    try {
        & $Block
    } catch {
        $message = $_.Exception.Message
    }
    if ($null -eq $message) {
        throw "ASSERT FAIL [$Label]: expected an error"
    }
    if ($message -notmatch $Pattern) {
        throw "ASSERT FAIL [$Label]: '$message' does not match '$Pattern'"
    }
    Write-Host "ok - $Label"
}

function Assert-True {
    param($Value, $Label)
    if (-not $Value) { throw "ASSERT FAIL [$Label]" }
    Write-Host "ok - $Label"
}

function Assert-False {
    param($Value, $Label)
    if ($Value) { throw "ASSERT FAIL [$Label]" }
    Write-Host "ok - $Label"
}
