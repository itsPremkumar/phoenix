> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# Professional Model-Configuration Architecture — Phoenix

**Date:** 2026-11-28 · **Status:** PLAN OF RECORD (design only; live config is read-only per operator decision)
**Evidence:** 4 analysis agents (LLM config duplication), 4 research agents (Hermes, format decision, runtime architecture, consumer/secrets inventory), plus source verification against commit `41968fb9`.

---

## 0. Executive decisions

| Decision | Choice | Why |
|---|---|---|
| **Editable authority format** | **TOML** (`config/models.toml`, `config/providers.toml`) | Comments, spec-forbidden duplicate keys with line/caret diagnostics, no anchors/alias DoS, `toml`+`toml_edit` already in the repo, no deprecated parser. LangChain Deep Agents uses exactly `config.toml` + `api_key_env`. |
| **Generated/machine artifacts** | **Strict JSON** (RFC 8259, no comments, deterministic keys/LF) | Byte-reproducible hash gates, JSON Schema, `jq`, fast parse of large catalogs, one artifact for Rust/Node/frontend. |
| **Legacy YAML** | **Import-only adapter**, never the authority | `llm.yaml` remains editable for backward compatibility but is converted into TOML authority on load; a single typed Rust schema owns the semantics, so format is a parser detail, not a second source of truth. |
| **Secrets** | **Env-only names** | Config stores `api_key_env = "OPENROUTER_API_KEY"`, never a value. No `${VAR}`/`env:` interpolation in authoritative config; field name *is* the indirection, so a literal has nowhere to hide. |
| **Runtime editability** | Poll-on-read + 1 s debounce + hash gate + atomic `RwLock` swap + last-good fallback | No recompile, no restart, no partial config visible; mirrors Hermes' stat-signature reload and OpenCode/LiteLLM last-good behavior. |
| **Plugin format** | Typed `ServiceKey<ModelConfigHandle>` | No global catalog; features/routes/tools/health stay plugin-owned; `services.read` permission gates access. |
| **One source per fact** | Model → `models.toml`; provider → `providers.toml`; selections → operator profile; price → generated JSON from model file; toolchains → `config/versions.json` | All other copies become generated caches, pointers, or deleted. |

**Direct answer to "YAML or JSON?":** neither as the editable authority — **TOML** wins for this repo. JSON stays for generated data. YAML survives only as a legacy import surface.

---

## 1. Research: how other agents do it

| Agent | Editable format | Secrets | Reload | Lesson for Phoenix |
|---|---|---|---|---|
| **OpenCode** | `opencode.json(c)`, global + project deep-merge, `$schema` | `{env:VAR}` in fields; credentials in separate `auth.json` | Startup read; model discovery keeps last-good inventory | Separate credential store; deep-merge with later-wins; last-good on outage |
| **Claude Code** | `settings.json`, 5 precedence layers | Env vars; warns `env` block is plaintext to subprocesses; `apiKeyHelper` | Save applies some values live, others need relaunch | Do not put secrets in config at all; explicit reload semantics |
| **Aider** | `.aider.conf.yml` home → git root → cwd | Env/`.env` recommended (but YAML allows inline keys — anti-pattern) | Startup only | Layer precedence, reject inline keys |
| **Continue** | `config.yaml` (`config.json` deprecated), `schema: v1` | `${{ secrets.X }}` from `.env` | Explicit "Reload config" + IDE refresh on save | Explicit reload endpoint; version field |
| **LiteLLM** | `config.yaml`; `model_name` alias vs upstream `model` | `api_key: os.environ/X` | Restart/reload; DB model management for no-restart changes | Alias vs identity separation; 30 s config poll |
| **LangChain Deep Agents** | **`config.toml`**, `api_key_env = "OPENAI_API_KEY"`, `~/.deepagents/.env` | Name only | `/reload` re-reads env | Closest precedent to our decision |
| **Hermes** | `config.yaml` + `.env` + `auth.json`; `_config_version: 54` | `hermes config set` routes `UPPER_SNAKE` → `.env`; `${VAR}` refs; hashed names for user-supplied endpoints | **Stat-signature on read** (mtime/size/inode + env-ref snapshot), no watcher; catalogs TTL 20 min / 4 h with stale-while-revalidate | One provider profile dataclass; one alias table; poll-on-read; plugin dir drop-in; fail-closed secret scope |
| **OpenRouter clients** | No client config; base URL + env key + live catalog | `OPENROUTER_API_KEY` | Catalog fetched continuously | Generated catalog + operator overlay split |

