# Shared repository-slug resolution. Dot-source only; defining the function
# has no side effects. Merged from install.ps1 and install-surrealdb.ps1.
#
# The slug is never embedded in executable code. It comes from the operator's
# PHOENIX_REPO_SLUG override or the checked-in config/repo.json; fail closed
# instead of silently downloading a fork's assets from the upstream repository.
#
# Candidate order is preserved exactly per caller:
#   1. $PWD/config/repo.json
#   2. <script root>/config/repo.json
#   3. <script root>/../config/repo.json
#   4. any -ExtraCandidates, in order (install-surrealdb.ps1 passes its extra
#      <script root>/../../config/repo.json candidate there; install.ps1
#      passes none, so its list is unchanged).
#
# -ScriptRoot is the caller's own $PSScriptRoot, passed explicitly: inside a
# function defined in this shared file $PSScriptRoot is powershell/shared,
# not the caller script's directory, so using it directly would silently
# change candidates 2-4. When -ScriptRoot is omitted (e.g. dot-sourced
# directly from a checkout), the repo root is derived as two levels above
# this shared file, which yields the same candidates for a checkout layout.
# -UnknownSlugMessage likewise preserves each caller's throw text; the
# default is install.ps1's wording.

function Resolve-PhoenixRepoSlug {
    param(
        [string]$ScriptRoot = '',
        [string[]]$ExtraCandidates = @(),
        [string]$UnknownSlugMessage = 'Phoenix repository slug is unknown. Set PHOENIX_REPO_SLUG to owner/repo (e.g. your fork), or run the installer from a Phoenix checkout.'
    )
    $override = $env:PHOENIX_REPO_SLUG
    if (-not [string]::IsNullOrWhiteSpace($override)) { return $override.Trim() }
    if (-not $ScriptRoot -and $PSScriptRoot) {
        $ScriptRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
    }
    $candidates = @((Join-Path $PWD 'config/repo.json'))
    if ($ScriptRoot) {
        $candidates += (Join-Path $ScriptRoot 'config/repo.json')
        $candidates += (Join-Path $ScriptRoot '../config/repo.json')
    }
    if ($ExtraCandidates) { $candidates += $ExtraCandidates }
    foreach ($candidate in $candidates) {
        if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
        try {
            $metadata = Get-Content -Raw -LiteralPath $candidate | ConvertFrom-Json
            if ($metadata -and -not [string]::IsNullOrWhiteSpace($metadata.slug)) {
                return $metadata.slug.Trim()
            }
        } catch {
            Write-Warning "Could not read the repository slug from $candidate : $_"
        }
    }
    throw $UnknownSlugMessage
}
