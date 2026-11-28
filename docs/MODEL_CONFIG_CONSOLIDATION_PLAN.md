> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# Model / LLM Configuration Consolidation Plan

**Date:** 2026-11-28 · **Branch:** `main` · **Status:** DESIGN ONLY — proposed patches, **nothing applied**
**Evidence base:** `docs/LLM_MODEL_CONFIG_DUPLICATION_REPORT.md` (verified findings) plus direct read-only inspection of every file cited below.
**Design-only constraint:** No source or config file was edited. No `cargo` command was run. The only file created by this work is this document.

> ## ⛔ READ-ONLY LIVE CONFIG — EXPLICIT STATEMENT
>
> The live, gitignored configuration files `phoenix.toml`, `llm.yaml`, `.env`,
> `.endpoints.env`, and `.phoenix-agent-run.toml` were **read for evidence only**.
> **No live configuration was modified.** Every change to them appears below as a
> *proposed diff for the operator to apply manually* in the clearly marked
> section §3.2 (`OPERATOR TO APPLY MANUALLY`). Tracked templates
> (`phoenix.toml.example`, `llm.example.yaml`, `deploy/phoenix.production.toml`)
> also received **no edits**; their diffs are proposals in §3.1.

---

## 0. Path normalization (report shorthand → real repository paths)

The duplication report abbreviates paths. All patch snippets below use the real paths:

| Report shorthand | Real path |
|---|---|
| `phoenix-core/cost.rs` | `crates/kernel/phoenix-core/src/cost.rs` |
| `phoenix-config/lib.rs` | `crates/kernel/phoenix-config/src/lib.rs` |
| `phoenix-config/profile.rs` | `crates/kernel/phoenix-config/src/profile.rs` |
| `phoenix-inference.rs` | `crates/plugins/models/phoenix-models/src/model_catalog/phoenix_inference.rs` |
| `models_generated.rs` | `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` |
| `ai-types/models.rs` | `crates/plugins/agents/phoenix-ai-types/src/models.rs` |
| `provider-contracts/cost.rs` | `crates/contracts/phoenix-provider-contracts/src/cost.rs` |
| `canonical/model.rs` | `crates/contracts/phoenix-provider-contracts/src/canonical/model.rs` |
| `canonical_models.json` | `config/catalogs/canonical/canonical_models.json` |
| `provider_metadata.json` | `config/catalogs/canonical/provider_metadata.json` |
| `model_pricing.json` | `config/catalogs/model_pricing.json` |
| provider catalogs | `config/catalogs/providers/*.json` (50 files) |
| public provider catalog | `config/catalogs/models.yaml` — **not** the proposed new `config/models.yaml` |

---

## 1. Canonical authority decisions

### 1.1 The authority map (one owner per fact)

| Fact | Single authority | Consumers must… |
|---|---|---|
| Model identity (`id`), upstream name, family, release dates, context window, max output, modalities, tool calling, reasoning, **price + price tiers + cache_write** | `config/catalogs/canonical/canonical_models.json` (8,874 ids) | look up by canonical id; never copy values into code or YAML |
| Provider endpoint (`api`), display name, documentation URL, env var names, canonical provider id, aliases | `config/catalogs/canonical/provider_metadata.json` (205 providers) | resolve provider config from here; overlays may only **narrow** it |
| Operator selections (which canonical model is "chat", which provider credential is active, budgets, retry policy, auxiliary slots, profile switching) | **new** `config/models.yaml` (proposed in §1.4) | one loader in `phoenix-config`; `phoenix.toml` holds only a pointer |
| Host settings (bind/port, auth, database, security, tools, scheduler, service, evolution dataset/bounds, agent budget defaults) | `phoenix.toml` | unchanged |
| Secret **values** | `.env` (gitignored) | nothing else ever contains a value; names come from `provider_metadata.json` / `config/models.yaml` |
| Toolchain versions | `config/versions.json` (already clean — no action) | unchanged |

**Hard rule:** no fact has two writable homes. A file that duplicates a fact becomes either a *pointer* (by canonical id) or a *generated artifact*.

### 1.2 `canonical_models.json` — identity / cost / context / capabilities

- Keep as the only editable source for model identity, cost, context and capabilities.
- `config/catalogs/canonical/canonical_models.json.zst` is **generated** from it. Add a build-time SHA-256 + model-count equality check; delete the mtime heuristic. The `.zst` must be byte-reproducible (fixed zstd level and dictionary settings recorded in the generator manifest).
- Enforce schema invariants in CI:
  1. unique `id` (case-sensitive; canonical form `<provider>/<model>`);
  2. `cost.input` and `cost.output` finite and `>= 0`; `cache_read`/`cache_write` optional;
  3. `tiers[].above_input_tokens` strictly increasing;
  4. `limit.output <= limit.context`;
  5. `family` must be one of the known families or absent.
- Every price consumer resolves to a canonical id **before** pricing (see §2.2). Phoenix-local aliases (`chat`, `chat-fast`, `nemotron`) are *not* canonical ids and must never reach the pricing function directly.

### 1.3 `provider_metadata.json` — endpoint / env / display / aliases

- Keep `id`, `display_name`, `api`, `doc`, `env[]`, `aliases[]` here.
- `model_count` is derived data: regenerate it from `canonical_models.json` grouped by provider prefix. This fixes the 46/205 stale counts (e.g. `aimlapi` 177 vs 170, `kilo` 397 vs 386). CI asserts equality; no human edits `model_count`.
- Populate `aliases` **only here**, with a global uniqueness constraint. This removes `zai.json:42` alias `zhipu` colliding with the real `zhipu.json` / `zhipuai` provider identity.
- Endpoint policy: `api` is the base URL **without** a trailing `/chat/completions` unless the wire protocol genuinely requires it. Store wire protocol explicitly (`openai_compatible` / `anthropic` / `gemini` / `bedrock` / `ollama`) in the overlay, not implicitly in the URL path. This resolves:
  - `zai`: canonical `https://api.z.ai/api/paas/v4` vs overlay `https://api.z.ai/api/anthropic` → keep both, keyed by `wire_protocol`, never one `base_url` field.
  - `scaleway`: canonical `https://api.scaleway.ai/v1` vs overlay `.../v1/chat/completions` → derived at request build time.
  - `openrouter`: `https://openrouter.ai/api/v1` canonical; `/api` in `phoenix.toml:39` is an operator override that **must** be normalized with `/v1` (see §3.2).
- Env key policy: `env[]` is authoritative. Conflicts to resolve in the canonical file: `friendli` → `FRIENDLI_TOKEN` (currently `FRIENDLI_API_KEY` in `config/catalogs/providers/friendli.json:6`); `scaleway` → `SCALEWAY_API_KEY` (currently `SCW_SECRET_KEY` at `scaleway.json:6`); `zai_coding_plan` → `ZHIPU_API_KEY` (already canonical at `provider_metadata.json:2204`, overlay deviates).

### 1.4 ONE proposed operator profile schema — `config/models.yaml`

**Naming decision:** this is a *new* file at `config/models.yaml`. It is distinct from the existing `config/catalogs/models.yaml` (a static public-provider catalog with `key_env`, `portal_url`, `free_tier_note`). To remove ambiguity, propose renaming the latter to `config/catalogs/public_providers.yaml` in a later stage (stage 5); until then, CI fails if `config/models.yaml` contains `free_tier_note` or `portal_url`.

**What this file may contain:** pointers to canonical ids, operator-chosen display labels, credential variable names, request behaviour (timeouts/retries/cache), budgets, profile selection, auxiliary slots, embeddings/vision/delegation routing.
**What this file may NEVER contain:** prices, cached prices, context limits as authoritative model data, capabilities, upstream wire model names, endpoints that contradict `provider_metadata.json`. Context/max-output values here are *operator caps* (≤ canonical `limit`) and are clamped by the loader.

