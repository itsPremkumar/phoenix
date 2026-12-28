# Plain-assertion tests for powershell/shared/Phoenix.DotEnv.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'Phoenix.TestSupport.ps1')
. (Join-Path $root 'powershell/shared/Phoenix.DotEnv.ps1')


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
    Assert-PhoenixEqual (Get-DotEnvValue -Name $firstName -Path $path) 'first-value' "round-trip first key on a new file"
    $bytes = [System.IO.File]::ReadAllBytes($path)
    if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
        throw 'ASSERT FAIL [no BOM]: file starts with a UTF-8 byte order mark'
    }
    Write-Host 'ok - no BOM at start of file'
    $lines = @(Get-Content -LiteralPath $path)
    Assert-PhoenixEqual $lines[0] "$firstName=first-value" "first key is the first line, unmangled"

    # Appending a second key, then replacing it in place.
    Set-DotEnvValue -Name $secondName -Value 'second-value' -Path $path
    Assert-PhoenixEqual (Get-DotEnvValue -Name $secondName -Path $path) 'second-value' "appended second key round-trips"
    Assert-PhoenixEqual (Get-DotEnvValue -Name $firstName -Path $path) 'first-value' "first key survives the append"
    Set-DotEnvValue -Name $secondName -Value 'second-updated' -Path $path
    Assert-PhoenixEqual (Get-DotEnvValue -Name $secondName -Path $path) 'second-updated' "replaced key takes the new value"
    $lines = @(Get-Content -LiteralPath $path)
    $secondLines = @($lines | Where-Object { $_ -match "^$([regex]::Escape($secondName))=" })
    Assert-PhoenixEqual $secondLines.Count 1 "replaced key is not duplicated"

    # Quoted values are unquoted on read.
    [System.IO.File]::AppendAllText($path, "$doubleName=`"double-quoted`"`n$singleName='single-quoted'`n")
    Assert-PhoenixEqual (Get-DotEnvValue -Name $doubleName -Path $path) 'double-quoted' "double-quoted value is unquoted"
    Assert-PhoenixEqual (Get-DotEnvValue -Name $singleName -Path $path) 'single-quoted' "single-quoted value is unquoted"

    # Missing keys and files read as empty.
    Assert-PhoenixEqual (Get-DotEnvValue -Name 'PHOENIX_TEST_DOTENV_MISSING' -Path $path) '' "missing key returns empty"
    Assert-PhoenixEqual (Get-DotEnvValue -Name $firstName -Path ($path + '.missing')) '' "missing file returns empty"

    # The process environment wins over the file, like the Phoenix loader.
    Set-Item "Env:$firstName" 'from-process'
    Assert-PhoenixEqual (Get-DotEnvValue -Name $firstName -Path $path) 'from-process' "process environment wins over the file"
    Remove-Item "Env:$firstName" -ErrorAction SilentlyContinue

    # ${VAR} expansion: set variables expand, unset ones are left as-is.
    Set-Item "Env:$expandName" 'expanded-value'
    Assert-PhoenixEqual (Expand-PhoenixVariables -Value ('${' + $expandName + '}/suffix')) 'expanded-value/suffix' "set variable expands"
    Assert-PhoenixEqual (Expand-PhoenixVariables -Value ('${' + $unsetName + '}/suffix')) ('${' + $unsetName + '}/suffix') "unset variable is left as-is"
    Assert-PhoenixEqual (Expand-PhoenixVariables -Value '') '' "empty value stays empty"
}
finally {
    Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    foreach ($name in $testNames) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
}

Write-Host 'Phoenix.DotEnv tests passed'
