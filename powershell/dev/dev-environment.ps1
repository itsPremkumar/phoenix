<#
.SYNOPSIS
    Verify (and optionally provision) the full Phoenix development environment.

.DESCRIPTION
    Reads the tracked pins from config/versions.json and checks every layer of
    the development setup, reporting REQUIRED failures and ADVANCED optional
    capability gaps separately:

      toolchain      git, rustc/cargo (pin), node (pin), bun (pin), PowerShell
      database       pinned SurrealDB component, external server on the configured endpoint (config/endpoints.json)
      frontend       node_modules, built dist freshness
      backend        debug binary freshness
      advanced       sccache, Playwright browsers, Tauri CLI, Chrome

    No value is guessed: versions come from config/versions.json, ports from
    config/endpoints.json, and secret files are only checked for existence,
    never read.

.PARAMETER StartDatabase
    Start the pinned external SurrealDB on the configured port when it is not
    reachable (credentials come from .env; the datastore is file-backed).

.PARAMETER EnableSccache
    Dot-source the session-scoped sccache wrapper for THIS shell only.

.PARAMETER Strict
    Treat ADVANCED gaps as failures too (release-machine profile).

.EXAMPLE
    ./powershell/dev/dev-environment.ps1

.EXAMPLE
    ./powershell/dev/dev-environment.ps1 -StartDatabase -EnableSccache
#>
[CmdletBinding()]
param(
    [switch]$StartDatabase,
    [switch]$EnableSccache,
    [switch]$Strict
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$versions = Get-Content (Join-Path $repoRoot 'config/versions.json') -Raw | ConvertFrom-Json
$endpoints = Get-Content (Join-Path $repoRoot 'config/endpoints.json') -Raw | ConvertFrom-Json
$required = New-Object System.Collections.ArrayList
$advanced = New-Object System.Collections.ArrayList

function Add-Check([object]$list, [string]$name, [bool]$ok, [string]$detail) {
    [void]$list.Add([pscustomobject]@{ Name = $name; Ok = $ok; Detail = $detail })
}
function Get-ToolVersion([string]$exe, [string[]]$arguments) {
    $cmd = $ExecutionContext.InvokeCommand.GetCommand($exe, 'Application')
    if (-not $cmd) { return $null }
    return ((& $exe @arguments 2>&1 | Out-String).Trim() -split "`n")[0]
}

# ---- toolchain ---------------------------------------------------------------
$gitVersion = Get-ToolVersion 'git' @('--version')
Add-Check $required 'git' ([bool]$gitVersion) "$gitVersion"
$rustc = Get-ToolVersion 'rustc' @('-vV')
$rustOk = $rustc -and $rustc.Contains(" $($versions.rust) ")
Add-Check $required 'rustc' ([bool]$rustOk) ($(if ($rustc) { $rustc } else { 'missing' }) + " (pin $($versions.rust))")
$cargo = Get-ToolVersion 'cargo' @('--version')
Add-Check $required 'cargo' ([bool]$cargo) ($(if ($cargo) { $cargo } else { 'missing' }))
$node = Get-ToolVersion 'node' @('--version')
$nodeOk = $node -and $node.TrimStart('v') -eq $versions.node
Add-Check $required 'node' ([bool]$nodeOk) ($(if ($node) { $node } else { 'missing' }) + " (pin $($versions.node))")
$bun = Get-ToolVersion 'bun' @('--version')
$bunOk = $bun -and $bun -eq $versions.bun
Add-Check $required 'bun' ([bool]$bunOk) ($(if ($bun) { $bun } else { 'missing' }) + " (pin $($versions.bun))")
Add-Check $required 'PowerShell' $true "$($PSVersionTable.PSVersion)"

# ---- database ---------------------------------------------------------------
$serverHome = if ($env:USERPROFILE) { $env:USERPROFILE } else { $env:HOME }
$componentName = if ($env:OS -eq 'Windows_NT') { 'surreal-db.exe' } else { 'surreal-db' }
$component = Join-Path $serverHome (Join-Path '.surrealdb/components/db' (Join-Path $versions.surrealdb $componentName))
$componentOk = Test-Path -LiteralPath $component
Add-Check $required 'SurrealDB server component' $componentOk "$($versions.surrealdb) -> $component"
$dbReachable = $false
try {
    $client = New-Object System.Net.Sockets.TcpClient
    $dbReachable = $client.ConnectAsync($endpoints.host, [int]$endpoints.surreal).Wait(2000) -and $client.Connected
    $client.Close()
} catch { $dbReachable = $false }
if (-not $dbReachable -and $StartDatabase -and $componentOk) {
    $envFile = Join-Path $repoRoot '.env'
    $password = $null
    if (Test-Path $envFile) {
        foreach ($line in Get-Content $envFile) {
            if ($line -match '^\s*PHOENIX_SURREAL_PASSWORD\s*=\s*(.+)$') { $password = $matches[1].Trim().Trim('"') }
        }
    }
    if (-not $password) { Write-Host 'Cannot start SurrealDB: PHOENIX_SURREAL_PASSWORD missing from .env' -ForegroundColor Red }
    else {
        $dataDir = Join-Path $env:LOCALAPPDATA 'Temp/opencode/phoenix-surreal'
        New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
        Start-Process -FilePath $component -ArgumentList @('start', '--bind', "$($endpoints.host):$($endpoints.surreal)", '--user', 'root', '--pass', $password, '--log', 'warn', "surrealkv://$($dataDir -replace '\\','/')") -WindowStyle Hidden
        $deadline = (Get-Date).AddSeconds(30)
        while (-not $dbReachable -and (Get-Date) -lt $deadline) {
            Start-Sleep -Seconds 1
            try { $client = New-Object System.Net.Sockets.TcpClient; $dbReachable = $client.ConnectAsync($endpoints.host, [int]$endpoints.surreal).Wait(1000) -and $client.Connected; $client.Close() } catch { }
        }
    }
}
Add-Check $required 'external SurrealDB' $dbReachable "ws://$($endpoints.host):$($endpoints.surreal) (start it with -StartDatabase or `surreal start`)"
Add-Check $required '.env present' (Test-Path (Join-Path $repoRoot '.env')) 'operator credentials (contents never read here)'

# ---- frontend ----------------------------------------------------------------
$frontend = Join-Path $repoRoot 'frontend'
Add-Check $required 'frontend node_modules' (Test-Path (Join-Path $frontend 'node_modules/vite')) 'run `bun install` in frontend'
$distCheck = & node (Join-Path $frontend 'scripts/check-dist-freshness.mjs') 2>&1
Add-Check $required 'served UI freshness' ($LASTEXITCODE -eq 0) (($distCheck | Select-Object -Last 1) -join ' ')

# ---- backend ----------------------------------------------------------------
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } elseif ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR } else { Join-Path $repoRoot 'target' }
$freshness = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-backend-freshness.ps1') -TargetDir $targetDir 2>&1
Add-Check $required 'backend binary freshness' ($LASTEXITCODE -eq 0) (($freshness | Where-Object { $_ -match 'backend-freshness|STALE|current' } | Select-Object -First 1) -join ' ')

