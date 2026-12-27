# Blocking static gate for install-specific literals in tracked source.
#   powershell -File powershell/qa/gates/check-endpoint-drift.ps1
# Use -ReportOnly only for local triage; CI never uses it.
# -Root points the gate at another checkout (used by the negative-control test).
param([switch]$ReportOnly, [string]$Root = '', [string]$ExceptionsPath = '')

$ErrorActionPreference = 'Stop'
$root = if (-not [string]::IsNullOrWhiteSpace($Root)) {
  (Resolve-Path -LiteralPath $Root).Path
} else {
  Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent | Split-Path -Parent
}
Set-Location $root

# Read the pins from the documented source of truth instead of duplicating
# them in the checker: a versions.json edit must immediately change what the
# gate looks for, not silently retire the old rule.
$versionsFile = Join-Path $root 'config/versions.json'
if (-not (Test-Path -LiteralPath $versionsFile)) { throw "Missing $versionsFile" }
$versions = Get-Content -LiteralPath $versionsFile -Raw | ConvertFrom-Json
$versionPins = @($versions.node, $versions.bun, $versions.rust, $versions.surrealdb) |
  Where-Object { -not [string]::IsNullOrWhiteSpace([string]$_) } |
  Sort-Object -Unique
if ($versionPins.Count -lt 4) { throw 'config/versions.json must define node, bun, rust and surrealdb' }
$versionRegex = '(?<![\d.])(?:' + (($versionPins | ForEach-Object { [regex]::Escape([string]$_) }) -join '|') + ')(?![\d.])'

# install.sh is curl-piped and cannot read the repo file before bootstrapping.
# Its last-resort host/port defaults must equal the canonical endpoint config.
$endpoints = Get-Content -LiteralPath (Join-Path $root 'config/endpoints.json') -Raw | ConvertFrom-Json
$installSh = Get-Content -LiteralPath (Join-Path $root 'install.sh') -Raw
$installHost = [regex]::Match($installSh, 'PHOENIX_HOST="\$\{PHOENIX_HOST:-([^}]+)\}"')
$installPort = [regex]::Match($installSh, 'PHOENIX_PORT="\$\{PHOENIX_PORT:-([^}]+)\}"')
$defaultHost = [regex]::Match($installSh, '(?m)^DEFAULT_HOST="([^"]+)"')
$defaultPort = [regex]::Match($installSh, '(?m)^DEFAULT_PORT="([0-9]+)"')
$hostOk = ($installHost.Success -and $installHost.Groups[1].Value -eq [string]$endpoints.host) -or
  ($installHost.Success -and $installHost.Groups[1].Value -eq '$DEFAULT_HOST' -and $defaultHost.Success -and $defaultHost.Groups[1].Value -eq [string]$endpoints.host)
$portOk = ($installPort.Success -and $installPort.Groups[1].Value -match '^[0-9]+$' -and [int]$installPort.Groups[1].Value -eq [int]$endpoints.phoenix) -or
  ($installPort.Success -and $installPort.Groups[1].Value -eq '$DEFAULT_PORT' -and $defaultPort.Success -and [int]$defaultPort.Groups[1].Value -eq [int]$endpoints.phoenix)
if (-not $hostOk) {
  throw 'install.sh PHOENIX_HOST fallback must equal config/endpoints.json host'
}
if (-not $portOk) {
  throw 'install.sh PHOENIX_PORT fallback must equal config/endpoints.json phoenix'
}