#### Full example YAML skeleton

```yaml
# config/models.yaml — operator profile layer (PROPOSED; not created by this design pass)
# yaml-language-server: $schema=./schema/models.schema.json
# Authority: this file selects and caps; it does not define models.
#   identity/cost/context/capabilities -> config/catalogs/canonical/canonical_models.json
#   endpoint/env/display/aliases      -> config/catalogs/canonical/provider_metadata.json
#   secret VALUES                     -> .env (gitignored)
version: 2

# Master switch. phoenix.toml [llm] becomes a pointer: { file = "config/models.yaml", profile = "default" }
profile: default

defaults:
  # Canonical provider ids from provider_metadata.json#/id. No inline endpoints.
  default_provider: openrouter

  provider_defaults:
    timeout_ms: 120000
    max_retries: 2
    retry_base_delay_ms: 500
    retry_max_delay_ms: 8000
    retry_jitter: true
    cache_enabled: true
    cache_ttl_secs: 300

  # Operator caps; merged with, never overriding, canonical capabilities.
  model_defaults:
    max_output_tokens_cap: 4096
    tags: [chat]
    capabilities: {}          # only additional operator annotations, not authority

  providers:
    openrouter:
      canonical_provider: openrouter     # FK -> provider_metadata.json
      wire_protocol: openai_compatible   # endpoint derived; no base_url here
      api_key_env: [OPENROUTER_API_KEY]  # names only; values live in .env
      headers:
        HTTP-Referer: "http://127.0.0.1:8181"
        X-Title: "Phoenix"
    ollama:
      canonical_provider: ollama
      wire_protocol: ollama
      base_url_override: "http://127.0.0.1:11434"   # explicit local override, allowed
      api_key_env: []                               # keyless
    ovh:
      canonical_provider: ovhcloud
      wire_protocol: openai_compatible
      base_url_override: "https://oai.endpoints.kepler.ai.cloud.ovh.net/v1"
      api_key_env: []

  # Phoenix ids are local labels; `canonical_id` is the only identity field.
  models:
    chat:
      canonical_id: openai/gpt-4o-mini
      provider: openrouter
      aliases: [default, main]
      display_name: "GPT-4o mini via OpenRouter"
      max_output_tokens_cap: 4096
      tags: [chat, vision, cheap]
      # NO pricing / cache pricing here — sourced from canonical_models.json
      fallbacks: [chat-ultra]
      fallback_mode: configured
    chat-ultra:
      canonical_id: nvidia/nemotron-3-ultra-550b-a55b:free
      provider: openrouter
      display_name: "Nemotron 3 Ultra free (OpenRouter)"
      max_output_tokens_cap: 4096
      tags: [chat, free]
    local-chat:
      canonical_id: qwen/qwen3.8-27b
      provider: ollama
      max_output_tokens_cap: 4096
      tags: [chat, local]

  budgets:
    max_total_tokens: 200000
    max_cost_usd: 1.00
    max_steps: 40
    max_tool_calls: 80
    max_wall_clock_secs: 600

  auxiliary:
    routes:
      - { provider: openrouter, canonical_id: openai/gpt-4o-mini }
    fallback_model: chat
    free_only: false
    credentials:
      cooldown_seconds: 60
      extra_keys:
        openrouter: [OPENROUTER_API_KEY_BACKUP]

  embeddings:
    local: true
    dimensions: 384
    timeout_ms: 30000

  vision:
    enabled: true
    model: chat                 # Phoenix id from `models`

  delegation:
    model: chat
    reasoning_effort: low
    max_concurrent_children: 4

  orchestrator:
    enable_subagents: true
    max_concurrency: 4

# Profile overrides are SPARSE: they may only rename pointers, switch profile-level
# values, and add/replace model entries. They never redefine a canonical model.
profiles:
  default:
    default_model: chat
  fast:
    default_model: chat
    models:
      fast:
        canonical_id: openai/gpt-4o-mini
        provider: openrouter
        max_output_tokens_cap: 512
        tags: [chat, cheap]
    budgets:
      max_cost_usd: 0.25
      max_steps: 20
  vision:
    default_model: chat
    vision: { enabled: true, model: chat }
  local:
    default_model: local-chat
    default_provider: ollama
    budgets: { max_cost_usd: 0.00 }
```

**Loader rules to implement in `phoenix-config`:**

1. Resolve `profile` precedence: `PHOENIX_LLM_PROFILE` > `phoenix.toml [llm].profile` > `models.yaml:profile` > `default`.
2. Every `canonical_id` must exist in `canonical_models.json`; every `canonical_provider` in `provider_metadata.json`; every env name must be non-empty and must not be a literal secret. Violations are `ConfigError::Validation` with the YAML path in the message.
3. `max_output_tokens_cap` is clamped to `min(cap, canonical.limit.output)`. A cap above canonical is an error, not a silent clamp (surfaced by `phoenix doctor`).
4. `default_model` is the only default-model key in the merged config; `eval_model` / `optimizer_model` / `judge_model` must reference a `models.*` Phoenix id or canonical id in the same profile.
5. `config/catalogs/models.yaml` remains a static *catalog*; it is not loaded by the operator-profile loader.

### 1.5 What stays in TOML / YAML / JSON

| File | Keeps | Loses (becomes pointer or generated) |
|---|---|---|
| `phoenix.toml` (live & example) | `[server]`, `[auth]`, `[database]`, `[security]`, `[tools]`, `[memory]` host budgets, `[automations]`, `[service]`, `[evolution]` dataset and bounds, `default_model` **pointer**, `[llm] = { file, profile, require_env_keys }` | `[[providers]]` endpoints, `[[models]]` identities/caps, `cost`, duplicated default-model values |
| `llm.yaml` (live) / `llm.example.yaml` | Short-term: legacy mirror shim. Long-term: a one-line pointer to `config/models.yaml` with profile selection | `pricing:` blocks, `context_window`, capability claims, endpoint literals |
| `phoenix.toml.example` / `deploy/phoenix.production.toml` | Host-only reference profiles; canonical-id model pointer; `eval_model` fixed to a defined id | inline duplicated registries, invoice prices, alias/id mismatch |
| `.env` | Secret values only, names as listed in `provider_metadata.json`/`config/models.yaml` | nothing else |
| `config/catalogs/model_pricing.json` | **Generated** exact-canonical-id price map (§2.1) | `contains`, `families`, `free_markers` substring semantics |
| `config/catalogs/providers/*.json` | Thin overlays (§2.6) | prices, authoritative context/capabilities, conflicting env keys/aliases/endpoints |
| `models_generated.rs`, curated Rust tables, `config-schema.json`, QA mirrors | **Generated** from canonical catalogs | hand-maintained facts |

---

## 2. Exact proposed patch snippets — **NOT APPLIED**

Line numbers are from the current tree at the date above. All snippets are *before → after*; none were written to disk.

### 2.1 P0 — `config/catalogs/model_pricing.json`: substring rules → exact canonical ids

**Problem:** `phoenix-core/cost.rs:55-67` lowercases the incoming id and returns the first family whose `contains` substring matches. Therefore:

- `gpt-4o-mini` matches `"gpt-4o"` → billed **2.5/10.0/1.25**, canonical **0.15/0.60/0.075** → **16.7× overcharge** (live default chat path).
- `o3` matches `"o3"` → 15/60/7.5 vs canonical 2/8/0.5 → **7.5×**.
- `o4-mini` matches `"o4"` → 15/60/7.5 vs canonical 1.1/4.4/0.275 → **13.6×**.
- `gpt-5-pro` matches `"gpt-5"` → 1.25/10/0.125 vs canonical 15/120 → **12× undercharge**.
- `gemini-2.5-flash` matches `"gemini"` → 1.25/5/0.3125 vs canonical 0.3/2.5/0.03 → **4.2×**.
- `claude-opus-5` matches `"claude-opus"` → 15/75/1.5 vs canonical 5/25/0.5 → **3×**.
- `claude-haiku-4.5` matches `"claude-haiku"` → 0.8/4/0.08 vs canonical 1/5/0.1 → **20% under**.