**Patterns to copy:** one provider profile seam; one canonical alias table; layered data with explicit precedence; stat-signature reload; last-good on failure; name-only secret fields; hashed names for user-supplied endpoints; capability-gated plugin overrides.
**Patterns to reject:** inline secret values (even as legacy escape hatch), alias sprawl (`GLM_API_KEY`/`ZAI_API_KEY`/`Z_AI_API_KEY`), many independent catalogs, silent newest-model failover, config-as-monolith.

---

## 2. Format decision — evidence

| Criterion | YAML | JSON | TOML (chosen) |
|---|---|---|---|
| Duplicate keys | Implementations differ; `serde_yaml` rejects, others last-win | Struct deserialization rejects; `Value` last-wins | **Spec forbids; parser rejects with line + caret** |
| Comments | Native | None | Native; `toml_edit` preserves on writes |
| Anchors/aliases DoS | **Billion-laughs surface** (CVE-2026-45304, js-yaml 269 MB from 308 bytes) | None | None |
| Rust support | `serde_yaml` 0.9.34 **deprecated/archived**; ecosystem fragmented | `serde_json` 1.x mature | `toml` 0.8 already pinned; `toml_edit` in lockfile |
| Editor validation | `yaml-language-server` | `$schema` everywhere | `#:schema` directive (Taplo) + JSON Schema on parsed data |
| Repo alignment | legacy `llm.yaml`, `models.yaml` | generated catalogs, QA reports | `config/defaults/*.toml`, `profiles.toml`, host config |

**Conclusion:** keep one typed Rust schema (`phoenix-model-config`) so format is an adapter concern; make TOML the editable authority; generate JSON; import legacy YAML through a converter with a deprecation warning.

---

## 3. Target layout

```
config/
  models.toml                     # EDITABLE authority: model identity, limits, price, capabilities, aliases
  providers.toml                  # EDITABLE authority: provider id, ONE base_url, ONE api_key_env, wire protocol
  operator/
    models.example.toml           # tracked template for operator selections
  schema/
    models.schema.json            # generated JSON Schema 2020-12
    providers.schema.json
    operator.schema.json
  generated/
    model-catalog.json            # generated cache (runtime-loaded from disk, NEVER include_str!)
    model-pricing.json            # generated exact-id price map
    catalog-manifest.json         # source hashes + generation metadata
  catalogs/                       # LEGACY: import-only until removed (§7)
  defaults/                       # keep
  versions.json                   # single toolchain pin (clean)
  secrets.example.env             # NAMES only
$PHOENIX_HOME/                    # %APPDATA%\phoenix on Windows
  operator.toml                   # deployment override (gitignored)
  .env                            # secret VALUES (gitignored, ACL restricted)
```

**Discovery precedence** (later wins per key; maps deep-merge, arrays replace):
1. Built-in defaults (types only — no model facts in Rust)
2. `config/providers.toml`, `config/models.toml` (shipped authority)
3. project `.phoenix/operator.toml` (cwd ancestors)
4. `$PHOENIX_HOME/operator.toml`
5. env path overrides (`PHOENIX_MODELS_CONFIG_FILE`, `PHOENIX_PROVIDERS_CONFIG_FILE`) — **authoritative**: missing/invalid file is a hard error, never silent fallback
6. CLI flags

---

## 4. Exact schema (TOML)

### 4.1 `config/models.toml`