# HC-17: an entry in Allow is either an exact, reviewed file — never a
# directory wildcard — or an exact (file, literal) pair. With a pair, a new
# detected literal in that same file fails CI too. A literal planted anywhere
# else (including a new file under a formerly allowlisted directory) now fails
# CI. Legacy model/provider catalog entries under config/catalogs/ were removed
# in Wave 3 (those files no longer exist). Remaining allowances are exact files
# (generated per-run config, sources of truth, and named test fixtures).
# Inline `#[cfg(test)]` modules are stripped by line range below; standalone
# test fixtures are named explicitly rather than hidden by `^tests/`.
$patterns = @(
  [pscustomobject]@{ Name = 'phoenix-port'; Regex = '(?:\b127\.0\.0\.1:8181\b|\blocalhost:8181\b|\bEXPOSE 8181\b)'; Message = 'hardcoded Phoenix port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^frontend/src/lib/phoenix/endpoints\.ts$', '^llm(\.example)?\.yaml$',
    @{ File = '^apps/desktop/src/PhoenixApp\.cs$'; Literal = @('127\.0\.0\.1:8181') }, # reviewed probe URL only
    @{ File = '^deploy/Dockerfile\.production$'; Literal = @('EXPOSE 8181') }, # reviewed EXPOSE pin for config/endpoints.json:phoenix; the same literal anywhere else still fails
    '^tests/cfg/crates/phoenix-api/src/routes/parity/peer_delivery_tests\.rs$', # test fixture
    '^tests/crates/phoenix-api/surreal_peers\.rs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'dev-ui-port'; Regex = '(?:\b127\.0\.0\.1:3000\b|\blocalhost:3000\b|\b127\.0\.0\.1:3001\b|\blocalhost:3001\b|:3001\b)'; Message = 'hardcoded UI port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^frontend/src/lib/phoenix/endpoints\.ts$',
    @{ File = '^apps/desktop/src/PhoenixApp\.cs$'; Literal = @('127\.0\.0\.1:3000') }, # reviewed dev URL only
    '^frontend/tests/unit/phoenix/phoenix\.test\.mjs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'probe-port'; Regex = ':18181\b'; Message = 'hardcoded QA probe port; derive it from endpoints config'; Allow = @(
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'surreal-port'; Regex = '(?:\b127\.0\.0\.1:8000\b|\blocalhost:8000\b)'; Message = 'hardcoded SurrealDB port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^llm(\.example)?\.yaml$',
    @{ File = '^crates/platform/storage/phoenix-surreal-engine/src/connection/mod\.rs$'; Literal = @('127\.0\.0\.1:8000') }, # reviewed error hint only
    '^tests/cfg/crates/phoenix-storage-surrealdb/src/config_tests\.rs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'ollama-port'; Regex = '(?:\b127\.0\.0\.1:11434\b|\blocalhost:11434\b)'; Message = 'hardcoded Ollama port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^llm(\.example)?\.yaml$',
    '^tests/cfg/crates/phoenix-api/src/routes/parity/surfaces_tests\.rs$', # test fixture
    '^tests/cfg/crates/phoenix-security/src/ssrf_tests\.rs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'lm-studio-port'; Regex = '(?:\b127\.0\.0\.1:1234\b|\blocalhost:1234\b)'; Message = 'hardcoded LM Studio port; use config/endpoints.json'; Allow = @(
    '^config/endpoints\.json$', '^crates/kernel/phoenix-config/src/ports\.rs$',
    '^llm(\.example)?\.yaml$',
    '^config/providers\.toml$', '^config/generated/model-catalog\.json$', # provider authority/cache use endpoints.json pins
    '^tests/cfg/crates/phoenix-api/src/routes/parity/surfaces_tests\.rs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'wildcard-bind'; Regex = '\b0\.0\.0\.0(?::\d+)?\b'; Message = 'hardcoded wildcard bind; use config/endpoints.json or the validation rule'; Allow = @(
    # These files compare against 0.0.0.0 to REJECT it, not to bind. The exact
    # literals are pinned so a new bind address in one of them still fails.
    @{ File = '^setup\.ps1$'; Literal = @('0\.0\.0\.0') },
    @{ File = '^crates/hosts/phoenix-api/src/routes/integrations/voice_session\.rs$'; Literal = @('0\.0\.0\.0', '0\.0\.0\.0:9009') },
    @{ File = '^crates/hosts/phoenix-cli/src/commands/config/models\.rs$'; Literal = @('0\.0\.0\.0') }, # normalizes wildcard to loopback
    @{ File = '^crates/hosts/phoenix-web/src/web_extract\.rs$'; Literal = @('0\.0\.0\.0') },
    @{ File = '^crates/plugins/models/phoenix-model-providers/src/providers/openai\.rs$'; Literal = @('0\.0\.0\.0', '0\.0\.0\.0:3000') },
    @{ File = '^crates/hosts/phoenix-api-parity-peer-ext/src/peer_discovery\.rs$'; Literal = @('0\.0\.0\.0', '0\.0\.0\.0:0') },
    @{ File = '^crates/hosts/phoenix-api-parity-peer-ext/src/peer_network\.rs$'; Literal = @('0\.0\.0\.0') },
    @{ File = '^powershell/shared/Phoenix\.Surreal\.ps1$'; Literal = @('0\.0\.0\.0') }, # loopback comparison list, never binds
    '^tests/cfg/crates/phoenix-tools/src/url_policy_tests\.rs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'model-id'; Regex = '\b(?:gemini-2\.5-pro|claude-3-5-sonnet|nemotron)\b|\bgpt-4o(?![-\w])'; Message = 'hardcoded model id; use the catalog or config resolver'; Allow = @(
    '^llm(\.example)?\.yaml$', '^\.phoenix-agent-run\.toml$', # generated per-run config
    '^config/models\.toml$', '^config/generated/model-catalog\.json$', '^config/generated/model-pricing\.json$', # model authority + generated caches (replaced deleted config/catalogs)
    '^crates/plugins/agents/phoenix-ai-types/src/models_generated\.rs$', # generated catalog mirror
    @{ File = '^crates/plugins/models/phoenix-model-providers/src/providers/google\.rs$'; Literal = @('gemini-2\.5-pro') }, # upstream default
    @{ File = '^crates/plugins/models/phoenix-model-providers/src/providers/snowflake\.rs$'; Literal = @('claude-3-5-sonnet') }, # upstream default
    @{ File = '^crates/plugins/models/phoenix-models/src/metadata\.rs$'; Literal = @('gemini-2\.5-pro', 'gpt-4o') }, # upstream metadata
    @{ File = '^crates/plugins/models/phoenix-models/src/registry\.rs$'; Literal = @('gpt-4o') }, # upstream metadata
    '^frontend/tests/unit/(?:bot-model-config|model-menu)\.test\.mjs$', # test fixtures
    '^tests/cfg/crates/phoenix-cli/src/usage_tests\.rs$',
    '^tests/cfg/crates/phoenix-core/src/cost_tests\.rs$',
    '^tests/cfg/crates/phoenix-models/src/(?:capture_tests|metadata_tests|registry_tests)\.rs$',
    '^tests/cfg/crates/phoenix-security/src/capture_tests\.rs$',
    '^tests/crates/phoenix-api/captures\.rs$',
    '^tests/integration/phoenix-models/fixtures/catalog\.v1\.json$', # generated fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'owner-scope'; Regex = '\b(?:local-user|__legacy__)\b'; Message = 'hardcoded owner scope; use config/owner.json resolver'; Allow = @(
    '^config/owner\.json$', '^config/defaults/memory\.toml$', # sources of truth
    '^crates/kernel/phoenix-config/src/owner\.rs$',
    @{ File = '^crates/platform/storage/phoenix-storage-schema/src/migrations\.rs$'; Literal = @('local-user', '__legacy__') }, # built-in fallback defaults
    @{ File = '^crates/platform/storage/phoenix-surreal-engine/src/contracts\.rs$'; Literal = @('local-user') }, # fallback constant
    @{ File = '^crates/platform/storage/phoenix-storage-contracts/src/contracts/ownership\.rs$'; Literal = @('__legacy__') }, # legacy constant
    @{ File = '^crates/platform/storage/phoenix-storage-governance-repos/src/repositories/identity\.rs$'; Literal = @('__legacy__') }, # repair query
    @{ File = '^crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository\.rs$'; Literal = @('__legacy__') },
    @{ File = '^seed/import\.ps1$'; Literal = @('local-user', '__legacy__') }, # seed substitution source
    '^frontend/tests/unit/goals\.test\.mjs$', # test fixture
    '^tests/cfg/crates/phoenix-cli/src/backup_tests\.rs$',
    '^tests/crates/phoenix-api/(?:harness_experiences|surreal_agent_memory_routes|surreal_approvals|surreal_conversations|surreal_cron|surreal_evolution|surreal_peers|surreal_projects|surreal_queue|surreal_run_messages|surreal_scheduled_jobs|surreal_session_search|surreal_thread_run_inspection)\.rs$', # test fixtures
    '^tests/crates/phoenix-orchestrator/(?:surreal_agent_executor|surreal_task_scheduler)\.rs$', # test fixtures
    '^tests/crates/phoenix-storage-surrealdb/(?:backup|migration|task_repository)\.rs$', # test fixtures
    '^tests/integration/phoenix-storage-surrealdb/owner_scope\.rs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'tool-version'; Regex = $versionRegex; Message = 'hardcoded tool version; use config/versions.json'; Allow = @(
    '^config/versions\.json$', '^crates/kernel/phoenix-config/src/versions\.rs$',
    '^rust-toolchain\.toml$', '^frontend/package\.json$', '^frontend/bun\.lock$', # generated lockfile
    '^Cargo\.toml$', # workspace dependency pin; bumped with versions.json by build tooling
    @{ File = '^crates/kernel/phoenix-arch-tests/baselines/g5-surrealdb-versions\.json$'; Literal = @('4\.0\.1') }, # recorded baseline value, not a source pin
    @{ File = '^powershell/qa/surrealql-validate-allowlist\.json$'; Literal = @('4\.0\.1') }, # reason text names the pinned parser version
    '^scripts/packaging/production-build\.test\.mjs$', # test fixture
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }
  [pscustomobject]@{ Name = 'repo-slug'; Regex = 'itsPremkumar'; Message = 'hardcoded repository slug; use config/repo.json or github.repository'; Allow = @(
    '^config/repo\.json$', # source of truth
    @{ File = '^frontend/scripts/generate-sitemap\.ts$'; Literal = @('itsPremkumar') }, # generated sitemap
    @{ File = '^crates/contracts/phoenix-provider-contracts/src/canonical/registry\.rs$'; Literal = @('itsPremkumar') }, # upstream URL
    @{ File = '^crates/hosts/phoenix-web/src/http\.rs$'; Literal = @('itsPremkumar') }, # user-agent URL
    @{ File = '^crates/hosts/phoenix-supervisor/src/service\.rs$'; Literal = @('itsPremkumar') }, # service metadata
    @{ File = '^apps/downloader/src/main\.rs$'; Literal = @('itsPremkumar') }, # native downloader
    '^deploy/winget/itsPremkumar\.Phoenix\.yaml$', # the slug is in the filename itself
    @{ File = '^frontend/public/browserconfig\.xml$'; Literal = @('itsPremkumar') }, # PWA asset
    '^Cargo\.toml$', '^tests/cfg/crates/phoenix-graphrag/src/(?:extract_tests|service_tests)\.rs$',
    '^tests/crates/phoenix-api/graph_routes\.rs$', # test fixtures
    '^powershell/qa/gates/check-endpoint-drift\.ps1$'
  ) }

  [pscustomobject]@{ Name = 'secret'; Regex = '\bsk-or-v1-[0-9a-fA-F]{20,}\b'; Message = 'raw OpenRouter API key; move it to the OS credential store'; Allow = @(
    '^powershell/qa/gates/check-endpoint-drift\.ps1$', '^powershell/qa/gates/verify-hardcodes\.ps1$' # checker patterns only
  ) }
  [pscustomobject]@{ Name = 'pii'; Regex = 'PREM KUMAR'; Message = 'personal username in source; use neutral wording'; Allow = @(
    '^powershell/qa/gates/check-endpoint-drift\.ps1$', '^powershell/qa/gates/verify-hardcodes\.ps1$' # checker patterns only
  ) }
  [pscustomobject]@{ Name = 'machine-path'; Regex = 'C:\\phx-(?:t|dev)\b'; Message = 'machine-specific target path; use PHOENIX_TARGET_DIR'; Allow = @(
    '^powershell/qa/gates/check-endpoint-drift\.ps1$', '^powershell/qa/gates/verify-hardcodes\.ps1$' # checker patterns only
  ) }
  [pscustomobject]@{ Name = 'reviewer'; Regex = 'reviewer\s*=\s*["'']prem["'']'; Message = 'personal reviewer name in demo data'; Allow = @(
    '^powershell/qa/gates/check-endpoint-drift\.ps1$', '^powershell/qa/gates/verify-hardcodes\.ps1$' # checker patterns only
  ) }
)

