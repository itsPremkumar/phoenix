# Blocking static gate for install-specific literals in tracked source.
#   powershell -File scripts/check-endpoint-drift.ps1
# Use -ReportOnly only for local triage; CI never uses it.
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
Set-Location $root

# Read the pins from the documented source of truth instead of duplicating
# them in the checker: a versions.json edit must immediately change what the
# gate looks for, not silently retire the old rule.
$versionsFile = Join-Path $root 'config/versions.json'
if (-not (Test-Path -LiteralPath $versionsFile)) { throw "Missing $versionsFile" }
$versions = Get-Content -LiteralPath $versionsFile -Raw | ConvertFrom-Json
$versionPins = @($versions.node, $versions.rust, $versions.pnpm, $versions.surrealdb) |
  Where-Object { -not [string]::IsNullOrWhiteSpace([string]$_) } |
  Sort-Object -Unique
if ($versionPins.Count -lt 4) { throw 'config/versions.json must define node, rust, pnpm and surrealdb' }
$versionRegex = '(?<![\d.])(?:' + (($versionPins | ForEach-Object { [regex]::Escape([string]$_) }) -join '|') + ')(?![\d.])'

# HC-17: an entry in Allow is an exact, reviewed file — never a directory
# wildcard. A literal planted anywhere else (including a new file under a
# formerly allowlisted directory) now fails CI. The only directory-scoped
# entries are generated data (config/catalogs, generated per-run config),
# which the config-consistency job owns and validates independently.
# Inline `#[cfg(test)]` modules are stripped by line range below; standalone
# test fixtures are named explicitly rather than hidden by `^tests/`.
$patterns = @(
  [pscustomobject]@{ Name = 'phoenix-port'; Regex = '(?:\b127\.0\.0\.1:8181\b|\blocalhost:8181\b|\bEXPOSE 8181\b)'; Message = 'hardcoded Phoenix port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^frontend/src/lib/phoenix/endpoints\.ts$', '^llm(\.example)?\.yaml$',
    '^apps/desktop/src/PhoenixApp\.cs$', # cross-scope: native launcher still reads a fixed probe URL
    '^tests/cfg/crates/phoenix-api/src/routes/parity/peer_delivery_tests\.rs$', # test fixture
    '^tests/crates/phoenix-api/surreal_peers\.rs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'dev-ui-port'; Regex = '(?:\b127\.0\.0\.1:3000\b|\blocalhost:3000\b|\b127\.0\.0\.1:3001\b|\blocalhost:3001\b|:3001\b)'; Message = 'hardcoded UI port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^frontend/src/lib/phoenix/endpoints\.ts$',
    '^apps/desktop/src/PhoenixApp\.cs$', # cross-scope: native launcher
    '^frontend/tests/unit/phoenix/phoenix\.test\.mjs$', # test fixture
    '^scripts/sweep-(?:relay|views)\.mjs$', # cross-scope: QA sweep scripts still default to the dev UI
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'probe-port'; Regex = ':18181\b'; Message = 'hardcoded QA probe port; derive it from endpoints config'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'surreal-port'; Regex = '(?:\b127\.0\.0\.1:8000\b|\blocalhost:8000\b)'; Message = 'hardcoded SurrealDB port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^config/catalogs/profiles\.toml$', '^config/catalogs/providers/omlx\.json$', # generated catalog data
    '^llm(\.example)?\.yaml$',
    '^crates/platform/storage/phoenix-surreal-engine/src/connection/mod\.rs$', # cross-scope: operator-facing error hint
    '^tests/cfg/crates/phoenix-storage-surrealdb/src/config_tests\.rs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'ollama-port'; Regex = '(?:\b127\.0\.0\.1:11434\b|\blocalhost:11434\b)'; Message = 'hardcoded Ollama port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^config/catalogs/models\.yaml$', '^config/catalogs/profiles\.toml$', # generated catalog data
    '^llm(\.example)?\.yaml$',
    '^tests/cfg/crates/phoenix-api/src/routes/parity/surfaces_tests\.rs$', # test fixture
    '^tests/cfg/crates/phoenix-security/src/ssrf_tests\.rs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'lm-studio-port'; Regex = '(?:\b127\.0\.0\.1:1234\b|\blocalhost:1234\b)'; Message = 'hardcoded LM Studio port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^config/catalogs/canonical/provider_metadata\.json$', '^config/catalogs/profiles\.toml$',
    '^config/catalogs/providers/lmstudio\.json$', # generated catalog data
    '^llm(\.example)?\.yaml$',
    '^tests/cfg/crates/phoenix-api/src/routes/parity/surfaces_tests\.rs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'wildcard-bind'; Regex = '\b0\.0\.0\.0(?::\d+)?\b'; Message = 'hardcoded wildcard bind; use config/endpoints.json or the validation rule'; Allow = @(
    '^setup\.ps1$', '^crates/hosts/phoenix-api/src/routes/integrations/voice_session\.rs$',
    '^crates/hosts/phoenix-web/src/web_extract\.rs$',
    '^crates/plugins/models/phoenix-model-providers/src/providers/openai\.rs$',
    # cross-scope: the five files above compare against 0.0.0.0 to REJECT it,
    # not to bind; they are not Phoenix topology defaults.
    '^crates/hosts/phoenix-api-parity-peer-ext/src/peer_discovery\.rs$', # cross-scope: peer bind patch pending
    '^crates/hosts/phoenix-api-parity-peer-ext/src/peer_network\.rs$', # cross-scope: validation comparison
    '^tests/cfg/crates/phoenix-tools/src/url_policy_tests\.rs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'model-id'; Regex = '\b(?:gemini-2\.5-pro|claude-3-5-sonnet|nemotron)\b|\bgpt-4o(?![-\w])'; Message = 'hardcoded model id; use the catalog or config resolver'; Allow = @(
    '^config/catalogs/', # generated catalog data; config-consistency job is the owner
    '^llm(\.example)?\.yaml$', '^\.phoenix-agent-run\.toml$', # generated per-run config
    '^crates/plugins/agents/phoenix-ai-types/src/models_generated\.rs$', # generated catalog mirror
    '^crates/plugins/models/phoenix-model-providers/src/providers/(?:google|snowflake)\.rs$', # upstream defaults
    '^crates/plugins/models/phoenix-models/src/(?:metadata|registry)\.rs$', # upstream model metadata
    '^frontend/tests/unit/(?:bot-model-config|model-menu)\.test\.mjs$', # test fixtures
    '^tests/cfg/crates/phoenix-cli/src/usage_tests\.rs$',
    '^tests/cfg/crates/phoenix-core/src/cost_tests\.rs$',
    '^tests/cfg/crates/phoenix-models/src/(?:capture_tests|metadata_tests|registry_tests)\.rs$',
    '^tests/cfg/crates/phoenix-security/src/capture_tests\.rs$',
    '^tests/crates/phoenix-api/captures\.rs$',
    '^tests/integration/phoenix-models/fixtures/catalog\.v1\.json$', # generated fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'owner-scope'; Regex = '\b(?:local-user|__legacy__)\b'; Message = 'hardcoded owner scope; use config/owner.json resolver'; Allow = @(
    '^config/owner\.json$', '^config/defaults/memory\.toml$', # sources of truth
    '^crates/kernel/phoenix-config/src/owner\.rs$',
    '^crates/platform/storage/phoenix-storage-schema/src/migrations\.rs$', # built-in fallback defaults
    '^crates/platform/storage/phoenix-surreal-engine/src/contracts\.rs$', # cross-scope: fallback constant
    '^crates/platform/storage/phoenix-storage-contracts/src/contracts/ownership\.rs$', # cross-scope: legacy constant
    '^crates/platform/storage/phoenix-storage-governance-repos/src/repositories/identity\.rs$', # cross-scope repair query
    '^crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository\.rs$', # cross-scope
    '^crates/plugins/work/phoenix-projects/src/api/handlers\.rs$', # cross-scope owner patch pending
    '^seed/import\.ps1$', # cross-scope seed substitution source
    '^frontend/tests/unit/goals\.test\.mjs$', # test fixture
    '^tests/cfg/crates/phoenix-cli/src/backup_tests\.rs$',
    '^tests/crates/phoenix-api/(?:harness_experiences|surreal_agent_memory_routes|surreal_approvals|surreal_conversations|surreal_cron|surreal_evolution|surreal_peers|surreal_projects|surreal_queue|surreal_run_messages|surreal_scheduled_jobs|surreal_session_search|surreal_thread_run_inspection)\.rs$', # test fixtures
    '^tests/crates/phoenix-orchestrator/(?:surreal_agent_executor|surreal_task_scheduler)\.rs$', # test fixtures
    '^tests/crates/phoenix-storage-surrealdb/(?:backup|migration|task_repository)\.rs$', # test fixtures
    '^tests/integration/phoenix-storage-surrealdb/owner_scope\.rs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'tool-version'; Regex = $versionRegex; Message = 'hardcoded tool version; use config/versions.json'; Allow = @(
    '^config/versions\.json$', '^crates/kernel/phoenix-config/src/versions\.rs$',
    '^rust-toolchain\.toml$', '^frontend/package\.json$', '^frontend/pnpm-lock\.yaml$', # generated lockfile
    '^Cargo\.toml$', # workspace dependency pin; bumped with versions.json by build tooling
    '^scripts/production-build\.test\.mjs$', # test fixture
    '^scripts/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'repo-slug'; Regex = 'itsPremkumar'; Message = 'hardcoded repository slug; use config/repo.json or github.repository'; Allow = @(
    '^config/repo\.json$', # source of truth
    '^config/catalogs/providers/(?:aimlapi|eurouter|orcarouter|pleumrouter|vercel_ai_gateway)\.json$', # generated referer data
    '^frontend/scripts/generate-sitemap\.ts$', # generated sitemap
    '^crates/contracts/phoenix-provider-contracts/src/canonical/registry\.rs$', # cross-scope upstream URL
    '^crates/hosts/phoenix-web/src/http\.rs$', # cross-scope user-agent URL
    '^crates/hosts/phoenix-supervisor/src/service\.rs$', # cross-scope service metadata
    '^apps/downloader/src/main\.rs$', # cross-scope native downloader
    '^deploy/winget/itsPremkumar\.Phoenix\.yaml$', # cross-scope manifest rename pending
    '^frontend/public/browserconfig\.xml$', # cross-scope PWA asset
    '^Cargo\.toml$', '^tests/cfg/crates/phoenix-graphrag/src/(?:extract_tests|service_tests)\.rs$',
    '^tests/crates/phoenix-api/graph_routes\.rs$', # test fixtures
    '^scripts/check-endpoint-drift\.ps1$'
  ) }

  [pscustomobject]@{ Name = 'secret'; Regex = '\bsk-or-v1-[0-9a-fA-F]{20,}\b'; Message = 'raw OpenRouter API key; move it to the OS credential store'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$' # checker patterns only
  ) }
  [pscustomobject]@{ Name = 'pii'; Regex = 'PREM KUMAR'; Message = 'personal username in source; use neutral wording'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$' # checker patterns only
  ) }
  [pscustomobject]@{ Name = 'machine-path'; Regex = 'C:\\phx-(?:t|dev)\b'; Message = 'machine-specific target path; use PHOENIX_TARGET_DIR'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$' # checker patterns only
  ) }
  [pscustomobject]@{ Name = 'reviewer'; Regex = 'reviewer\s*=\s*["'']prem["'']'; Message = 'personal reviewer name in demo data'; Allow = @(
    '^scripts/check-endpoint-drift\.ps1$', '^scripts/verify-hardcodes\.ps1$' # checker patterns only
  ) }
)