```toml
#:schema ./schema/models.schema.json
schema_version = 1

[[models]]
canonical_id = "openai/gpt-4o-mini"     # unique; <provider>/<model>[:free]
provider = "openrouter"                  # FK -> providers.toml id
upstream_name = "openai/gpt-4o-mini"     # wire name
display_name = "GPT-4o mini"
context_window = 128000
max_output_tokens = 16384
tags = ["chat", "vision", "cheap"]
enabled = true

[models.cost_per_million]
input = 0.15
output = 0.60
cache_read = 0.075
cache_write = 0.0       # 0 means "use input rate" — single documented policy

[[models.capabilities]]
text_input = "supported"
tool_calling = "supported"
streaming = "supported"

[[models.tiers]]
above_input_tokens = 200000
input = 0.30
output = 1.20

[aliases]                    # global, unique, must not equal any canonical id/provider id
chat = "openai/gpt-4o-mini"
nemotron = "nvidia/nemotron-3-ultra-550b-a55b:free"
```

**Adding a new model:** append one `[[models]]` block plus one alias line in this file. No provider edit, no Rust edit, no recompile, no restart. `phoenix config models validate` → watcher applies in ~1 s → `phoenix config models show <alias>` confirms.

### 4.2 `config/providers.toml`

```toml
#:schema ./schema/providers.schema.json
schema_version = 1

[[providers]]
id = "openrouter"
display_name = "OpenRouter"
api = "openai-compatible"          # family label (data, not URL)
wire_protocol = "openai_compatible" # typed enum
base_url = "https://openrouter.ai/api/v1"   # EXACTLY one URL, no /chat/completions suffix
api_key_env = "OPENROUTER_API_KEY"  # NAME ONLY; null/omitted = keyless
auth_type = "api_key"              # api_key|oauth_device_code|oauth_external|aws_sdk|none
aliases = ["or"]
models_url = "https://openrouter.ai/api/v1/models"
timeout_ms = 120000
enabled = true

[[providers]]
id = "zai"                          # protocol variants are DISTINCT ids, never two URLs on one id
base_url = "https://api.z.ai/api/paas/v4"
api_key_env = "ZHIPU_API_KEY"
wire_protocol = "openai_compatible"

[[providers]]
id = "zai-anthropic"
base_url = "https://api.z.ai/api/anthropic"
api_key_env = "ZHIPU_API_KEY"
wire_protocol = "anthropic"

[[providers]]
id = "ollama"
base_url = "http://127.0.0.1:11434"
api_key_env = "ollama"              # omitted => keyless
wire_protocol = "ollama"
auth_type = "none"
```

### 4.3 Operator profile (`$PHOENIX_HOME/operator.toml`, template tracked)

```toml
#:schema ./schema/operator.schema.toml.json
schema_version = 1
profile = "default"

[defaults]
default_provider = "openrouter"
timeout_ms = 120000
max_retries = 2
retry_base_delay_ms = 500
retry_max_delay_ms = 8000
[defaults.budget]
max_total_tokens = 200000
max_cost_usd = 1.00
max_steps = 40
max_tool_calls = 80
max_wall_clock_secs = 600

[profiles.default]
default_model = "chat"              # alias or canonical id; resolved once
eval_model = "chat"                 # MUST resolve inside this profile (fixes dangling eval_model)
judge_model = "chat"                # null = inherit eval_model
[profiles.default.models.fast]
canonical_id = "openai/gpt-4o-mini"
max_output_tokens_cap = 512         # operator cap, clamped to canonical limit
tags = ["chat", "cheap"]

[profiles.local]
default_model = "local-chat"
[profiles.local.models.local-chat]
canonical_id = "qwen/qwen3.8-27b"
provider = "ollama"
```

**Forbidden in operator config (CI hard error):** prices, upstream wire names as identity, authoritative `context_window`/`max_output_tokens` (caps only), base URLs (pointers only), any `*_key`/`api_key` value, plugin/feature flags.

---

## 5. Runtime loader

### 5.1 Crate boundaries

```
crates/contracts/phoenix-model-config/     # NEW: pure typed data + validation, no IO/embed
  schema.rs validate.rs resolve.rs
crates/kernel/phoenix-config/src/model_config/
  locator.rs loader.rs watch.rs service.rs
```