Three rules (`o1`, `o3`, `o4` at lines 29-40) are byte-identical duplicates.

**Before** (`config/catalogs/model_pricing.json:1-51`, abridged):

```json
{
  "_comment": "Config-driven pricing/free markers for phoenix-core::cost. Rules are evaluated in order; first match wins. Values mirror the catalog's public pricing metadata, not code heuristics.",
  "fallback": { "input_per_million": 3.0, "output_per_million": 15.0, "cache_read_per_million": 3.0 },
  "families": [
    { "contains": "claude-opus",  "cost": {... 15.0/75.0/1.5 ...} },
    { "contains": "claude-sonnet","cost": {... 3.0/15.0/0.3 ...} },
    { "contains": "claude-haiku", "cost": {... 0.8/4.0/0.08 ...} },
    { "contains": "gpt-5",       "cost": {... 1.25/10.0/0.125 ...} },
    { "contains": "gpt-4o",      "cost": {... 2.5/10.0/1.25 ...} },
    { "contains": "o1",          "cost": {... 15.0/60.0/7.5 ...} },
    { "contains": "o3",          "cost": {... 15.0/60.0/7.5 ...} },
    { "contains": "o4",          "cost": {... 15.0/60.0/7.5 ...} },
    { "contains": "gpt-3.5",     "cost": {... 0.5/1.5/0.5 ...} },
    { "contains": "gemini",      "cost": {... 1.25/5.0/0.3125 ...} }
  ],
  "free_markers": ["ollama", "llama.cpp", "lmstudio", "lm-studio", ":free", "/free", "-local", "local-"]
}
```

**After** (full replacement — this file becomes generated; the values shown are the corrected entries requested, derived verbatim from `canonical_models.json`):

```json
{
  "_comment": "GENERATED — do not edit by hand. Source: config/catalogs/canonical/canonical_models.json. Match is EXACT canonical id; substring matching is forbidden because 'gpt-4o' swallowed 'gpt-4o-mini' and 'gpt-5' swallowed 'gpt-5-pro'.",
  "schema": "phoenix.model-pricing/v2",
  "match": "exact-canonical-id",
  "source": {
    "file": "config/catalogs/canonical/canonical_models.json",
    "sha256": "<filled by scripts/gen-model-pricing.mjs>",
    "model_count": 8874
  },
  "fallback": {
    "input_per_million": 3.0,
    "output_per_million": 15.0,
    "cache_read_per_million": 3.0,
    "cache_write_per_million": 3.0
  },
  "pricing": {
    "openai/gpt-4o-mini":  { "input_per_million": 0.15,  "output_per_million": 0.6,   "cache_read_per_million": 0.075 },
    "openai/gpt-5":        { "input_per_million": 1.25,  "output_per_million": 10.0,  "cache_read_per_million": 0.125 },
    "openai/gpt-5-pro":    { "input_per_million": 15.0,  "output_per_million": 120.0 },
    "openai/o3":           { "input_per_million": 2.0,   "output_per_million": 8.0,   "cache_read_per_million": 0.5 },
    "openai/o3-mini":      { "input_per_million": 1.1,   "output_per_million": 4.4,   "cache_read_per_million": 0.55 },
    "openai/o3-pro":       { "input_per_million": 20.0,  "output_per_million": 80.0 },
    "openai/o4-mini":      { "input_per_million": 1.1,   "output_per_million": 4.4,   "cache_read_per_million": 0.275 },
    "google/gemini-2.5-flash": { "input_per_million": 0.3, "output_per_million": 2.5, "cache_read_per_million": 0.03 },
    "google/gemini-2.5-pro": {
      "input_per_million": 1.25, "output_per_million": 10.0,
      "cache_read_per_million": 0.125,
      "tiers": [
        { "above_input_tokens": 200000, "input_per_million": 2.5,
          "output_per_million": 15.0, "cache_read_per_million": 0.25 }
      ]
    },
    "anthropic/claude-opus-4.5": { "input_per_million": 5.0, "output_per_million": 25.0, "cache_read_per_million": 0.5, "cache_write_per_million": 6.25 },
    "anthropic/claude-opus-4.6": { "input_per_million": 5.0, "output_per_million": 25.0, "cache_read_per_million": 0.5, "cache_write_per_million": 6.25 },
    "anthropic/claude-opus-4.7": { "input_per_million": 5.0, "output_per_million": 25.0, "cache_read_per_million": 0.5, "cache_write_per_million": 6.25 },
    "anthropic/claude-opus-4.8": { "input_per_million": 5.0, "output_per_million": 25.0, "cache_read_per_million": 0.5, "cache_write_per_million": 6.25 },
    "anthropic/claude-opus-5":   { "input_per_million": 5.0, "output_per_million": 25.0, "cache_read_per_million": 0.5, "cache_write_per_million": 6.25 },
    "anthropic/claude-opus-5.5": { "input_per_million": 4.0, "output_per_million": 20.0, "cache_read_per_million": 0.2, "cache_write_per_million": 5.0 },
    "anthropic/claude-haiku-4.5": { "input_per_million": 1.0, "output_per_million": 5.0, "cache_read_per_million": 0.1, "cache_write_per_million": 1.25 },
    "anthropic/claude-haiku-5.5": {
      "input_per_million": 0.1, "output_per_million": 0.5,
      "cache_read_per_million": 0.01, "cache_write_per_million": 0.125,
      "tiers": [
        { "above_input_tokens": 100000, "input_per_million": 0.5,
          "output_per_million": 2.5, "cache_read_per_million": 0.05, "cache_write_per_million": 0.625 }
      ]
    }
  },
  "free_canonical_ids": [
    "<generated: ids explicitly marked free in canonical catalog / :free gateway ids>"
  ]
}
```

**Value provenance (exact canonical lines):**

| Canonical id | Input / output / cache_read (/ cache_write) | Source lines |
|---|---|---|
| `openai/gpt-4o-mini` | 0.15 / 0.6 / 0.075 | `canonical_models.json:201594-201623` |
| `openai/gpt-5` | 1.25 / 10.0 / 0.125 | `:201625-201660` |
| `openai/gpt-5-pro` | 15.0 / 120.0 / — | `:201737-201767` |
| `openai/o3` | 2.0 / 8.0 / 0.5 | `:202923-202957` |
| `openai/o3-mini` | 1.1 / 4.4 / 0.55 | `:202960-202992` |
| `openai/o3-pro` | 20.0 / 80.0 / — | `:202995-203027` |
| `openai/o4-mini` | 1.1 / 4.4 / 0.275 | `:203030-203063` |
| `google/gemini-2.5-flash` | 0.3 / 2.5 / 0.03 | `:94236-94267` |
| `google/gemini-2.5-pro` | 1.25 / 10.0 / 0.125 + 2.5/15/0.25 above 200k | `:94365-94405` |
| `anthropic/claude-opus-4.5 … 5` | 5.0 / 25.0 / 0.5 / 6.25 | `:36025-36224` |
| `anthropic/claude-opus-5.5` | 4.0 / 20.0 / 0.2 / 5.0 | `:36226-36264` |
| `anthropic/claude-haiku-4.5` | 1.0 / 5.0 / 0.1 / 1.25 | `:35942-35972` |
| `anthropic/claude-haiku-5.5` | 0.1 / 0.5 / 0.01 / 0.125 + tier | `:35975-36021` |

**Gate:** generator writes every canonical id with a usable `cost`; CI asserts `set(keys(pricing)) == {canonical ids with cost}` and fails on any `contains`/`families`/`free_markers` key.

