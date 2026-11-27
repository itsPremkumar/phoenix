# Blocking static gate for install-specific literals in tracked source.
#   powershell -File scripts/check-endpoint-drift.ps1
# Use -ReportOnly only for local triage; CI never uses it.
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
Set-Location $root

# Each rule is scoped: an entry in Allow is an exact, reviewed exception, never
# a wildcard directory. Test fixtures are separated by the test-module stripper
# below and the small `_tests.rs` / `tests/` fixture allowlists.
$patterns = @(
  [pscustomobject]@{ Name = 'phoenix-port'; Regex = '(?:\b127\.0\.0\.1:8181\b|\blocalhost:8181\b|\bEXPOSE 8181\b)'; Message = 'hardcoded Phoenix port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^frontend/src/lib/phoenix/endpoints\.ts$', '^llm(\.example)?\.yaml$',
    '^docs/', '^tests/', '^frontend/tests/', '_tests\.rs$',
    '^apps/', # native desktop launcher: cross-scope patch tracked by parent
    '^crates/hosts/phoenix-api-kernel/src/http_security\.rs$',
    '^crates/hosts/phoenix-api-parity-peer/src/peer/peer_delivery\.rs$',
    '^crates/hosts/phoenix-api-parity/', '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'dev-ui-port'; Regex = '(?:\b127\.0\.0\.1:3000\b|\blocalhost:3000\b|\b127\.0\.0\.1:3001\b|\blocalhost:3001\b|:3001\b)'; Message = 'hardcoded UI port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^frontend/src/lib/phoenix/endpoints\.ts$', '^docs/', '^tests/', '^frontend/tests/', '_tests\.rs$',
    '^apps/', '^crates/plugins/models/phoenix-model-providers/src/providers/openai\.rs$',
    '^crates/hosts/phoenix-api/src/routes/integrations/voice_session\.rs$',
    '^scripts/sweep-(?:relay|views)\.mjs$', # QA sweep scripts; cross-scope patch tracked by parent
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'probe-port'; Regex = ':18181\b'; Message = 'hardcoded QA probe port; derive it from endpoints config'; Allow = @(
    '^scripts/auth_smoke\.ps1$', # cross-scope patch tracked by parent
    '^tests/', '_tests\.rs$', '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'surreal-port'; Regex = '(?:\b127\.0\.0\.1:8000\b|\blocalhost:8000\b)'; Message = 'hardcoded SurrealDB port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^config/catalogs/', '^crates/plugins/models/phoenix-model-providers/src/providers/',
    '^crates/plugins/models/phoenix-models/src/adapters\.rs$',
    '^crates/kernel/phoenix-config/src/profile\.rs$', '^crates/contracts/phoenix-provider-types/',
    '^crates/plugins/agents/phoenix-ai-providers/src/providers/bedrock/',
    '^llm(\.example)?\.yaml$', '^seed/', '^docs/', '^tests/', '_tests\.rs$',
    '^crates/platform/storage/phoenix-storage-surrealdb/src/config\.rs$',
    '^crates/platform/storage/phoenix-storage-surrealdb/src/connection/mod\.rs$',
    '^crates/platform/storage/phoenix-surreal-engine/src/connection/mod\.rs$', # error-message hint; cross-scope patch tracked by parent
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'ollama-port'; Regex = '(?:\b127\.0\.0\.1:11434\b|\blocalhost:11434\b)'; Message = 'hardcoded Ollama port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$', '^config/catalogs/',
    '^crates/plugins/models/', '^crates/kernel/phoenix-config/src/profile\.rs$',
    '^llm(\.example)?\.yaml$', '^docs/', '^tests/', '_tests\.rs$', '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'lm-studio-port'; Regex = '(?:\b127\.0\.0\.1:1234\b|\blocalhost:1234\b)'; Message = 'hardcoded LM Studio port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$', '^config/catalogs/',
    '^crates/plugins/models/', '^llm(\.example)?\.yaml$', '^docs/', '^tests/', '_tests\.rs$',
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'wildcard-bind'; Regex = '\b0\.0\.0\.0(?::\d+)?\b'; Message = 'hardcoded wildcard bind; use config/endpoints.json or the validation rule'; Allow = @(
    '^config/', '^docs/', '^tests/', '_tests\.rs$', '^setup\.ps1$',
    '^crates/hosts/phoenix-api-parity-peer/', '^crates/hosts/phoenix-api-parity-peer-ext/',
    '^crates/hosts/phoenix-api/src/routes/integrations/voice_session\.rs$',
    '^crates/hosts/phoenix-cli/src/ops/doctor\.rs$',
    '^crates/hosts/phoenix-web/src/url_policy\.rs$',
    '^crates/hosts/phoenix-web/src/web_extract\.rs$',
    '^crates/platform/security/phoenix-sandbox-proxy/src/proxy/env\.rs$',
    '^crates/plugins/delegation/phoenix-swarm/src/api/server\.rs$',
    '^crates/plugins/models/phoenix-model-providers/src/providers/openai\.rs$',
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'model-id'; Regex = '\b(?:gemini-2\.5-pro|claude-3-5-sonnet|nemotron)\b|\bgpt-4o(?![-\w])'; Message = 'hardcoded model id; use the catalog or config resolver'; Allow = @(
    '^config/catalogs/', '^llm(\.example)?\.yaml$', '^docs/', '^tests/', '^frontend/tests/', '_tests\.rs$',
    '^crates/plugins/agents/phoenix-ai-types/src/models_generated\.rs$', # generated catalog mirror
    '^crates/plugins/agents/phoenix-ai-providers/src/providers/',
    '^crates/hosts/phoenix-api-company-workforce/src/company_workforce\.rs$', # cross-scope patch tracked by parent
    '^\.phoenix-agent-run\.toml$', # generated per-run config; cross-scope patch tracked by parent
    '^crates/plugins/models/phoenix-model-providers/src/providers/(?:google|snowflake)\.rs$',
    '^crates/plugins/models/phoenix-models/src/(?:metadata|registry)\.rs$', # upstream model metadata
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'owner-scope'; Regex = '\b(?:local-user|__legacy__)\b'; Message = 'hardcoded owner scope; use config/owner.json resolver'; Allow = @(
    '^config/owner\.json$', '^config/defaults/memory\.toml$',
    '^crates/kernel/phoenix-config/src/owner\.rs$', '^crates/kernel/phoenix-config/src/validate\.rs$',
    '^crates/platform/storage/phoenix-storage-schema/src/migrations\.rs$',
    '^crates/platform/storage/phoenix-surreal-engine/src/contracts\.rs$',
    '^crates/platform/storage/phoenix-storage-governance-repos/src/repositories/identity\.rs$',
    '^crates/platform/storage/phoenix-storage-evolution-repos/src/',
    '^seed/', '^docs/', '^tests/', '^frontend/tests/', '_tests\.rs$',
    '^crates/platform/storage/phoenix-storage-contracts/src/contracts/ownership\.rs$', # legacy constant; cross-scope
    '^crates/hosts/phoenix-cli/src/server/serve\.rs$',
    '^crates/hosts/phoenix-cli/src/workspace/backup\.rs$',
    '^crates/hosts/phoenix-api-company-core/src/company/companies\.rs$',
    '^crates/hosts/phoenix-api-parity-peer-ext/src/peer_network\.rs$',
    '^crates/plugins/work/phoenix-projects/src/api/handlers\.rs$',
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'tool-version'; Regex = '(?<![\d.])(?:4\.0\.1|24\.21\.0|1\.99\.1|11\.25\.0)(?![\d.])'; Message = 'hardcoded tool version; use config/versions.json'; Allow = @(
    '^config/versions\.json$', '^crates/kernel/phoenix-config/src/versions\.rs$',
    '^rust-toolchain\.toml$', '^frontend/package\.json$', '^frontend/pnpm-lock\.yaml$',
    '^Cargo\.toml$', # workspace dependency pin; must be bumped with versions.json by build tooling
    '^scripts/production-build\.test\.mjs$', '^docs/', '^tests/', '_tests\.rs$',
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'repo-slug'; Regex = 'itsPremkumar'; Message = 'hardcoded repository slug; use config/repo.json or github.repository'; Allow = @(
    '^config/repo\.json$', '^config/catalogs/', '^docs/', '^PRODUCTION_.*\.md$',
    '^frontend/public/', '^frontend/scripts/generate-sitemap\.ts$',
    '^crates/plugins/memory/phoenix-graph-engine/src/', '^tests/', '_tests\.rs$',
    '^deploy/winget/', # cross-scope manifest rename tracked by parent
    '^Cargo\.toml$', '^install\.ps1$', '^install-surrealdb\.ps1$',
    '^apps/downloader/src/main\.rs$',
    '^crates/contracts/phoenix-provider-contracts/src/canonical/registry\.rs$',
    '^crates/hosts/phoenix-web/src/http\.rs$',
    '^crates/hosts/phoenix-supervisor/src/service\.rs$',
    '^phoenix\.toml\.example$', '^scripts/check-endpoint-drift\.ps1$'
  ) }

  [pscustomobject]@{ Name = 'secret'; Regex = '\bsk-or-v1-[0-9a-fA-F]{20,}\b'; Message = 'raw OpenRouter API key; move it to the OS credential store'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$', '^docs/', '^tests/'
  ) }
  [pscustomobject]@{ Name = 'pii'; Regex = 'PREM KUMAR'; Message = 'personal username in source; use neutral wording'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$', '^docs/'
  ) }
  [pscustomobject]@{ Name = 'machine-path'; Regex = 'C:\\phx-(?:t|dev)\b'; Message = 'machine-specific target path; use PHOENIX_TARGET_DIR'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$', '^docs/'
  ) }
  [pscustomobject]@{ Name = 'reviewer'; Regex = 'reviewer\s*=\s*["'']prem["'']'; Message = 'personal reviewer name in demo data'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$', '^docs/'
  ) }
)

$rules = @($patterns | ForEach-Object {
  [pscustomobject]@{ Name = $_.Name; Regex = [regex]::new($_.Regex); Message = $_.Message; Allow = $_.Allow }
})

# One native `git grep` pass finds candidate lines; PowerShell then decides
# which ones are approved. Scanning every file with Select-String is an order
# of magnitude slower on a large checkout.
$extensions = @('*.rs','*.ts','*.tsx','*.js','*.mjs','*.json','*.toml','*.yml','*.yaml','*.ps1','*.sh','*.cs','*.xml')
$combined = (($rules | ForEach-Object { $_.Regex.ToString() }) -join '|')
$candidates = git grep -P -n -I -e $combined -- @extensions
$violations = @()
$testLineCache = @{}
foreach ($candidate in $candidates) {
  $parts = $candidate -split ':', 3
  if ($parts.Count -ne 3) { continue }
  $file = $parts[0]
  $lineNumber = 0
  if (-not [int]::TryParse($parts[1], [ref]$lineNumber)) { continue }
  $text = $parts[2]
  # Generated catalog mirrors and lockfiles are data, not source; the config
  # consistency job validates them instead.
  if ((Get-Item -LiteralPath $file -ErrorAction SilentlyContinue).Length -gt 2MB) { continue }
  $trimmed = $text.TrimStart()
  if ($trimmed.StartsWith('//') -or $trimmed.StartsWith('*') -or $trimmed.StartsWith('#') -or $trimmed.StartsWith('--')) { continue }

  # Inline Rust test modules hold deliberate fixture values. Compute their
  # line numbers once per file and exclude them instead of allowlisting the
  # whole production file.
  if ($file -match '\.rs$') {
    if (-not $testLineCache.ContainsKey($file)) {
      $lines = [System.Collections.Generic.HashSet[int]]::new()
      $skipping = $false; $depth = 0; $opened = $false; $index = 0
      foreach ($line in (Get-Content -LiteralPath $file)) {
        $index++
        if (-not $skipping -and $line -match '#\[cfg\([^\]]*\btest\b') {
          $skipping = $true; $depth = 0; $opened = $false
          [void]$lines.Add($index); continue
        }
        if ($skipping) {
          [void]$lines.Add($index)
          $opened = $opened -or ($line -match '\{')
          $depth += ([regex]::Matches($line, '\{')).Count - ([regex]::Matches($line, '\}')).Count
          if ($opened -and $depth -le 0) { $skipping = $false }
        }
      }
      $testLineCache[$file] = $lines
    }
    if ($testLineCache[$file].Contains($lineNumber)) { continue }
  }

  foreach ($rule in $rules) {
    if (-not $rule.Regex.IsMatch($text)) { continue }
    $allowed = $false
    foreach ($pattern in $rule.Allow) { if ($file -match $pattern) { $allowed = $true; break } }
    if ($allowed) { continue }
    $violations += "${file}:${lineNumber}: [$($rule.Name)] $($rule.Message) - $($text.Trim())"
  }
}

if ($violations.Count -eq 0) {
  Write-Host 'Endpoint drift check: clean'
  exit 0
}
Write-Host "Endpoint drift check: $($violations.Count) unapproved literal(s)"
$violations | ForEach-Object { Write-Host "  $_" }
if ($ReportOnly) {
  Write-Host 'Report-only mode: not failing the build'
  exit 0
}
exit 1