$rules = @($patterns | ForEach-Object {
  [pscustomobject]@{ Name = $_.Name; Regex = [regex]::new($_.Regex); Message = $_.Message; Allow = $_.Allow }
})

# HC-18 follow-up: an Allow entry may be an exact (file, literal) pair rather
# than a file-wide regex. A pair is a hashtable with `File` and `Literal`; the
# line is approved only when its *matched literal* is one of the reviewed ones.
# A plain string remains a file-scoped allowance for the documented exceptions
# (sources of truth, generated data, this checker, named test fixtures). This
# only ever adds a requirement, so converting an entry cannot weaken the gate.
#
# One reviewed exception authority is shared with
# scripts/centralization/inventory-literals.mjs. The inline Allow lists above
# stay during the transition; an entry in the JSON approves only an exact path
# (glob allowed) with an exact literal (or '*').
$exceptionsPath = if ($ExceptionsPath) { $ExceptionsPath } else { Join-Path $root 'config/centralization-exceptions.json' }
$exceptionEntries = @()
if (Test-Path -LiteralPath $exceptionsPath) {
  $exceptionEntries = @((Get-Content -LiteralPath $exceptionsPath -Raw | ConvertFrom-Json).exceptions)
}
$exceptionKinds = @{
  'host'          = @('phoenix-port', 'dev-ui-port', 'probe-port', 'surreal-port', 'ollama-port', 'lm-studio-port')
  'version'       = @('tool-version')
  'machine-path'  = @('machine-path')
  'secret'        = @('secret')
  'repo-slug'     = @('repo-slug')
  'model-id'      = @('model-id')
  'owner-scope'   = @('owner-scope')
  'wildcard-bind' = @('wildcard-bind')
  'pii'           = @('pii')
  'reviewer'      = @('reviewer')
}
function ConvertTo-GlobRegex([string]$glob) {
  return '^' + ([regex]::Escape($glob) -replace '\\\*', '.*') + '$'
}
function Test-ReviewedException([string]$file, [string]$literal, $rule) {
  foreach ($entry in $exceptionEntries) {
    $kinds = $exceptionKinds[[string]$entry.kind]
    if (-not $kinds -or $kinds -notcontains $rule.Name) { continue }
    if ($file -notmatch (ConvertTo-GlobRegex ([string]$entry.path))) { continue }
    $value = [string]$entry.value
    if ($value -ne '*' -and $literal -ne $value) { continue }
    return $true
  }
  return $false
}
function Test-AllowedLiteral([string]$file, [string]$text, $rule) {
  $matched = @([regex]::Matches($text, $rule.Regex.ToString()) |
    ForEach-Object { $_.Value } | Sort-Object -Unique)
  foreach ($literal in $matched) {
    $approved = $false
    foreach ($allow in $rule.Allow) {
      if ($allow -is [System.Collections.IDictionary]) {
        if ($file -notmatch $allow.File) { continue }
        foreach ($pattern in @($allow.Literal)) {
          if ($literal -match $pattern) { $approved = $true; break }
        }
      }
      elseif ($file -match $allow) {
        $approved = $true
      }
      if ($approved) { break }
    }
    if (-not $approved) {
      $approved = Test-ReviewedException -file $file -literal $literal -rule $rule
    }
    if (-not $approved) { return $false }
  }
  return $true
}

# One native `git grep` pass finds candidate lines; PowerShell then decides
# which ones are approved. Scanning every file with Select-String is an order
# of magnitude slower on a large checkout.
# Dockerfile* coverage: 'Dockerfile*' matches a repo-root file and
# '**/Dockerfile*' matches nested ones (a bare 'Dockerfile*' pathspec does not
# descend). The existing phoenix-port EXPOSE rule and the versions.json-derived
# tool-version rule already cover the literals inside them, so no new rule is
# needed; the only reviewed occurrences above are exact (file, literal) pairs.
$extensions = @('*.rs','*.ts','*.tsx','*.js','*.mjs','*.json','*.toml','*.yml','*.yaml','*.ps1','*.sh','*.py','*.cs','*.xml','Dockerfile*','**/Dockerfile*')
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
    if (Test-AllowedLiteral -file $file -text $text -rule $rule) { continue }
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
