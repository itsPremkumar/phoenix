# Shared .env helpers. Dot-source only; defining functions has no side effects.
# Moved verbatim from setup.ps1 (Get-DotEnvValue / Set-DotEnvValue /
# Expand-PhoenixVariables), including the BOM-safe write in Set-DotEnvValue.

# Reads one value out of a .env file. The process environment wins, exactly
# like Phoenix's own dotenv loader does.
# Expand ${VAR} placeholders (the form used by Phoenix secret references).
# Unset variables are left as-is so the caller reports a clear path error.
function Expand-PhoenixVariables {
    param([string]$Value)
    if (-not $Value) { return $Value }
    return [regex]::Replace($Value, '\$\{([^}]+)\}', {
        param($match)
        $name = $match.Groups[1].Value
        $found = [Environment]::GetEnvironmentVariable($name)
        if ($null -eq $found) { $match.Value } else { $found }
    })
}

function Get-DotEnvValue {
    param([string]$Name, [string]$Path)
    $fromProcess = [Environment]::GetEnvironmentVariable($Name)
    if ($fromProcess) { return $fromProcess }
    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if (-not $trimmed -or $trimmed.StartsWith('#')) { continue }
        if ($trimmed -notmatch "^$([regex]::Escape($Name))\s*=\s*(.*)$") { continue }
        $value = $Matches[1].Trim()
        if ($value.Length -ge 2 -and $value.StartsWith('"') -and $value.EndsWith('"')) {
            $value = $value.Substring(1, $value.Length - 2)
        }
        elseif ($value.Length -ge 2 -and $value.StartsWith("'") -and $value.EndsWith("'")) {
            $value = $value.Substring(1, $value.Length - 2)
        }
        return $value
    }
    return ''
}

# Writes one value into a .env file, replacing the key when it is already
# there and appending it otherwise.
#
# The file is written as UTF-8 without a byte order mark on purpose. Windows
# PowerShell 5.1's `Set-Content -Encoding utf8` adds a BOM, and Phoenix's .env
# parser does not strip one: the first key in the file would silently become
# an unknown name and its value would be lost.
function Set-DotEnvValue {
    param([string]$Name, [string]$Value, [string]$Path)
    $lines = @()
    if (Test-Path -LiteralPath $Path) { $lines = @(Get-Content -LiteralPath $Path) }
    $replaced = $false
    $updated = foreach ($line in $lines) {
        if ($line -match "^\s*$([regex]::Escape($Name))\s*=") {
            $replaced = $true
            "$Name=$Value"
        }
        else { $line }
    }
    if (-not $replaced) { $updated = @($updated) + "$Name=$Value" }
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $absolute = if ([System.IO.Path]::IsPathRooted($Path)) { $Path } else { Join-Path $RepoRoot $Path }
    [System.IO.File]::WriteAllLines($absolute, [string[]]$updated, $utf8NoBom)
}
