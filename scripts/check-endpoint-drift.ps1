# Reports hardcoded topology ports in tracked files. Use -ReportOnly while
# migration is in progress; once clean, run without it (CI does this).
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
Set-Location $root

# Regexes for values that must come from config/endpoints.json, plus the
# credentials, personal identifiers and machine paths that must never appear in
# tracked source. Each entry carries the message shown for a violation.
$patterns = @(
  [pscustomobject]@{ Regex = '\b127\.0\.0\.1:8181\b'; Message = 'hardcoded Phoenix port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\blocalhost:8181\b'; Message = 'hardcoded Phoenix port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\bEXPOSE 8181\b'; Message = 'hardcoded Phoenix port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\b127\.0\.0\.1:3000\b'; Message = 'hardcoded dev UI port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\blocalhost:3000\b'; Message = 'hardcoded dev UI port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\b127\.0\.0\.1:8000\b'; Message = 'hardcoded SurrealDB port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\blocalhost:8000\b'; Message = 'hardcoded SurrealDB port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\b127\.0\.0\.1:11434\b'; Message = 'hardcoded Ollama port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\blocalhost:11434\b'; Message = 'hardcoded Ollama port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\b127\.0\.0\.1:1234\b'; Message = 'hardcoded LM Studio port; use config/endpoints.json' }
  [pscustomobject]@{ Regex = '\blocalhost:1234\b'; Message = 'hardcoded LM Studio port; use config/endpoints.json' }

  [pscustomobject]@{ Regex = '\bsk-or-v1-[0-9a-fA-F]{20,}\b'; Message = 'raw OpenRouter API key; move it to the OS credential store' }
  [pscustomobject]@{ Regex = 'PREM KUMAR'; Message = 'personal username in source; use neutral wording' }
  [pscustomobject]@{ Regex = 'C:\\phx-t\b'; Message = 'machine-specific target path C:\phx-t; use PHOENIX_TARGET_DIR' }
  [pscustomobject]@{ Regex = 'C:\\phx-dev\b'; Message = 'machine-specific target path C:\phx-dev; use PHOENIX_TARGET_DIR' }
  [pscustomobject]@{ Regex = 'reviewer\s*=\s*["\x27]prem["\x27]'; Message = 'personal reviewer name in demo data; use a neutral value' }
)

$regexes = @($patterns | ForEach-Object { $_.Regex })
$messageByRegex = @{}
foreach ($spec in $patterns) { $messageByRegex[$spec.Regex] = $spec.Message }

