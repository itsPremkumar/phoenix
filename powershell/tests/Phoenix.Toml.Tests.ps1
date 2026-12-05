# Plain-assertion tests for powershell/shared/Phoenix.Toml.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'powershell/shared/Phoenix.Toml.ps1')

function Assert-Equal($Actual, $Expected, $Label) {
    if ($Actual -ne $Expected) { throw "ASSERT FAIL [$Label]: expected '$Expected', got '$Actual'" }
    Write-Host "ok - $Label"
}

$path = Join-Path $env:TEMP ("phoenix-toml-test-" + [guid]::NewGuid().ToString('N') + ".toml")
try {
    $fixture = @'
# Phoenix TOML test fixture
pre_section_key = "not-in-a-section"

[database.surreal]
endpoint = "ws://example.invalid:9000"
username = 'root'
empty_value = ""

[security]
workspace_roots = ["/work/one", 'C:\work\two', "relative/three"]
'@
    [System.IO.File]::WriteAllText($path, $fixture, (New-Object System.Text.UTF8Encoding($false)))

    Assert-Equal (Get-TomlString -Path $path -Section 'database.surreal' -Key 'endpoint') 'ws://example.invalid:9000' "double-quoted scalar in section"
    Assert-Equal (Get-TomlString -Path $path -Section 'database.surreal' -Key 'username') 'root' "single-quoted scalar in section"
    Assert-Equal (Get-TomlString -Path $path -Section 'database.surreal' -Key 'empty_value' -Default 'fallback') '' "empty quoted scalar returns empty, not the default"
    Assert-Equal (Get-TomlString -Path $path -Section 'database.surreal' -Key 'missing' -Default 'fallback') 'fallback' "missing key returns the default"
    Assert-Equal (Get-TomlString -Path $path -Section 'security' -Key 'endpoint' -Default 'fallback') 'fallback' "key from another section is not returned"
    Assert-Equal (Get-TomlString -Path $path -Section 'database.surreal' -Key 'pre_section_key' -Default 'fallback') 'fallback' "key before any section is not returned"
    Assert-Equal (Get-TomlString -Path $path -Section 'database.surreal' -Key 'missing') '' "missing key without a default returns empty"
    Assert-Equal (Get-TomlString -Path ($path + '.missing') -Section 'database.surreal' -Key 'endpoint' -Default 'fallback') 'fallback' "missing file returns the default"

    $roots = @(Get-TomlStringArray -Path $path -Section 'security' -Key 'workspace_roots')
    Assert-Equal $roots.Count 3 "string array count"
    Assert-Equal ($roots -join ',') '/work/one,C:\work\two,relative/three' "string array items in order, quotes stripped"
    Assert-Equal (@(Get-TomlStringArray -Path $path -Section 'security' -Key 'missing')).Count 0 "missing array key returns empty"
    Assert-Equal (@(Get-TomlStringArray -Path ($path + '.missing') -Section 'security' -Key 'workspace_roots')).Count 0 "missing file returns empty array"
}
finally {
    Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
}

Write-Host 'Phoenix.Toml tests passed'