`phoenix-model-config` depends only on `serde`, `serde_json`, `thiserror` → no dependency cycles. `phoenix-config` owns IO/lifecycle; `phoenix-core`, `phoenix-models`, `phoenix-model-providers`, `phoenix-ai-types` depend on the **types only**.

### 5.2 Sharing model

```rust
pub struct ModelConfig {
    pub version: u32,
    pub catalog: Arc<ResolvedCatalog>,   // heavy, immutable
    pub operator: Arc<OperatorConfig>,   // small
    pub provenance: SourceSet,           // path -> (len, mtime, sha256)
    pub generation: u64,
}
pub static MODEL_CONFIG_SERVICE: ServiceKey<ModelConfigHandle> =
    ServiceKey::new("phoenix.model-config");
```

`snapshot()` clones cheap `Arc`s under a short read lock. Reload parses off-lock, then one write-lock assignment; no reader sees a half-built config.

### 5.3 Reload pipeline

```
poll 250 ms → (len, mtime) change → read bytes (cap 1 MiB) → SHA-256 hash gate
  → parse TOML typed structs (deny_unknown_fields) → semantic validation
  → FK/cap/alias/env-name/secret checks
  → generated JSON hash check: match => use cache; mismatch => rebuild in memory + warn (CI fails)
  → atomic swap + generation += 1 + tracing::info!
```

Invalid candidate → **keep last-good**, set `LoadStatus::Rejected { issues, kept_generation }`, expose via doctor/status. Never fall back to a different file. Env values resolved at request time, so rotation needs no reload.

**Triggers:** automatic watcher; `POST /api/config/models/reload` (supports `dry_run`); CLI `phoenix config models reload`.

### 5.4 Plugin seam

Registered once in composition: `context.register_service_key(&MODEL_CONFIG_SERVICE, Arc::new(handle))?`. Plugins call `ctx.service_key(&MODEL_CONFIG_SERVICE)` with `services.read`. The new `phoenix.config.models` plugin owns routes `/api/config/models` (GET) and `/api/config/models/reload` (POST), plus `health_check()` = Applied / Degraded(last-good) / NoConfig. All IDs/routes/services are added to `config/qa/plugin-format-ledger.json` (additive).

**Plugin-relative config (Hermes addendum):** copy both halves of the Hermes seam — (a) a plugin-scoped `get_config`/`set_config` that may write **only** `plugins.entries.<id>.settings` (never arbitrary model/provider config), and (b) typed registrar methods that snapshot the previous registration and **lease** the slot so plugin unload restores it. This gives plugins safe local settings and replaceable provider slots without exposing a raw mutable global config handle. `ctx.llm` stays a lazy, trust-gated facade constructed per plugin id.

---

## 6. Authority map — one source per fact

| Fact | Single source | Everything else |
|---|---|---|
| Model identity, upstream, limits, price, capabilities, canonical aliases | `config/models.toml` | generated JSON cache; all Rust tables deleted |
| Provider id, one base URL, one env name, wire protocol, aliases | `config/providers.toml` | generated cache; 50 provider JSONs deleted |
| `default_model`, `eval_model`, `judge_model`, budgets, retries, caps | operator `operator.toml` | `phoenix.toml` becomes pointer only |
| Secret values | process env / `.env` | names only everywhere else |
| Toolchain versions | `config/versions.json` | unchanged (already clean) |
| Plugin features/routes/tools/health | plugin manifests | unchanged; catalog is data only |

---

## 7. Migration from existing registries

Feature flag `PHOENIX_MODEL_CONFIG_V2 = off | shadow | on`.

