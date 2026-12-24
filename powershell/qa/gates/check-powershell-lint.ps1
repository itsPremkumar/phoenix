# PSScriptAnalyzer static analysis gate for PowerShell scripts.
#
# Blocking for new/high-severity violations; existing violations are tracked in a
# dated ratchet baseline (config/psscriptanalyzer-baseline.json). A finding is
# "new" when its (file, rule) pair is not baselined or when the count for that
# pair exceeds the baselined count. Counts may only go down (remove entries or
# reduce counts when violations are fixed).
#
# Fail closed: missing/unparseable settings or baseline, missing PSScriptAnalyzer
# module (and failed pinned install), or zero matched files exits 1.
# Nothing is silently skipped.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-powershell-lint.ps1
#
# Exit codes: 0 = no new violations; 1 = new violations or any failure.
param(
    [string]$Root,
    [string]$ScanPath,
    [string]$SettingsPath,
    [string]$BaselinePath
)

$ErrorActionPreference = 'Stop'

if (-not $Root) {
    $Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
}
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $ScanPath) { $ScanPath = Join-Path $Root 'powershell' }
if (-not $SettingsPath) { $SettingsPath = Join-Path $Root 'config/psscriptanalyzer-settings.psd1' }
if (-not $BaselinePath) { $BaselinePath = Join-Path $Root 'config/psscriptanalyzer-baseline.json' }

$failures = @()

function Add-Failure([string]$message) {
    $script:failures += $message
    Write-Host "  FAIL  $message"
}

