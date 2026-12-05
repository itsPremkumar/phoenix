# Shared TOML helpers. Dot-source only; defining functions has no side effects.
# Moved verbatim from setup.ps1 (Get-TomlString / Get-TomlStringArray).

# Reads one scalar out of a TOML table. Deliberately small: it understands
# exactly the shapes setup.ps1 needs and never guesses.
function Get-TomlString {
    param([string]$Path, [string]$Section, [string]$Key, [string]$Default = '')
    if (-not (Test-Path -LiteralPath $Path)) { return $Default }
    $inSection = $false
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if ($trimmed -match '^\[.+\]$') {
            $inSection = ($trimmed -eq "[$Section]")
            continue
        }
        if (-not $inSection) { continue }
        if ($trimmed -match "^$([regex]::Escape($Key))\s*=\s*(.+)$") {
            return $Matches[1].Trim().Trim('"').Trim("'")
        }
    }
    return $Default
}

# Reads a single-line array of strings out of a TOML table.
function Get-TomlStringArray {
    param([string]$Path, [string]$Section, [string]$Key)
    $result = @()
    if (-not (Test-Path -LiteralPath $Path)) { return $result }
    $inSection = $false
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if ($trimmed -match '^\[.+\]$') {
            $inSection = ($trimmed -eq "[$Section]")
            continue
        }
        if (-not $inSection) { continue }
        if ($trimmed -match "^$([regex]::Escape($Key))\s*=\s*\[(.*)\]\s*$") {
            $inner = $Matches[1]
            foreach ($item in ($inner -split ',')) {
                $clean = $item.Trim().Trim('"').Trim("'")
                if ($clean) { $result += $clean }
            }
        }
    }
    return $result
}