| Stage | Action | Gate | Rollback |
|---|---|---|---|
| **S0** | Record 20-model cost corpus, plugin ledger snapshot, report-only CI checks, ignored-live-config drift report | G0 artifacts saved | none |
| **S1** | Author `models.toml` (from 8,874 canonical ids), `providers.toml` (205 providers), schemas, generator; produce generated JSON | G1 counts 8,874/205; hashes match; zero duplicate ids/aliases/URLs/env names; zero secrets | delete new files |
| **S2** | Land loader in `shadow`; service key, watcher, last-good; log diffs | G2 precedence/debounce/atomic/last-good/permission tests green; one full shadow run | flag `off` |
| **S3** | Remove compile-time embeds; cost by exact id; curated tables → lookups; flag `on` | G3 cost corpus approved (gpt-4o-mini −94%, o3/o4 −87%, gpt-5-pro +1100%); zero `include_str!` on model config; zero substring pricing | flag `off` + revert readers |
| **S4** | Operator profile cutover; collapse 8 `default_model` structs + 9 value sites; operator applies live-file changes | G4 exactly one `default_model` per profile; alias resolves; `eval_model` cannot dangle; doctor clean | `[llm].enabled=false` restores legacy path |
| **S5** | Delete legacy registries; gates from report-only to error | G5 deletion gate zero hits; tests green; ledger diff clean; cost corpus unchanged | restore from git at boundary |

**Critical correction:** `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md` still proposes `include_str!` in `phoenix-core/cost.rs` and a checked-in `.zst` from `build.rs`. **Both are rejected** — they violate runtime editability. Generated JSON is a disk cache verified by hash, never compiled in.

---

## 8. Duplicate-prevention CI invariants

Implement in `scripts/check-model-config.mjs` + Rust tests in `phoenix-model-config/src/validate.rs`:

| ID | Invariant | Failure message |
|---|---|---|
| I1 | Unique canonical id; generated keys equal source set | `E_MODEL_DUP_ID` |
| I2 | Exactly one base URL per provider; no `/chat/completions` suffix; protocol variants are distinct ids | `E_PROVIDER_MULTI_URL` |
| I3 | `api_key_env` null or `^[A-Z][A-Z0-9_]*$`; shared names require declaration | `E_ENV_KEY_SHAPE` |
| I4 | One `default_model` per profile; eval/judge resolve inside profile | `E_DEFAULT_UNRESOLVED` |
| I5 | No secret-looking values anywhere in tracked config; tracked `.env*` blank only | `E_ENV_VALUE` |
| I6 | Generated manifest hash matches source; regenerate byte-identical | `E_HASH_MISMATCH` |
| I7 | No `include_str!/include_bytes!` of editable config; no `build.rs` catalog generation | `E_EMBEDDED_CONFIG` |
| I8 | FK/cap/alias/schema integrity; caps ≤ canonical | `E_CAP_OVER_CAP` |
| I9 | Exact-id pricing only; no `families`/`contains` rules; no prices in operator config | `E_SUBSTRING_PRICING` |
| I10 | Plugin-format ledger has no unexplained removals | `E_PLUGIN_FORMAT` |

Additional operational gate: compare operator's local (gitignored) config to tracked templates by **name only** — report drift without printing values.

---

## 9. Migration impact (verified counts)

- `default_model` 230 matches (≈60 production files); eval/judge/optimizer/selector 90; `base_url` 184; api-key/env 204; context/output 88 (+500 generated literals); pricing 250+.
- `Config::load` 71 call sites; 102 `include_str!/include_bytes!` total (11 model-data related).
- 152 hardcoded models / 32 providers / 110 duplicate inference URLs in `models_generated.rs`.
- 7 crates share model config ownership; 5 independent cost engines; 14 + 7 hardcoded Rust price rows.
- Secret-write sites: 4 plaintext in production tooling (`login.rs:76`, `secrets/apply.rs:190,217,289`), 1 encrypted DB, 1 in-memory. **0 literal secrets in tracked config** (convention holds, but code does not enforce it — `phoenix-security/secret.rs:70` resolves literals, `DelegationConfig.api_key` is a plain String).
- Reusable reload primitives exist but are unwired: `ACTIVE_REGISTRY: Lazy<RwLock>` (`canonical/registry.rs:16-23`), `ModelRouter::with_runtime_config` (`router.rs:238-250`), hourly refresh loop (`chain.rs:158-211`), polling watcher (`ops/watch.rs:83-118`).

---

## 10. Exact deletion list (after gates)