function Get-RelativePath([string]$full) {
    $normalized = $full.Replace('\', '/')
    $rootNormalized = $Root.Replace('\', '/').TrimEnd('/')
    if ($normalized.StartsWith($rootNormalized + '/', [System.StringComparison]::OrdinalIgnoreCase)) {
        return $normalized.Substring($rootNormalized.Length + 1)
    }
    return $normalized.TrimStart('/')
}

# ------------------------------------------------------------------ version pin
$pinnedVersion = $null
$versionsPath = Join-Path $Root 'config/versions.json'
if (-not (Test-Path -LiteralPath $versionsPath -PathType Leaf)) {
    Add-Failure "missing version pin file: $(Get-RelativePath $versionsPath)"
}
else {
    try {
        $versions = Get-Content -LiteralPath $versionsPath -Raw | ConvertFrom-Json
        $pinnedVersion = [string]$versions.psscriptanalyzer
        if ([string]::IsNullOrWhiteSpace($pinnedVersion)) {
            Add-Failure "config/versions.json is missing the 'psscriptanalyzer' version pin"
            $pinnedVersion = $null
        }
        else {
            Write-Host "PSScriptAnalyzer version pin: $pinnedVersion (config/versions.json)"
        }
    }
    catch {
        Add-Failure "cannot read config/versions.json: $($_.Exception.Message)"
    }
}

# ------------------------------------------------------------------ settings
$resolvedSettings = $null
if (-not (Test-Path -LiteralPath $SettingsPath -PathType Leaf)) {
    Add-Failure "missing settings file: $(Get-RelativePath $SettingsPath)"
}
else {
    try {
        $resolvedSettings = $SettingsPath
        # Validate the settings file is parseable by evaluating it in a scoped way.
        $null = Import-PowerShellDataFile -LiteralPath $SettingsPath
        Write-Host "Settings: $(Get-RelativePath $SettingsPath)"
    }
    catch {
        Add-Failure "settings file is unparseable: $(Get-RelativePath $SettingsPath): $($_.Exception.Message)"
        $resolvedSettings = $null
    }
}

# ------------------------------------------------------------------ baseline
$baselineByFile = @{}
$baselineReady = $false
if (-not (Test-Path -LiteralPath $BaselinePath -PathType Leaf)) {
    Add-Failure "missing baseline file: $(Get-RelativePath $BaselinePath)"
}
else {
    try {
        $baselineDoc = Get-Content -LiteralPath $BaselinePath -Raw | ConvertFrom-Json
        if ($null -eq $baselineDoc.PSObject.Properties['entries']) {
            throw 'the document has no "entries" object'
        }
        foreach ($prop in $baselineDoc.entries.PSObject.Properties) {
            $fileKey = $prop.Name.ToLowerInvariant()
            $rules = @{}
            foreach ($ruleProp in $prop.Value.PSObject.Properties) {
                $rules[$ruleProp.Name] = [int]$ruleProp.Value
            }
            $baselineByFile[$fileKey] = $rules
        }
        $baselineReady = $true
        Write-Host "Baseline: $(Get-RelativePath $BaselinePath)"
    }
    catch {
        Add-Failure "baseline is unparseable: $(Get-RelativePath $BaselinePath): $($_.Exception.Message)"
    }
}

# ------------------------------------------------------------------ module
$moduleReady = $false
if ($pinnedVersion) {
    $available = @(Get-Module -ListAvailable -Name PSScriptAnalyzer | Where-Object { [string]$_.Version -eq $pinnedVersion })
    if ($available.Count -eq 0) {
        Write-Host "PSScriptAnalyzer $pinnedVersion not installed; attempting pinned install for current user..."
        try {
            # Ensure NuGet provider exists for Install-Module; Install-PackageProvider can be noisy but must not be masked.
            $nuget = @(Get-PackageProvider -Name NuGet -ListAvailable -ErrorAction Stop | Where-Object { $_.Version -ge [version]'2.8.5.201' })
            if ($nuget.Count -eq 0) {
                $null = Install-PackageProvider -Name NuGet -MinimumVersion 2.8.5.201 -Force -Scope CurrentUser -ErrorAction Stop
            }
            $gallery = Get-PSRepository -Name PSGallery -ErrorAction Stop
            if ($gallery.InstallationPolicy -ne 'Trusted') {
                Set-PSRepository -Name PSGallery -InstallationPolicy Trusted -ErrorAction Stop
            }
            Install-Module -Name PSScriptAnalyzer -RequiredVersion $pinnedVersion -Scope CurrentUser -Force -SkipPublisherCheck -ErrorAction Stop
        }
        catch {
            Add-Failure "PSScriptAnalyzer $pinnedVersion is not available and pinned install failed: $($_.Exception.Message)"
        }
        $available = @(Get-Module -ListAvailable -Name PSScriptAnalyzer | Where-Object { [string]$_.Version -eq $pinnedVersion })
    }

    if ($available.Count -gt 0) {
        try {
            Import-Module PSScriptAnalyzer -RequiredVersion $pinnedVersion -ErrorAction Stop
            $moduleReady = $true
            Write-Host "Module: PSScriptAnalyzer $pinnedVersion"
        }
        catch {
            Add-Failure "failed to import PSScriptAnalyzer ${pinnedVersion}: $($_.Exception.Message)"
        }
    }
    elseif (-not ($failures | Where-Object { $_ -match 'not available and pinned install failed' })) {
        Add-Failure "PSScriptAnalyzer $pinnedVersion is not installed"
    }
}

# ------------------------------------------------------------------ files
$files = @()
if (Test-Path -LiteralPath $ScanPath -PathType Container) {
    $files = @(Get-ChildItem -LiteralPath $ScanPath -Recurse -File -Filter '*.ps1' | Sort-Object FullName)
}
elseif (Test-Path -LiteralPath $ScanPath -PathType Leaf) {
    $files = @(Get-Item -LiteralPath $ScanPath)
}

if ($files.Count -eq 0) {
    Add-Failure "no *.ps1 files found under $(Get-RelativePath $ScanPath); a filter that matches nothing is a failure, never a pass"
}
else {
    Write-Host "Files: $($files.Count) *.ps1 under $(Get-RelativePath $ScanPath)"
}

# ------------------------------------------------------------------ analyze
$newViolations = @()
$totalFindings = 0
$baselinedFindings = 0

if ($moduleReady -and $resolvedSettings -and $baselineReady -and $files.Count -gt 0) {
    $usedBaselineKeys = @{}
    foreach ($file in $files) {
        $rel = Get-RelativePath $file.FullName
        $relKey = $rel.ToLowerInvariant()
        $findings = @(Invoke-ScriptAnalyzer -Path $file.FullName -Settings $resolvedSettings)
        if ($findings.Count -eq 0) { continue }

        $counts = @{}
        foreach ($f in $findings) {
            $rule = [string]$f.RuleName
            if (-not $counts.ContainsKey($rule)) { $counts[$rule] = 0 }
            $counts[$rule] = [int]$counts[$rule] + 1
        }

        $baselineRules = $null
        if ($baselineByFile.ContainsKey($relKey)) { $baselineRules = $baselineByFile[$relKey] }

        foreach ($rule in ($counts.Keys | Sort-Object)) {
            $count = [int]$counts[$rule]
            $totalFindings += $count
            $baselineCount = 0
            if ($baselineRules -and $baselineRules.ContainsKey($rule)) {
                $baselineCount = [int]$baselineRules[$rule]
                $usedBaselineKeys["$relKey|$rule"] = $true
            }

            if ($count -gt $baselineCount) {
                $newCount = $count - $baselineCount
                $matching = @($findings | Where-Object { [string]$_.RuleName -eq $rule })
                foreach ($m in $matching | Select-Object -First $newCount) {
                    $line = [int]$m.Line
                    $msg = [string]$m.Message
                    $newViolations += "${rel}:${line} [$rule] $msg"
                }
                if ($baselineCount -gt 0) {
                    $baselinedFindings += $baselineCount
                }
            }
            else {
                $baselinedFindings += $count
            }
        }
    }

    # Stale baseline entries (file/rule no longer present) are cleanup notes, not failures.
    foreach ($fileKey in $baselineByFile.Keys) {
        foreach ($rule in $baselineByFile[$fileKey].Keys) {
            $key = "$fileKey|$rule"
            if (-not $usedBaselineKeys.ContainsKey($key)) {
                Write-Host "  note  stale baseline entry (prune it): $fileKey [$rule]"
            }
        }
    }
}

# ------------------------------------------------------------------ summary
Write-Host ''
Write-Host "PSScriptAnalyzer: $($files.Count) file(s), $totalFindings finding(s), $($newViolations.Count) new, $baselinedFindings baselined"

if ($newViolations.Count -gt 0) {
    foreach ($v in $newViolations) { Write-Host "  NEW  $v" }
    Add-Failure "$($newViolations.Count) new PSScriptAnalyzer violation(s) (not in baseline)"
}

if ($failures.Count -gt 0) {
    Write-Host "PSScriptAnalyzer gate FAILED: $($failures.Count) failure(s)"
    exit 1
}

Write-Host 'PSScriptAnalyzer gate passed.'
exit 0
