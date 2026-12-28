# Shared TOML helpers. Dot-source only; defining functions has no side effects.

# Returns all scalar source values for one key in one table. Keeping the scan
# here lets scalar and string-array readers share the same section semantics.
function Get-TomlRawValue {
    param([string]$Path, [string]$Section, [string]$Key)
    $values = [System.Collections.Generic.List[string]]::new()
    if (-not (Test-Path -LiteralPath $Path)) { return $values.ToArray() }

    $inSection = $false
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if ($trimmed -match '^\[.+\]$') {
            $inSection = ($trimmed -eq "[$Section]")
            continue
        }
        if (-not $inSection) { continue }
        if ($trimmed -match "^$([regex]::Escape($Key))\s*=\s*(.+)$") {
            $values.Add($Matches[1].Trim())
        }
    }
    return $values.ToArray()
}

# Reads one scalar out of a TOML table. Deliberately small: it understands
# exactly the shapes setup.ps1 needs and never guesses.
function Get-TomlString {
    param([string]$Path, [string]$Section, [string]$Key, [string]$Default = '')
    $values = @(Get-TomlRawValue -Path $Path -Section $Section -Key $Key)
    if ($values.Count -eq 0) { return $Default }
    return $values[0].Trim('"').Trim("'")
}

# Reads a single-line array of strings out of a TOML table.
function Get-TomlStringArray {
    param([string]$Path, [string]$Section, [string]$Key)
    $result = @()
    foreach ($value in @(Get-TomlRawValue -Path $Path -Section $Section -Key $Key)) {
        if ($value -match '^\[(.*)\]\s*$') {
            $inner = $Matches[1]
            foreach ($item in ($inner -split ',')) {
                $clean = $item.Trim().Trim('"').Trim("'")
                if ($clean) { $result += $clean }
            }
        }
    }
    return $result
}