### 2.2 P1 — `crates/kernel/phoenix-core/src/cost.rs:26-32,55-67`: substring matcher → exact-id lookup

**Before** (`:16-20`, `:26-32`, `:55-67`):

```rust
#[derive(Debug, Deserialize)]
struct ModelFamily {
    contains: String,
    cost: ModelCost,
}
fn catalog() -> &'static PricingCatalog {
    static CATALOG: OnceLock<PricingCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        parse_catalog(include_str!("../../../../config/catalogs/model_pricing.json"))
            .expect("the checked-in model pricing catalog must be valid")
    })
}
pub fn model_cost(model: &str) -> ModelCost {
    let id = model.to_ascii_lowercase();
    if is_free_model(&id) { return ModelCost::FREE; }
    let catalog = catalog();
    for family in &catalog.families {
        if id.contains(&family.contains) { return family.cost; }
    }
    catalog.fallback
}
```

**After** (same line ranges; the struct and lookup become keyed; `ModelCost` stays the public value type):

```rust
use std::collections::{HashMap, HashSet};

#[derive(Debug, Deserialize)]
struct PricingCatalog {
    schema: String,                                   // must equal "phoenix.model-pricing/v2"
    fallback: ModelCost,
    #[serde(default)]
    pricing: HashMap<String, ModelCost>,              // exact canonical id -> cost
    #[serde(default)]
    free_canonical_ids: HashSet<String>,              // exact ids, no substring markers
}

fn catalog() -> &'static PricingCatalog {
    static CATALOG: OnceLock<PricingCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let parsed = parse_catalog(include_str!("../../../../config/catalogs/model_pricing.json"))
            .expect("the checked-in model pricing catalog must be valid");
        assert_eq!(parsed.schema, "phoenix.model-pricing/v2", "regenerate model_pricing.json");
        parsed
    })
}

/// Prices by **canonical id**. Callers must map Phoenix ids/aliases/upstream
/// names to canonical ids before calling this (see `canonical::map_to_canonical_model`).
#[must_use]
pub fn model_cost_for_canonical(canonical_id: &str) -> ModelCost {
    if is_free_model(canonical_id) {
        return ModelCost::FREE;
    }
    catalog()
        .pricing
        .get(canonical_id)
        .copied()
        .unwrap_or(catalog().fallback)
}

#[deprecated(note = "pass a canonical id; use model_cost_for_canonical")]
#[must_use]
pub fn model_cost(model: &str) -> ModelCost {
    model_cost_for_canonical(model)
}
```

`:80-86` also changes from `id.contains(marker)` to `free_canonical_ids.contains(id)`; provider-based free handling in `model_cost_for` (`:73-78`, Ollama → FREE) stays.

**Test updates required** (same file, existing tests at `:176-242` currently encode the buggy semantics):

- `:196-200` `a_known_model_has_its_own_price`: use `openai/gpt-4o-mini` and assert 0.15/0.60/0.075 (currently asserts the `claude-sonnet` family 3/15).
- `:225-230` `only_unambiguous_markers_make_a_name_free`: replace substring expectations with exact `free_canonical_ids` expectations; keep the Ollama-provider case.
- `:233-242` cache multipliers: use canonical ids with explicit `cache_read`/`cache_write` (`anthropic/claude-opus-5`, `openai/gpt-4o-mini`) instead of deriving `input/10` and `input/2` from substrings.
- Add regression tests: `gpt-4o-mini != gpt-4o price`, `gpt-5-pro != gpt-5 price`, `claude-opus-5.5 != claude-opus-5 price`.

### 2.3 P2 — collapse `default_model` to `Config.default_model` + `Config::default_model_id()`

**Root cause:** `phoenix-config/src/lib.rs:2094-2100` validates `default_model` by exact membership in `self.models[].id`, while `:4531-4540` resolves aliases. An alias-valued default (`chat`) fails validation but works at resolution. `:1599-1605` silently rewrites the field to an id, hiding the disagreement; `:4072-4087` auto-invents a default from tags, a third source.

**Patch A — validator `crates/kernel/phoenix-config/src/lib.rs:2094-2100`:**

```rust
// before
if let Some(ref default) = self.default_model {
    if !self.models.iter().any(|m| m.id == *default) {
        errs.push(ValidationError {
            path: "default_model".into(),
            message: format!("default model `{default}` not found in models list"),
        });
    }
}
// after
if let Some(default) = self.default_model.as_deref() {
    if self.default_model_id().is_none() {
        errs.push(ValidationError {
            path: "default_model".into(),
            message: format!(
                "default model `{default}` is neither a configured id nor a declared alias (configured: {})",
                self.configured_model_ids().join(", ")
            ),
        });
    }
}
```

**Patch B — one resolver at `:4518-4540`:**

```rust
// before
pub fn resolve_model_id(&self, name: &str) -> Option<String> { /* id then alias scan */ }
pub fn default_model_id(&self) -> Option<&str> { /* duplicate id then alias scan */ }

// after
pub fn resolve_model_id(&self, name: &str) -> Option<String> {
    self.resolve_model_id_ref(name).map(str::to_string)
}

/// The ONE resolver. Id wins; otherwise the unique declared alias wins.
pub fn default_model_id(&self) -> Option<&str> {
    let name = self.default_model.as_deref()?;
    self.resolve_model_id_ref(name)
}

fn resolve_model_id_ref(&self, name: &str) -> Option<&str> {
    if let Some(model) = self.models.iter().find(|model| model.id == name) {
        return Some(model.id.as_str());
    }
    self.models
        .iter()
        .find(|model| model.aliases.iter().any(|alias| alias == name))
        .map(|model| model.id.as_str())
}
```

**Patch C — stop mutating the source value at `:1599-1605`:**

```rust
// before
if let Some(resolved) = self.default_model.as_deref().and_then(|name| self.resolve_model_id(name)) {
    self.default_model = Some(resolved);
}
// after
// Keep the operator's literal value (id or alias). All readers must call
// `default_model_id()`; diagnostics then report the value the operator wrote.
let _ = self.default_model_id();
```
(If a caller needs the resolved id for persistence, it calls `default_model_id()` explicitly; no hidden rewrite.)

**Patch D — remove the third source at `:4072-4087`:** delete the "pick a chat-tagged model when `default_model` is missing" block. `phoenix doctor` reports "no default model configured" instead of inventing one. Keep `apply_local_provider` (`:4596-4598`) but have it set `default_model` only through the same resolver check.

**Patch E — update every reader to `default_model_id()`** (non-exhaustive, highest value first):

- `crates/hosts/phoenix-api/src/lib.rs:1624,1736,1756,1796`
- `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs:857,912`; `plan_mode.rs:897`
- `crates/hosts/phoenix-api-execution/src/parity_compat.rs:42`
- `crates/hosts/phoenix-api-integrations/src/command_handlers_fleet.rs:1718,1906,2221,2226`
- `crates/hosts/phoenix-host-composition/src/lib.rs:129,145,450`
- `crates/hosts/phoenix-cli/src/config/models.rs:7-13`; `ops/exec.rs:96`; `ops/doctor.rs:202,387-402`; `server/serve.rs:315,396,557,616,1055`; `server/superagent_runtime.rs:233`; `server/app_server.rs:217`; `server/acp.rs:30`; `commands/tui_adapter.rs:66,148`; `cognitive/memory.rs:323,343`; `cognitive/harness.rs:273,435-442`
- `crates/hosts/phoenix-api-evolution/src/evolution/evolution.rs:160` (evolution fallback should use the resolver too)
- Keep `Config.default_model: Option<String>` as the raw pointer field; **the alias/id ambiguity is resolved once, in `default_model_id()`**.

**Patch F — sync tracked templates:**

