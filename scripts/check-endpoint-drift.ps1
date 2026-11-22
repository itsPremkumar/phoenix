# Reports hardcoded topology ports in tracked files. Use -ReportOnly while
# migration is in progress; once clean, run without it (CI does this).
param([switch]$ReportOnly)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
Set-Location $root

# Regexes for ports that must come from config/endpoints.json.
$patterns = @(
  '\b127\.0\.0\.1:8181\b', '\blocalhost:8181\b', '\bEXPOSE 8181\b',
  '\b127\.0\.0\.1:3000\b', '\blocalhost:3000\b',
  '\b127\.0\.0\.1:8000\b', '\blocalhost:8000\b',
  '\b127\.0\.0\.1:11434\b', '\blocalhost:11434\b',
  '\b127\.0\.0\.1:1234\b', '\blocalhost:1234\b'
)

# Files that intentionally contain literals: the source of truth, fallbacks,
# the checker itself, documentation, and not-yet-migrated test/native surfaces.
$allow = @(
  # The source of truth, runtime fallbacks, this checker, and documentation.
  '^config/endpoints\.json$',
  '^crates/kernel/phoenix-config/src/ports\.rs$',
  '^frontend/src/lib/phoenix/endpoints\.ts$',
  '^scripts/check-endpoint-drift\.ps1$',
  '^docs/',

  # Provider/model catalogs are product data, not topology (plan Non-goals).
  '^crates/plugins/models/',
  '^crates/kernel/phoenix-config/catalog/',
  '^crates/kernel/phoenix-config/profiles/',
  '^crates/kernel/phoenix-config/src/profile\.rs$',
  '^crates/contracts/phoenix-provider-types/',
  '^crates/plugins/agents/phoenix-agent-ai/src/providers/bedrock/',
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
  $matches = Select-String -Path $file -Pattern $patterns -ErrorAction SilentlyContinue
  foreach ($match in $matches) {
    $violations += "${file}:$($match.LineNumber): $($match.Line.Trim())"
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