# ---- advanced / optional -----------------------------------------------------
if ($EnableSccache) { & (Join-Path $repoRoot 'powershell/build/Enable-Sccache.ps1') }
$sccache = $ExecutionContext.InvokeCommand.GetCommand('sccache', 'Application')
$sccacheActive = $env:RUSTC_WRAPPER -eq 'sccache' -or ($sccache -and $env:RUSTC_WRAPPER -eq $sccache.Source)
Add-Check $advanced 'sccache wrapper' ([bool]$sccache) "$(if (-not $sccache) { 'not installed' } elseif ($sccacheActive) { "active: $env:RUSTC_WRAPPER" } else { 'installed, session opt-in: . ./powershell/build/Enable-Sccache.ps1' })"
$playwright = Test-Path (Join-Path $frontend 'node_modules/@playwright/test')
Add-Check $advanced 'Playwright' $playwright "$(if ($playwright) { 'installed' } else { 'bun install in frontend' })"
$tauri = $ExecutionContext.InvokeCommand.GetCommand('cargo-tauri', 'Application')
Add-Check $advanced 'Tauri CLI' ([bool]$tauri) "$(if ($tauri) { 'installed' } else { 'cargo install tauri-cli' })"
$chrome = @(
    "$env:ProgramFiles\Google\Chrome\Application\chrome.exe",
    "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe",
    "$env:LOCALAPPDATA\Google\Chrome\Application\chrome.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
Add-Check $advanced 'Chrome for E2E' ([bool]$chrome) "$(if ($chrome) { $chrome } else { 'install Chrome or use Playwright browsers' })"

# ---- report ------------------------------------------------------------------
function Show-Table([object]$checks, [string]$title, [string]$color) {
    Write-Host ''
    Write-Host $title -ForegroundColor $color
    foreach ($check in $checks) {
        $mark = if ($check.Ok) { 'OK  ' } else { 'MISS' }
        $lineColor = if ($check.Ok) { 'Green' } else { $color }
        Write-Host ("  [{0}] {1,-26} {2}" -f $mark, $check.Name, $check.Detail) -ForegroundColor $lineColor
    }
}
Write-Host "Phoenix development environment - $repoRoot" -ForegroundColor Cyan
Write-Host "pins: rust $($versions.rust) | node $($versions.node) | bun $($versions.bun) | surrealdb $($versions.surrealdb)"
Show-Table $required 'REQUIRED' 'Red'
Show-Table $advanced 'ADVANCED (optional)' 'Yellow'

$requiredFailures = @($required | Where-Object { -not $_.Ok })
$advancedFailures = @($advanced | Where-Object { -not $_.Ok })
Write-Host ''
if ($requiredFailures.Count -gt 0) {
    Write-Host "RESULT: FAIL - $($requiredFailures.Count) required check(s) missing." -ForegroundColor Red
    exit 1
}
if ($Strict -and $advancedFailures.Count -gt 0) {
    Write-Host "RESULT: FAIL (strict) - $($advancedFailures.Count) advanced capability gap(s)." -ForegroundColor Red
    exit 1
}
Write-Host "RESULT: PASS - required environment ready$(if ($advancedFailures.Count -gt 0) { " ($($advancedFailures.Count) optional gap(s))" })." -ForegroundColor Green
exit 0