```diff
--- a/phoenix.toml.example
+++ b/phoenix.toml.example
@@ -1,1 +1,1 @@
-default_model = "default-chat"
+default_model = "default-chat"   # Phoenix id; aliases are accepted but resolved via default_model_id()
@@ -905,1 +905,1 @@
-model = "gpt-4o-mini"
+model = "openai/gpt-4o-mini"     # canonical id from canonical_models.json
@@ -1008,1 +1008,1 @@
-eval_model = "nemotron"
+eval_model = "default-chat"      # the only [[models]] entry in this file (was undefined)
```
```diff
--- a/deploy/phoenix.production.toml
+++ b/deploy/phoenix.production.toml
@@ -4,1 +4,1 @@
-default_model = "default-chat"
+default_model = "default-chat"   # pointer only; identity is in config/models.yaml
@@ -46,1 +46,1 @@
-base_url = "https://api.openai.com"
+base_url = "https://api.openai.com/v1"   # canonical provider_metadata endpoint
@@ -52,1 +52,1 @@
-model = "gpt-4.1-mini"
+model = "openai/gpt-4.1-mini"   # canonical id; no inline prices
```
`llm.example.yaml` needs no `default_model` change at `:188` (`chat` is a valid Phoenix id in that file) but its `pricing:` blocks at `:101-104` must be deleted once the operator-profile loader is live (stage 5).

### 2.4 P3 — 110 hardcoded inference URLs → `phoenix_inference_base_url()`

**Evidence:** `models_generated.rs` contains exactly **110** occurrences of `base_url: "https://api.pinference.ai/api/v1"` (verified by `Select-String -AllMatches`), at lines 761, 795, 829, …, 3880. The resolver already exists at `phoenix-models/src/model_catalog/phoenix_inference.rs:17-49`.

**Layering constraint:** `phoenix-ai-types` cannot depend on `phoenix-models` (models depends on ai-types/agent-ai). Therefore the resolver must live in a lower crate and be **re-exported**, not copied.

**Patch A — move resolver to `crates/contracts/phoenix-provider-contracts/src/endpoint.rs` (new file, content shown):**

```rust
//! Single source of truth for the bundled Phoenix Inference endpoint.
pub const PHOENIX_INFERENCE_BASE_URL_FALLBACK: &str = "https://api.pinference.ai/api/v1";
pub const PHOENIX_INFERENCE_BASE_URL_ENV: &str = "PHOENIX_INFERENCE_BASE_URL";

#[must_use]
pub fn phoenix_inference_base_url() -> String {
    std::env::var(PHOENIX_INFERENCE_BASE_URL_ENV)
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| PHOENIX_INFERENCE_BASE_URL_FALLBACK.to_string())
}
```
Re-export it in `phoenix-provider-contracts/src/lib.rs`; add `phoenix-provider-contracts.workspace = true` to `phoenix-ai-types/Cargo.toml` and to `phoenix-core/Cargo.toml` (no cycle: provider-contracts depends on neither).

**Patch B — `phoenix-models/src/model_catalog/phoenix_inference.rs:17-49` becomes a shim:**

```rust
// before: constants + base_url_from() + pub fn phoenix_inference_base_url() -> String
// after:
pub use phoenix_provider_contracts::endpoint::{
    phoenix_inference_base_url, PHOENIX_INFERENCE_BASE_URL,
    PHOENIX_INFERENCE_BASE_URL_ENV, PHOENIX_INFERENCE_BASE_URL_FALLBACK,
};
```
All 34 call sites in this file (`:371,530,639,649,658,673` and tests) keep working unchanged.

**Patch C — generated file, all 110 occurrences (apply with generator, do not hand-edit):**

```diff
--- a/crates/plugins/agents/phoenix-ai-types/src/models_generated.rs
+++ b/crates/plugins/agents/phoenix-ai-types/src/models_generated.rs
@@ -28,1 +28,2 @@
-    base_url: &'static str,
+    base_url: &'static str, // "" for provider "phoenix-inference": resolved at catalog boundary
@@ -761,1 +761,1 @@
-        base_url: "https://api.pinference.ai/api/v1",
+        base_url: "", // generator emits PHOENIX_INFERENCE_BASE_URL_SENTINEL
@@ -795,1 +795,1 @@
-        base_url: "https://api.pinference.ai/api/v1",
+        base_url: "", // generator emits PHOENIX_INFERENCE_BASE_URL_SENTINEL
... (identical change at all 110 lines: 761, 795, 829, 862, 895, 928, 961, 994, 1027,
     1060, 1093, 1126, 1159, 1192, 1218, 1244, 1277, 1310, 1343, 1376, 1409, 1442,
     1475, 1508, 1541, 1575, 1608, 1642, 1676, 1710, 1744, 1778, 1804, 1830, 1856,
     1882, 1908, 1942, 1976, 2009, 2035, 2061, 2094, 2120, 2146, 2179, 2212, 2246,
     2279, 2312, 2345, 2371, 2397, 2423, 2449, 2475, 2509, 2543, 2577, 2610, 2643,
     2677, 2710, 2743, 2776, 2809, 2843, 2876, 2906, 2939, 2972, 3005, 3038, 3071,
     3104, 3138, 3172, 3206, 3239, 3272, 3298, 3324, 3357, 3383, 3409, 3435, 3461,
     3495, 3521, 3547, 3580, 3613, 3646, 3679, 3712, 3746, 3779, 3813, 3847, 3880)
```
The upstream generator source is **not present in this repository** (searched: no Rust or script file emits `RAW_MODELS`). Change its template, regenerate, and add a CI check: `git grep -n '"https://api.pinference.ai/api/v1"' -- crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` must return **zero** results (the fallback constant lives only in `phoenix-provider-contracts/src/endpoint.rs`).

**Patch D — resolve at the catalog boundary, `phoenix-models/src/model_catalog/chain.rs:86-88`:**

```rust
// before
let templates = PinnedTemplates::from_compiled();
let compiled = Arc::new(transports::compiled_models().to_vec());
// after
let templates = PinnedTemplates::from_compiled();
let mut compiled = transports::compiled_models().to_vec();
for model in compiled.iter_mut().filter(|m| m.provider == "phoenix-inference") {
    model.base_url = phoenix_base_url.to_string();
}
let compiled = Arc::new(compiled);
```
This is safe because `compiled_models()` is cloned here; the `LazyLock` static is never mutated and no env value is frozen at first access.

**Patch E — relax the bundled-catalog base-url filter, `phoenix-models/src/model_catalog/bundled.rs:84-92`:**

```diff
-            || model.base_url.as_str() != phoenix_base_url
+            || !(model.base_url.is_empty() || model.base_url == phoenix_base_url)
```
Without this change, replacing the literals with `""` would silently drop all 110 bundled inference entries from `load_bundled_models_with_base_url`.

**Patch F — `phoenix-models/src/model_catalog/transports.rs:7-17`:** document that `compiled_models()` returns unresolved sentinels for `provider == "phoenix-inference"`; add `debug_assert!` in `compiled_transport_tuples()` (it already skips that provider at `:25-27`). Update the count tests at `phoenix_inference.rs:794-802` (`compiled.len() - 110 + 3`) to assert resolved URLs after boundary rewrite.

### 2.5 P4 — one cost math owner: `phoenix-provider-contracts::cost` + `canonical::Pricing`

Current owners (five):

| # | Site | Duplicated behaviour |
|---|---|---|
| 1 | `crates/plugins/agents/phoenix-ai-types/src/models.rs:16-44` | `calculate_cost_values` |
| 2 | `crates/contracts/phoenix-provider-contracts/src/cost.rs:80-115,129-192` | breakdown + Anthropic cache blend + BYOK scaling |
| 3 | `crates/contracts/phoenix-provider-contracts/src/canonical/model.rs:78-110` | `Pricing::estimate_cost` with tiers |
| 4 | `crates/kernel/phoenix-core/src/cost.rs:34-107` | `ModelCost`, `price_usage`, `RunCost` |
| 5 | `config/catalogs/model_pricing.json` | rates (fixed in §2.1) |