$rules = @($patterns | ForEach-Object {
  [pscustomobject]@{ Name = $_.Name; Regex = [regex]::new($_.Regex); Message = $_.Message; Allow = $_.Allow }
})

# One native `git grep` pass finds candidate lines; PowerShell then decides
# which ones are approved. Scanning every file with Select-String is an order
# of magnitude slower on a large checkout.
$extensions = @('*.rs','*.ts','*.tsx','*.js','*.mjs','*.json','*.toml','*.yml','*.yaml','*.ps1','*.sh','*.py','*.cs','*.xml')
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
  # A large file is still scanned: skipping it meant any literal planted in a
  # >2 MB file was invisible to this gate. Only the inline-test line cache is
  # skipped for large files (see below), never the violation itself.
  $isLarge = ((Get-Item -LiteralPath $file -ErrorAction SilentlyContinue).Length -gt 2MB)
  $trimmed = $text.TrimStart()
  if ($trimmed.StartsWith('//') -or $trimmed.StartsWith('*') -or $trimmed.StartsWith('#') -or $trimmed.StartsWith('--')) { continue }

  # Inline Rust test modules hold deliberate fixture values. Compute their
  # line numbers once per file and exclude them instead of allowlisting the
  # whole production file.
  if ($file -match '\.rs$' -and -not $isLarge) {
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
    if ($testLineCache.ContainsKey($file) -and $testLineCache[$file].Contains($lineNumber)) { continue }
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