- `config/catalogs/canonical/canonical_models.json` + `.json.zst`, `provider_metadata.json`, `canonical_mapping_report.json`
- `config/catalogs/model_pricing.json`, all 50 `config/catalogs/providers/*.json`, `config/catalogs/models.yaml` (or keep as public marketing data only)
- `config/catalogs/profiles.toml` + `BUILTIN_PROFILES`; `BUILTIN_MODEL_CATALOG` (`phoenix-config/lib.rs:78-79`)
- `catalog_loader.rs` `OnceLock` accessors; `phoenix-core/cost.rs:26-32` `include_str!` + substring matcher
- `phoenix-provider-contracts/build.rs` (all), `canonical/registry.rs:16-23`, `canonical/catalog.rs:9-10`, `canonical.rs:95-101`
- `phoenix-model-providers/declarative/macros.rs:12-17` provider JSON embeds
- `phoenix-ai-types/models_generated.rs` (4,545 lines) + re-exports
- `phoenix-models/{metadata.rs:22-152,registry.rs:18-118}` curated tables; `cache_pricing.rs:5-69` duplicate
- Inline `[[providers]]`/`[[models]]` in `phoenix.toml`, `phoenix.toml.example`, `deploy/phoenix.production.toml`, `.phoenix-agent-run.toml` (operator applies live changes)
- `llm.yaml` pricing blocks and eventually the whole file → one-line pointer

**Never delete:** `config/versions.json`, plugin manifests, plugin-format ledger, historical docs.

---

## 11. Operator UX

```
phoenix config models list [--profile] [--json] [--source]
phoenix config models show <id|alias> [--json]
phoenix config models explain <id|alias>       # resolution trace + file:line provenance
phoenix config models validate [--file] [--strict] [--check-env]
phoenix config models status                   # generation, sha, Applied/Rejected, last error
phoenix config models reload [--wait-ms 2000]  # validate-only if host down
phoenix config models build [--check]          # regenerate JSON; --check = CI hash gate
phoenix config models doctor                   # env names, drift, caps, aliases, freshness
```

Error templates include exact file:line and fix hints: `E_MODEL_DUP_ID`, `E_ALIAS_COLLISION`, `E_PROVIDER_MULTI_URL`, `E_ENV_KEY_SHAPE`, `E_DEFAULT_UNRESOLVED`, `E_EVAL_UNDEFINED`, `E_CAP_OVER_CAP`, `E_HASH_MISMATCH`, `E_STALE_REJECTED`, `E_ENV_AUTHORITATIVE_MISSING`, `E_SUBSTRING_PRICING`, `E_EMBEDDED_CONFIG`, `E_PLUGIN_DENIED`.

**Operator workflow:** edit TOML → `validate` → watcher applies ~1 s → `status` confirms generation → `explain <alias>` verifies resolution. Invalid edits leave the running system on last-good; never fatal.

---

## 12. Guarantees

1. No recompilation for config changes — every editable fact is on disk; JSON is a hash-verified cache.
2. One writer per fact — authority map; all other copies generated, pointers, or deleted.
3. Correct billing — exact canonical-id pricing; 16.7× `gpt-4o-mini` overcharge impossible.
4. Correct routing — one base URL and one env name per provider; typed wire protocol.
5. Correct defaults — one resolver; alias-valued defaults validate; `eval_model` cannot dangle.
6. Safe operations — debounce, atomic swap, last-good, health/status, actionable errors.
7. Plugin format intact — typed service key, no global catalog, ledger gates still apply.
8. Secrets env-only — names in config, values in `.env`, CI scanner enforces.

---

## 13. Open decisions for the operator

1. **Format:** TOML recommended; if Hermes-compatible YAML is required, swap the parser adapter only — the typed schema and all gates stay identical.
2. **Live config:** per your decision, no live `phoenix.toml`/`llm.yaml`/`.env` was modified. Exact operator patches are in `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md` §"OPERATOR TO APPLY MANUALLY".
3. **Cost corpus sign-off:** G3 requires approving corrected prices (gpt-4o-mini, o3/o4, gemini, claude-opus/haiku, gpt-5-pro) before enabling.
4. **30–90 day soak** remains impossible in this session.