Plus verbatim Anthropic cache logic at `phoenix-ai-types/src/cache_pricing.rs:5-69` (signatures already drifted from `cost.rs:11-13,129-192`).

**Decision:** `phoenix-provider-contracts` is the single math owner.
- `canonical::Pricing` (`canonical/model.rs:36-111`) is the **rate type** and the only tier-aware estimator.
- `cost.rs` keeps `CostRates`, `TokenCounts`, `CostBreakdown`, `per_million`, `calculate_cost_values`, `reported_cost`, `scale_to_reported_cost`, and the three Anthropic cache multipliers. Delete `cache_pricing.rs` and re-export from `phoenix-ai-types`.
- `phoenix-core::cost` becomes an adapter/re-export; `ModelCost` aliases `CostRates`; `price_usage` converts `crate::model::Usage` → `TokenCounts` and delegates to `canonical::Pricing::estimate_cost`.
- Unify the cache fallback policy explicitly: **missing `cache_read`/`cache_write` rate uses `input` rate** (already `canonical/model.rs:90,94`); today `phoenix-core` uses 0 for cache writes. This is a deliberate behaviour change — gate it with the existing tests updated and a before/after cost report on 20 representative models.

**Proposed patch — `crates/kernel/phoenix-core/src/cost.rs:34-107` (shape only; adapter code):**

```rust
pub use phoenix_provider_contracts::cost::CostRates as ModelCost;
pub use phoenix_provider_contracts::cost::RunCostCompat as RunCost; // or keep RunCost here, delegating

/// Adapter: core::model::Usage -> provider-contracts TokenCounts -> canonical Pricing.
pub fn price_usage_from_pricing(usage: &Usage, pricing: &phoenix_provider_contracts::canonical::Pricing) -> Option<f64> {
    if let Some(reported) = usage.reported_cost_usd {
        return (reported.is_finite() && reported >= 0.0).then_some(reported);
    }
    let tokens = phoenix_provider_contracts::cost::TokenCounts {
        input: usage.input_tokens,
        output: usage.output_tokens,
        cache_read: usage.cached_input_tokens.unwrap_or(0),
        cache_write: 0,
    };
    pricing.estimate_cost(&tokens.into()).filter(|v| v.is_finite() && *v >= 0.0)
}
```
`RunCost::from_usd`/`add`/`format_usd` and the "invalid amount is unknown, never zero" semantics at `:110-170,302-324` are preserved exactly; they are the good part of this module and must not be lost in the merge.

**Re-export chain:** `phoenix-provider-contracts::cost` → `phoenix-core::cost` (adapter) → `phoenix-ai-types::models`/`cache_pricing` (shim) → `phoenix-models` + all provider adapters. Add a CI check that `price_usage` appears exactly once as a function definition across `crates/`.

### 2.6 P5 — provider catalogs become thin overlays keyed by canonical id

**Exact JSON shape proposal** (`config/catalogs/providers/v2/` after migration; shown using `zai.json` as the example):

**Before** (`config/catalogs/providers/zai.json:1-44`) — contains `name`, `engine`, `display_name`, `description`, `api_key_env`, `base_url`, `env_vars`, `catalog_provider_id`, `model_doc_link`, `preserves_thinking`, `emit_clear_thinking`, 13 models with free-form `name`/`context_limit`, `supports_streaming`, `setup.aliases` including the colliding `zhipu`.

**After:**

```json
{
  "schema": "phoenix.provider-overlay/v2",
  "provider": "zai",
  "canonical_provider": "zai",
  "canonical_source": "config/catalogs/canonical/provider_metadata.json#/id/zai",
  "wire_protocol": "anthropic",
  "overrides": {
    "display_name": "Z.AI",
    "base_url": "${ZAI_BASE_URL}",
    "api_key_env": ["ZHIPU_API_KEY"],
    "preserves_thinking": true,
    "emit_clear_thinking": true,
    "model_doc_link": "https://docs.z.ai/devpack/tool/phoenix"
  },
  "env_vars": [
    {
      "name": "ZAI_BASE_URL",
      "required": false,
      "secret": false,
      "default": "https://api.z.ai/api/anthropic",
      "description": "Z.AI Anthropic-compatible API base URL (wire_protocol=anthropic)."
    }
  ],
  "model_refs": [
    { "canonical_id": "zai/glm-5.3",      "wire_name": "glm-5.3",      "cap_overrides": { "context_limit": 1000000, "reasoning": true } },
    { "canonical_id": "zai/glm-5.3-flash","wire_name": "glm-5.3-flash","cap_overrides": { "context_limit": 1000000, "reasoning": true } },
    { "canonical_id": "zai/glm-5.2",      "wire_name": "glm-5.2" },
    { "canonical_id": "zai/glm-5.1",      "wire_name": "glm-5.1",      "cap_overrides": { "context_limit": 200000 } }
  ],
  "aliases": ["z.ai"],
  "dynamic_models": false,
  "setup": {
    "category": "model",
    "setup_method": "single_api_key",
    "group": "additional",
    "docs_url": "https://docs.z.ai/devpack/tool/phoenix"
  }
}
```

**Rules enforced by `config-schema-check.mjs` + a new Rust validator:**

1. `canonical_provider` must exist in `provider_metadata.json`; `aliases` must be globally unique and must not equal any provider id.
2. `model_refs[].canonical_id` must exist in `canonical_models.json`. Duplicate Phoenix ids across overlays are rejected; duplicate **canonical ids** pointing at different wire names/context limits are reported as conflicts (fixes `deepseek-v4-pro` ×7 with 128k→1,048,576; `glm-5.1` ×6; `openai/gpt-oss-120b` ×5 with free vs $1.62/$6.48; `claude-haiku-4.5` ×3 with 0.8/4 vs 1/5).
3. No `input_token_cost` / `output_token_cost` / `cost` / `pricing` keys (fixes `scaleway.json:12-14`). Overrides may only add: `wire_name`, `engine`, `cap_overrides` with an inline `reason:` string, `enabled`.
4. `api_key_env` must equal or be a subset of `provider_metadata.json#/env`. Concrete fixes: `friendli.json:6` `FRIENDLI_API_KEY` → `FRIENDLI_TOKEN`; `scaleway.json:6` `SCW_SECRET_KEY` → `SCALEWAY_API_KEY`; `zai_coding_plan.json:6` → `ZHIPU_API_KEY`.
5. `base_url` may only be present when it is a deliberate wire-protocol variant (as for `zai` anthropic vs paas/v4); otherwise derived from `api`. `scaleway.json:7` full `/chat/completions` URL is removed.

---

## 3. Proposed diffs for tracked templates, and operator-only changes

### 3.1 Tracked templates (proposed — not applied)

```diff
--- a/phoenix.toml.example
+++ b/phoenix.toml.example
@@ -1 +1 @@
-default_model = "default-chat"
+default_model = "default-chat"            # pointer; resolved once by Config::default_model_id()
@@ -16,8 +16,8 @@
 [llm]
 enabled = false
-file = "llm.yaml"
-# profile = "default"
+file = "config/models.yaml"               # stage 5; until then "llm.yaml" still works
+profile = "default"                       # single switch, PHOENIX_LLM_PROFILE overrides
@@ -905 +905 @@
-model = "gpt-4o-mini"
+model = "openai/gpt-4o-mini"              # canonical id; no inline pricing
@@ -1008 +1008 @@
-eval_model = "nemotron"
+eval_model = "default-chat"               # must name a [[models]] entry defined in this file

--- a/llm.example.yaml
+++ b/llm.example.yaml
@@ -96,13 +96,7 @@
   chat:
     provider: openrouter
     model: openai/gpt-4o-mini
     display_name: "GPT-4o mini via OpenRouter"
     aliases: [default, main]
     context_window: 128000
     max_output_tokens: 4096
-    pricing:
-      input_per_million: 0.15
-      output_per_million: 0.60
-      cached_input_per_million: 0.075
+    # pricing is authoritative in canonical_models.json — do not restate it here
@@ -188 +188 @@
-    default_model: chat
+    default_model: chat                   # Phoenix id; resolver accepts aliases too

--- a/deploy/phoenix.production.toml
+++ b/deploy/phoenix.production.toml
@@ -4 +4 @@
-default_model = "default-chat"
+default_model = "default-chat"            # only pointer; profile owns identity
@@ -46 +46 @@
-base_url = "https://api.openai.com"
+base_url = "https://api.openai.com/v1"    # matches provider_metadata.json#/openai/api
@@ -52 +52 @@
-model = "gpt-4.1-mini"
+model = "openai/gpt-4.1-mini"             # canonical id; remove all inline cost values
```

