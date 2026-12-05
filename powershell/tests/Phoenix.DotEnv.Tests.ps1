# Plain-assertion tests for powershell/shared/Phoenix.DotEnv.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/Phoenix.DotEnv.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}

$firstName = 'PHOENIX_TEST_DOTENV_FIRST'
$secondName = 'PHOENIX_TEST_DOTENV_SECOND'
$doubleName = 'PHOENIX_TEST_DOTENV_DOUBLE'
$singleName = 'PHOENIX_TEST_DOTENV_SINGLE'
$expandName = 'PHOENIX_TEST_DOTENV_EXPAND_SOURCE'
$unsetName = 'PHOENIX_TEST_DOTENV_EXPAND_UNSET'
$testNames = @($firstName, $secondName, $doubleName, $singleName, $expandName, $unsetName)
foreach ($name in $testNames) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }

$path = Join-Path $env:TEMP ("phoenix-dotenv-test-" + [guid]::NewGuid().ToString('N') + ".env")
try {
    # First write to a new file: round-trip, and the first key must not be
    # mangled by a UTF-8 BOM.
    Set-DotEnvValue -Name $firstName -Value 'first-value' -Path $path
    Assert-Equal (Get-DotEnvValue -Name $firstName -Path $path) 'first-value' "round-trip first key on a new file"
    $bytes = [System.IO.File]::ReadAllBytes($path)
    if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
        throw 'ASSERT FAIL [no BOM]: file starts with a UTF-8 byte order mark'
    }
    Write-Host 'ok - no BOM at start of file'
    $lines = @(Get-Content -LiteralPath $path)
    Assert-Equal $lines[0] "$firstName=first-value" "first key is the first line, unmangled"

    # Appending a second key, then replacing it in place.
    Set-DotEnvValue -Name $secondName -Value 'second-value' -Path $path
    Assert-Equal (Get-DotEnvValue -Name $secondName -Path $path) 'second-value' "appended second key round-trips"
    Assert-Equal (Get-DotEnvValue -Name $firstName -Path $path) 'first-value' "first key survives the append"
    Set-DotEnvValue -Name $secondName -Value 'second-updated' -Path $path
    Assert-Equal (Get-DotEnvValue -Name $secondName -Path $path) 'second-updated' "replaced key takes the new value"
    $lines = @(Get-Content -LiteralPath $path)
    $secondLines = @($lines | Where-Object { $_ -match "^$([regex]::Escape($secondName))=" })
    Assert-Equal $secondLines.Count 1 "replaced key is not duplicated"

    # Quoted values are unquoted on read.
    [System.IO.File]::AppendAllText($path, "$doubleName=`"double-quoted`"`n$singleName='single-quoted'`n")
    Assert-Equal (Get-DotEnvValue -Name $doubleName -Path $path) 'double-quoted' "double-quoted value is unquoted"
    Assert-Equal (Get-DotEnvValue -Name $singleName -Path $path) 'single-quoted' "single-quoted value is unquoted"

    # Missing keys and files read as empty.
    Assert-Equal (Get-DotEnvValue -Name 'PHOENIX_TEST_DOTENV_MISSING' -Path $path) '' "missing key returns empty"
    Assert-Equal (Get-DotEnvValue -Name $firstName -Path ($path + '.missing')) '' "missing file returns empty"

    # The process environment wins over the file, like the Phoenix loader.
    Set-Item "Env:$firstName" 'from-process'
    Assert-Equal (Get-DotEnvValue -Name $firstName -Path $path) 'from-process' "process environment wins over the file"
    Remove-Item "Env:$firstName" -ErrorAction SilentlyContinue

    # ${VAR} expansion: set variables expand, unset ones are left as-is.
    Set-Item "Env:$expandName" 'expanded-value'
    Assert-Equal (Expand-PhoenixVariables -Value ('${' + $expandName + '}/suffix')) 'expanded-value/suffix' "set variable expands"
    Assert-Equal (Expand-PhoenixVariables -Value ('${' + $unsetName + '}/suffix')) ('${' + $unsetName + '}/suffix') "unset variable is left as-is"
    Assert-Equal (Expand-PhoenixVariables -Value '') '' "empty value stays empty"
}
finally {
    Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    foreach ($name in $testNames) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
}

Write-Host 'Phoenix.DotEnv tests passed'