# Files that intentionally contain literals: the source of truth, fallbacks,
# the checker itself, documentation, and not-yet-migrated test/native surfaces.
$allow = @(
  # The source of truth, runtime fallbacks, this checker, and documentation.
  '^config/endpoints\.json$',
  '^crates/kernel/phoenix-config/src/ports\.rs$',
  '^frontend/src/lib/phoenix/endpoints\.ts$',
  '^scripts/check-endpoint-drift\.ps1$',
  '^docs/',

  # Catalog copies now live under config/catalogs/ (see entries below).
  # Provider defaults and URL-normalization test fixtures, not Phoenix topology.
  '^crates/plugins/models/phoenix-model-providers/src/providers/',
  # Ollama URL inside a test fixture helper, not a runtime endpoint.
  '^crates/plugins/models/phoenix-models/src/adapters\.rs$',
  '^crates/kernel/phoenix-config/src/profile\.rs$',
  '^crates/contracts/phoenix-provider-types/',
  # LM Studio's catalog API URL is published product data, not Phoenix topology.
  '^crates/contracts/phoenix-provider-contracts/src/canonical/data/provider_metadata\.json$',
  # Provider catalog defaults/descriptions/placeholders are product data, not topology.
  '^config/catalogs/providers/lmstudio\.json$',
  '^config/catalogs/providers/omlx\.json$',
  # Runtime copies of the embedded model catalog and provider profiles: the
  # Ollama/LM Studio/vLLM URLs are published product data, not Phoenix topology.
  # The 8000 match in profiles.toml is a vLLM endpoint, not SurrealDB.
  '^config/catalogs/models\.yaml$',
  '^config/catalogs/profiles\.toml$',
  '^crates/plugins/agents/phoenix-agent-ai/src/providers/bedrock/',
  # Bedrock test uses an arbitrary explicit endpoint, not a Phoenix port.
  '^crates/plugins/agents/phoenix-ai-providers/src/providers/bedrock/mod\.rs$',
  '^llm\.example\.yaml$',
  '^seed/scripts/',

  # Tests and fixtures assert known values; deriving them would make the test tautological.
  '^tests/',
  '^frontend/tests/',
  '_tests\.rs$',
  '^crates/hosts/phoenix-api/src/http_security\.rs$',
  '^crates/hosts/phoenix-api-kernel/src/http_security\.rs$',
  '^crates/hosts/phoenix-api/src/routes/parity/peer_delivery\.rs$',
  '^crates/hosts/phoenix-api/src/routes/integrations/voice_session\.rs$',
  '^crates/hosts/phoenix-api/src/routes/parity/surfaces\.rs$',
  '^crates/plugins/agents/phoenix-agent/src/selfheal/gaslighting\.rs$',
  '^crates/platform/security/phoenix-security/src/ssrf\.rs$',
  '^crates/platform/storage/phoenix-storage-surrealdb/src/config\.rs$',
  '^crates/hosts/phoenix-cli/src/ops/onboard\.rs$',
  '^crates/hosts/phoenix-cli/src/server/store\.rs$',
  '^crates/plugins/scheduling/phoenix-workflow/src/fleet_preflight\.rs$',
  # Peer URL assertions belong to another workstream's active migration; do not touch here.
  '^crates/hosts/phoenix-api-parity-peer/src/peer/peer_delivery\.rs$',

  # Surreal engine: it sits below phoenix-config (which depends on
  # phoenix-storage-surrealdb -> this crate), so it cannot call the shared
  # resolver without a dependency cycle. config.rs keeps a documented
  # last-resort fallback plus its expected-value test fixtures; the TOML
  # snippet in connection/mod.rs is an illustrative user hint, not a default.
  '^crates/platform/storage/phoenix-surreal-engine/src/config\.rs$',
  '^crates/platform/storage/phoenix-surreal-engine/src/connection/mod\.rs$',

  # Excluded-from-build and generated mirror code.
  '^crates/experimental/',
  '^crates/hosts/phoenix-api-parity/',

  # Native/static build surfaces and scripts are configured at build time, not runtime.
  '^frontend/src-tauri/',
  '^apps/',
  '^scripts/',
  '^setup\.ps1$', '^setup\.sh$', '^install\.ps1$', '^install\.sh$', '^install-surrealdb\.ps1$',
  '^seed/import\.ps1$',
  '^crates/platform/durable/phoenix-durable-plugin/src/plugin\.rs$',
  '^crates/hosts/phoenix-cli/assets/tray\.ps1$',
  '^crates/platform/storage/phoenix-storage-surrealdb/src/connection/mod\.rs$',
  '^crates/plugins/tools/phoenix-voice/src/lib\.rs$'
)

$files = git ls-files
$violations = @()
foreach ($file in $files) {
  $allowed = $false
  foreach ($pattern in $allow) { if ($file -match $pattern) { $allowed = $true; break } }
  if ($allowed) { continue }
  if (-not (Test-Path $file)) { continue }
  $extension = [System.IO.Path]::GetExtension($file)
  if ($extension -notin @('.rs','.ts','.tsx','.js','.mjs','.json','.toml','.yml','.yaml','.ps1','.sh','.cs','.xml')) { continue }
  $matches = Select-String -Path $file -Pattern $regexes -ErrorAction SilentlyContinue
  foreach ($match in $matches) {
    $message = $messageByRegex[$match.Pattern]
    $violations += "${file}:$($match.LineNumber): $message - $($match.Line.Trim())"
  }
}

if ($violations.Count -eq 0) {
  Write-Host 'Endpoint drift check: clean'
  exit 0
}
Write-Host "Endpoint drift check: $($violations.Count) hardcoded endpoint(s)"
$violations | ForEach-Object { Write-Host "  $_" }
if ($ReportOnly) {
  Write-Host 'Report-only mode: not failing the build'
  exit 0
}
exit 1