Add a tracked `config/schema/models.schema.json` implementing §1.4 and fix the two missing schemas referenced by validators (`config/schema/endpoints.schema.json`, `config/schema/llm.schema.json`) — currently validators point at files that do not exist.

### 3.2 ⚠ OPERATOR TO APPLY MANUALLY — live gitignored config (NOT modified by this design pass)

The following changes are for the operator, in `phoenix.toml`, `llm.yaml`, `.phoenix-agent-run.toml` and `.env`. **No change below was applied.**

**A. `nemotron` id collision (C3).** Two files use the same Phoenix id for different upstream models with a 32× cap difference. Keep one id per model:

```diff
--- a/phoenix.toml   (LIVE, gitignored — MANUAL)
+++ b/phoenix.toml
@@ -84,1 +84,1 @@
 id = "nemotron"
@@ -86,1 +86,1 @@
-model = "nvidia/nemotron-3.5-lightning:free"
+model = "nvidia/nemotron-3-ultra-550b-a55b:free"   # OR rename the id; see below
@@ -98,1 +98,1 @@
-id = "nemotron-ultra"
+id = "nemotron-lightning"                          # unique id for the 3.5 lightning model
@@ -100,1 +100,1 @@
-model = "nvidia/nemotron-3-ultra-550b-a55b:free"
+model = "nvidia/nemotron-3.5-lightning:free"
```
Safer alternative (no upstream swap): keep `phoenix.toml:84-92` as-is and **rename the id in `.phoenix-agent-run.toml:31`** from `nemotron` to `nemotron-ultra` (the model at `:33` is already defined as `nemotron-ultra` in `phoenix.toml:98-103`), and change its `default_model` at `:1` accordingly. Also raise `.phoenix-agent-run.toml:34` `max_output_tokens = 128` to `4096` to match `phoenix.toml:103` — 128 truncates both reasoning and answer.

**B. `eval_model` references an undefined model (C4).**

```diff
--- a/phoenix.toml   (LIVE, gitignored — MANUAL)
+++ b/phoenix.toml
@@ -982,1 +982,1 @@
-eval_model = "nemotron"
+eval_model = "nemotron-ultra"          # must equal an id in [[models]]; pick after (A)
```
`optimizer_model`/`judge_model` may stay `""` (they inherit `eval_model`). Apply the same rule to `phoenix.toml.example:1008` (tracked; §3.1).

**C. Base URL `/v1` normalization (H2).**

```diff
--- a/phoenix.toml   (LIVE, gitignored — MANUAL)
+++ b/phoenix.toml
@@ -39,1 +39,1 @@
-base_url = "https://openrouter.ai/api"
+base_url = "https://openrouter.ai/api/v1"
```
`ovh` at `:29` is already correct (`.../v1`). Do **not** append `/v1` to OVH again. `profiles.toml:97` and `config/catalogs/models.yaml:157` already use `/api/v1`.

**D. `max_output_tokens` (five values: 128/512/1024/4096/16384-65536).**

```diff
--- a/phoenix.toml   (LIVE, gitignored — MANUAL)
+++ b/phoenix.toml
@@ -92,1 +92,1 @@
-max_output_tokens = 4096                # keep: reasoning + answer share this budget
@@ -103,1 +103,1 @@
-max_output_tokens = 4096                # keep
--- a/.phoenix-agent-run.toml (LIVE — MANUAL)
+++ b/.phoenix-agent-run.toml
@@ -34,1 +34,1 @@
-max_output_tokens = 128
+max_output_tokens = 4096
--- a/llm.yaml   (LIVE, gitignored — MANUAL)
+++ b/llm.yaml
@@ -34,1 +34,1 @@
-  max_output_tokens: 1024
+  max_output_tokens: 4096              # align the default profile with phoenix.toml once [llm] is enabled
```
Do not raise any cap above the canonical `limit.output` for that model (e.g. `openai/gpt-4o-mini` = 16,384).

**E. Pricing / default-model conflict (C1, C6).**

```diff
--- a/llm.yaml   (LIVE, gitignored — MANUAL)
+++ b/llm.yaml
@@ -64,67 +64,67 @@
-      pricing:                       # DELETE: never restate prices in operator YAML
-        input_per_million: 0.15
-        output_per_million: 0.60
+      # pricing comes from canonical_models.json (0.15 / 0.60 / 0.075)
@@ -84,1 +84,1 @@
-    default_model: chat
+    default_model: chat                # keep only if phoenix.toml:3 is changed to "chat"
```
Choose exactly one `default_model` value across `phoenix.toml:3` (`nemotron`), `.phoenix-agent-run.toml:1` (`nemotron`), `llm.yaml:84` (`chat`), `llm.example.yaml:188` (`chat`), `phoenix.toml.example:1` (`default-chat`) and `deploy/phoenix.production.toml:4` (`default-chat`). Loader `apply_llm_file` (`phoenix-config/src/lib.rs:3044-3060`) rejects disagreement when `[llm].enabled = true`, so either (a) set `phoenix.toml:3` to `chat` and keep the YAML profile, or (b) leave `[llm].enabled = false` and remove the `default_model` key from `llm.yaml`. Operator should pick (a) only after the loader is repaired (comment at `phoenix.toml:11-13`).

**F. `.env` (LIVE, gitignored — MANUAL).** No value changes are proposed. Note only that `OPENROUTER_API_KEY` is the sole active key; when the operator adds OpenAI/Anthropic keys, use the variable names from `provider_metadata.json` (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`), not ad-hoc names. Never place a value in `phoenix.toml`, `llm.yaml`, or any tracked template.

---

## 4. Staged rollout, gates, rollback, and adapter inventory

### Stage 0 — Baseline & guardrails (no behaviour change)

1. Run the existing gates: `scripts/check-endpoint-drift.ps1:120-127,192-194`, `scripts/config-schema-check.mjs`, `crates/kernel/phoenix-arch-tests/src/lib.rs` version tests. Record current costs for a fixed 20-model usage corpus.
2. Add **CI visibility for ignored live config**: a gate that reads the operator's local `phoenix.toml`/`llm.yaml` (in the operator's working tree, never committed) and compares model ids, base URLs, env names and default-model pointers to the tracked templates. Report drift as a warning in stage 0, an error in stage 5. This closes C5 without ever committing secrets.
3. Gate G0: baseline cost report and drift report saved as CI artifacts.

### Stage 1 — Canonical catalog authority

- Generate `model_pricing.json` from `canonical_models.json` (§2.1); add the generator and the `.zst` reproducibility check; regenerate `model_count` in `provider_metadata.json`.
- Add schema validation for canonical catalog invariants.
- **Gate G1:** every canonical id with a price has exactly one key in `model_pricing.json`; no `contains`/`families`/`free_markers` keys; `.zst` SHA matches; 46 stale `model_count`s resolved.
- **Rollback:** restore the previous generated `model_pricing.json` and `.zst` from git; no Rust changes yet, so behaviour returns exactly.

### Stage 2 — Exact-id cost lookup + one math owner (§2.2, §2.5)

- Land `phoenix-provider-contracts::cost` as owner, `canonical::Pricing` as rate type, shims in `phoenix-core` and `phoenix-ai-types`. Delete `cache_pricing.rs` duplicate.
- Update the affected unit tests; ship a cost-diff report for the 20-model corpus. Expected deltas: gpt-4o-mini **−94%**, o3/o4 **−87%**, gemini-flash **−76%**, claude-opus **−67%**, gpt-5-pro **+1100%** (correction of a 12× undercharge).
- **Gate G2:** all cost tests green; `price_usage` defined once; no `contains(` in `phoenix-core/src/cost.rs`; UI cost == persisted cost for the corpus.
- **Rollback:** revert the four crates; because data files from stage 1 are backward-incompatible with the old substring matcher, revert stage 1 artifacts in the same commit. Stages 1+2 are one atomic deployment unit.

### Stage 3 — One default-model resolver (§2.3)

- Land patches A–E; keep `Config.default_model` as raw pointer; all readers use `default_model_id()`.
- **Gate G3:** new tests: alias-valued default validates and resolves; undefined default rejects with a message containing the operator's literal value; no auto-invented default; `cargo test -p phoenix-config` (run by the implementing agent, not by this design pass) green; `phoenix doctor` reports zero "unknown default model" findings on the reference config.
- **Rollback:** revert `phoenix-config` and the reader call sites together; no config file changes required.

### Stage 4 — Endpoint literal elimination (§2.4)

- Add `endpoint.rs` in provider-contracts; convert `phoenix_inference.rs` to a re-export; regenerate `models_generated.rs`; patch `chain.rs` and `bundled.rs`.
- **Gate G4:** zero literal occurrences in `models_generated.rs`; resolver tests at `phoenix_inference.rs:632-673` still pass with env override, unset and blank values; bundled model count still 110 + pinned entry; setting `PHOENIX_INFERENCE_BASE_URL` changes every phoenix-inference model's `base_url` at the catalog boundary.
- **Rollback:** revert generator output and the three phoenix-models patches; the old literals restore offline behaviour.

### Stage 5 — Operator profile loader + overlays + CI (§1.4, §2.6)

- Add `config/models.yaml` schema and loader in `phoenix-config`; convert the 50 provider catalogs to v2 overlays; add `models.schema.json` and the missing `endpoints.schema.json`/`llm.schema.json`; turn the stage-0 drift gate into an error.
- Operator applies §3.2 manually at a scheduled window; set `[llm].enabled = true` only after `phoenix doctor` reports clean.
- **Gate G5:** no provider id/alias collision; no duplicate canonical-id definitions with conflicting caps; every env name resolves; live config drift gate green; cost corpus unchanged from stage 2; rollback plan rehearsed.
- **Rollback:** set `[llm].enabled = false` in live `phoenix.toml` (operator action) → legacy inline `[[providers]]`/`[[models]]` path resumes; revert tracked schema/overlay files from git. Keep stage 1–4 changes in place; they are config-format independent.

### 4.1 Every consumer needing an adapter (checklist)

| Consumer | Change needed |
|---|---|
| `crates/kernel/phoenix-config/src/lib.rs:78-79,94,2867-2909,2878-2890,3044-3060,3980,4072-4087,4448-4598` | load `config/models.yaml`; single resolver; remove auto-default; alias-aware validation |
| `crates/kernel/phoenix-config/src/catalog_loader.rs:20-108` | read overlays by canonical id; resolve endpoints from `provider_metadata.json` |
| `crates/kernel/phoenix-config/src/profile.rs:6-10,100,133-137` | profile schema v2; pointers instead of inline model facts |
| `crates/kernel/phoenix-core/src/cost.rs:26-32,55-67,80-107` | exact-id lookup; adapter to provider-contracts |
| `crates/contracts/phoenix-provider-contracts/src/canonical/model.rs:78-110`, `cost.rs:80-192`, `canonical.rs:7-14` | single math owner; `Pricing`/tier support; re-exports |
| `crates/plugins/agents/phoenix-ai-types/src/models.rs:16-44`, `cache_pricing.rs:5-69`, `models_generated.rs:28,761-3880,4381-4417` | cost shims; URL sentinel; generator template change |
| `crates/plugins/models/phoenix-models/src/metadata.rs:22-152`, `registry.rs:18-118`, `adapters/*.rs`, `router.rs:64`, `auxiliary.rs` | curated tables become generated lookups keyed by canonical id |
| `crates/plugins/models/phoenix-models/src/model_catalog/{chain,bundled,transports,phoenix_inference,pinning}.rs` | resolver boundary rewrite; sentinel-aware filters; cache freshness check |
| `crates/plugins/models/phoenix-model-providers/src/**` | fallback constants → canonical lookups; env names from provider metadata |
| `crates/hosts/phoenix-cli/src/ops/onboard.rs:14-72,325,394,435,545,573,635` | provider defaults (`gpt-4o-mini` etc.) → canonical ids; no inline prices |
| `crates/hosts/phoenix-cli/src/ops/doctor.rs:202,387-402` | validate via `default_model_id()`; new checks for alias collision, undefined eval_model, price drift |
| `crates/hosts/phoenix-cli/src/{config/models.rs,server/serve.rs,server/superagent_runtime.rs,server/app_server.rs,server/acp.rs,commands/tui_adapter.rs,cognitive/*}` | switch readers to `default_model_id()` |
| `crates/hosts/phoenix-api/src/lib.rs:1624,1736,1756,1796`, `phoenix-api-cognitive/*`, `phoenix-api-execution/*`, `phoenix-api-integrations/*`, `phoenix-host-composition/*`, `phoenix-api-evolution/*` | switch readers to `default_model_id()`; report resolved id in API payloads |
| `crates/plugins/evolution/**` (`evolution/config.rs:174-184`) | stop treating `default-chat` as an invalid sentinel; accept canonical ids |
| `scripts/config-schema-check.mjs` | validate new fields (`canonical_id`, `canonical_provider`, `api_key_env`, `wire_protocol`, `cap_overrides`), forbid price fields in YAML |
| `scripts/check-endpoint-drift.ps1:88-89,192-194` | add ignored-live-config drift gate; allow generated file only with zero literal URLs |
| `config/qa/config-schema.json`, `config/qa/mirror-manifest.json` / `mirror-triage.json` | extend schema; replace byte-identical mirrors with one generated manifest + derived triage view |

### 4.2 Explicit non-goals

- No live credential is rotated, read into CI, or committed.
- Toolchain pins (`config/versions.json`, `rust-toolchain.toml:20`, `Cargo.toml:398`, `frontend/package.json:6,9`) are already clean — untouched.
- Live provider pricing from upstream catalogs remains upstream authority; this plan only makes Phoenix's *copy* exact and generated.

---

## 5. Summary of guarantees

1. One writable home per fact (§1.1). Prices, endpoints, env names, and identities are never hand-maintained in two places.
2. Cost matching is exact by canonical id; substring matching is removed from both data (`model_pricing.json`) and code (`cost.rs`).
3. `default_model` has one raw field and one resolver; validation and resolution cannot disagree.
4. The 110 endpoint literals become one resolver in a lower crate with a single re-export; the catalog boundary applies it.
5. All five cost engines collapse to `phoenix-provider-contracts::cost` + `canonical::Pricing`, with adapters preserving "unknown stays unknown".
6. Provider catalogs are declarative overlays keyed by canonical ids, with uniqueness gates.
7. Every stage has a gate and a rollback; the operator-only changes are isolated in §3.2.

**No live configuration was modified by this design pass. No source or config file was edited. No `cargo` command was run. The sole artifact is `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md`.**
