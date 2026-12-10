# Runtime configuration specification (2026-12-06)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: **PROPOSED SPECIFICATION — not implemented, not verified.** This document
defines the executable contract for every runtime-configurable item in Phoenix.
It does not claim that any item below is live. The repository currently carries
a deep unverified Cargo queue, and no `cargo` command was run while writing this
spec.

Owner: runtime/config · Created: 2026-12-06

Related documents (read these; this spec cross-references them instead of
repeating them):

- Plan: `docs/superpowers/plans/2026-12-06-runtime-configuration-plan.md`
  (committed `81291f66`). Cited below as **Plan §N**.
- Read inventory: `docs/consolidation/audits/config-read-inventory.md`
  (committed `85bdb01c`). Cited below as **Inv ID** (for example `MC-07`).
- Repository constraints: root `AGENTS.md` (external SurrealDB only, no
  embedded engine; `phoenix.toml`, `.env` and `operator.toml` are read-only to
  tooling; evidence before success claims).

---

## 1. How to read this specification

### 1.1 Item IDs

| Prefix | Group | Inventory cross-reference |
|---|---|---|
| `RC-MC` | Model catalog | Inv §1 (`MC-*`) |
| `RC-PC` | Provider credentials | Inv §3 (`PC-*`) |
| `RC-OS` | Operator selections | Inv §2 (`OS-*`) |
| `RC-PL` | Plugins | Inv §4 (`PL-*`) |
| `RC-WS` | Workspace / UI | Inv §5, §7 (`WS-*`, `FF-*`) |
| `RC-SEC` | Security / policy | Inv §5 (`WS-*`, `SEC` fields of `Config`) |
| `RC-LIM` | Limits / scheduling / supervision | Inv §5 (`WS-*`, `Config` sections) |
| `RC-DB` | Database client | Inv §6 (`DB-*`) |
| `RC-RB` | Restart-bound list | Inv §5, §6 |

Each item entry has the same fields: **Current**, **Target source of truth**,
**Reload class**, **Validation**, **Redaction**, **API**, **Tests**, **Acceptance**.

### 1.2 Reload classes

| Class | Meaning | Operator-visible behaviour |
|---|---|---|
| **true-runtime** | Applied by the `ConfigCoordinator` snapshot swap (Plan §1). The next request/run/tick reads the new value. No client, connection or process is rebuilt. | Change takes effect within the debounce window (target ≤ 2 s for files, immediate for admin writes). In-flight work keeps the snapshot it started with. |
| **reconnect** | The new value requires a component to be rebuilt or re-established (provider client, database pool, router layer, child process, watcher target), but not a process restart. The coordinator triggers the rebuild; the old component drains. | Change takes effect after the component drains; the API reports `pending_reconnect` until then. |
| **restart-bound** | Requires a new process (ports, migrations, binary, OS task registration, store sidecar, supervisor policy). | The admin API may persist the value, but the response must say `applies_on_restart`; nothing changes in the running process. |

### 1.3 Source-of-truth vocabulary

- **Repo default** — a tracked file under `config/` (`models.toml`,
  `providers.toml`).
- **Workspace** — `phoenix.toml` (read-only to tooling; propose patches, never
  write it from running code).
- **Operator** — `operator.toml` in the Phoenix home (read-only to tooling,
  same rule).
- **Environment** — documented `PHOENIX_*` variables (and the provider env
  names listed in `providers.toml`; values only, never inline).
- **Admin store** — runtime writes persisted in the SurrealDB runtime store,
  written only through the admin API with audit rows.

### 1.4 Status vocabulary used in tables

`EXISTS` = the mechanism exists today (per the inventory). `WATCHED` = the file
is watched but most consumers still read the boot snapshot. `MISSING` = no
mechanism exists today; this spec proposes one. `GAP` = a mechanism exists but
violates a requirement (for example a raw secret string in `Config`).

---

## 2. Current state and evidence

This section records what is true **today**, so no later section can be read as
a claim of existing behaviour.

### 2.1 Inventory summary

`docs/consolidation/audits/config-read-inventory.md` counted 171 configuration
read mechanisms: **107 boot-time, 55 per-request, 9 watched**. The headline is
that only the model-config files are watched, and the watched value is consumed
directly only by the provider-overlay seam and `/api/config/models`; every other
consumer reads the boot `Config` snapshot (Inv "Headline"; Plan §"Current
state").

### 2.2 Existing watcher

- `crates/kernel/phoenix-config/src/model_config/watch.rs:172-188` polls
  `(len, mtime)` every 250 ms with a 1 s debounce and a SHA-256 gate.
- `crates/kernel/phoenix-config/src/model_config/service.rs:21,46-166` serves
  `Arc<RwLock<ModelConfig>>` with an atomic swap and a generation counter.
- The watcher is spawned at `crates/hosts/phoenix-cli/src/server/serve.rs:274-289`.
- `crates/hosts/phoenix-cli/src/server/serve.rs:1728` mounts
  `GET /api/config/models` and `POST /api/config/models/reload`.
- There is **no** watcher for `phoenix.toml`, for the boot `Config`, for plugin
  enablement, or for provider key environment variables (Inv "Existing watcher
  infrastructure").

### 2.3 Runtime-config Phase 1 skeleton (uncommitted, unwired, unverified)

The working tree contains an uncommitted `runtime_config` module at
`crates/kernel/phoenix-config/src/runtime_config/` (`git status`: untracked
directory; `Cargo.toml` and `lib.rs` modified). It provides:

- `snapshot.rs` — `RuntimeConfig`, `Section`, `SectionError`,
  `ModelCatalogSection`, `OperatorSelections`, `PluginEnablement`,
  `WorkspaceSettings`, `RuntimeConfig::validate` (`snapshot.rs:230-270`) and
  `RuntimeConfig::from_boot` (`snapshot.rs:289-357`).
- `precedence.rs` — `LayerSource`, `Layer`, `ConfigLayers`, `resolve_layers`
  (`precedence.rs:176-229`), env layer `PHOENIX_DEFAULT_MODEL`,
  `PHOENIX_ENABLE_PLUGINS`, `PHOENIX_DISABLE_PLUGINS` (`precedence.rs:97-131`).
- `coordinator.rs` — single-writer `ConfigCoordinator::apply` with
  validate-then-swap and `config.reload.rejected` / `config.snapshot.loaded`
  events (`coordinator.rs:128-192`).
- `watch.rs` — debounced poll watcher over models/providers/operator (and an
  optional plugin-enablement file) with exponential backoff
  (`watch.rs:35-38`: 250 ms poll, 500 ms debounce, 250 ms backoff base, 30 s
  backoff max).

Its own module docs say it "does not participate in `Config::load` or the
server yet". It is **not** evidence that Phase 1 is done: it is uncommitted,
unwired, and no gate has been recorded for it in this engagement. The spec below
treats it as a candidate foundation, not as shipped behaviour.

### 2.4 Compiled constants

`crates/contracts/phoenix-model-config/src/rules_generated.rs:70-71` defines
`MODEL_COUNT = 8875` and `PROVIDER_COUNT = 232`. There is **no Rust consumer**
of `MODEL_COUNT`; it is consumed by JS checks and the catalog manifest
(`config/generated/catalog-manifest.json:7,13`). Runtime equivalents already
exist (`catalog.len()` at `model_config_plugin.rs:205`; compiled catalog at
`models_generated.rs:4437-4450`). Plan §6 / Phase 5 retires or drift-checks it.

### 2.5 Honesty rules for this spec

- A test listed here is **required**, not passing. No gate was run for this
  document.
- The repo has a deep unverified Cargo queue; every Cargo command in §18 is a
  gate an implementer must run and record, not a result.
- Where a field does not exist, the entry says `MISSING` and proposes a name.
  Proposed names are decisions of this spec, not current code.

---

## 3. Architecture invariants

These are binding for every item below.

1. **One snapshot, one writer.** All reloadable sections live in one immutable
   `RuntimeConfig` served behind an atomic pointer; `ConfigCoordinator` is the
   only writer (Plan §1). Readers take one cheap clone per request/run and never
   hold a lock while awaiting.
2. **Whole-candidate validation.** A reload re-evaluates the full precedence
   chain and validates the result as one unit; a rejected candidate never
   partially applies (Plan §2; `coordinator.rs:139-155`).
3. **Precedence is fixed.** Admin API > Environment > Operator > Workspace >
   Repo defaults (Plan §2; `precedence.rs:3-15`). No item may invent a
   different order.
4. **Secrets are references.** Shared/editable files may contain environment
   variable **names** or `env:`/`file:` references, never secret values
   (Plan §"Security requirements"; `phoenix-model-config/src/schema.rs:35-48`).
5. **`phoenix.toml`, `.env`, `operator.toml` are read-only to tooling**
   (`AGENTS.md`). Runtime writes go to the admin store; code proposes patches to
   those files, it does not rewrite them.
6. **No embedded database.** The runtime store is a namespace/database on the
   external SurrealDB service; tests use an isolated namespace there or pure
   logic. No `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://` (`AGENTS.md`).
7. **Audit everything that changes policy or credentials.** Every admin write
   produces an append-only `config.write { actor, section, version, diff_summary }`
   row; diff summaries never contain secret values (Plan §5).
8. **No behaviour change before Phase 2.** The boot adapter
   (`RuntimeConfig::from_boot`) must reproduce today's effective configuration
   exactly; the runtime path is gated (see §19).

---

## 4. Precedence and merge rules

### 4.1 Layers (highest first)

| Rank | Layer | Source | Typical writer |
|---:|---|---|---|
| 1 | `admin_api` | Runtime store rows written by the admin API | operator principal (audited) |
| 2 | `environment` | Documented `PHOENIX_*` variables | process environment |
| 3 | `operator_config` | `operator.toml` | operator (file edited out of band) |
| 4 | `workspace_config` | `phoenix.toml` | operator/developer (file edited out of band) |
| 5 | `repo_defaults` | `config/models.toml`, `config/providers.toml` | repository |

The order is exactly `precedence.rs:145-156` and Plan §2. A layer that does not
set a field leaves the lower layer's value untouched.

### 4.2 Merge semantics per section

| Section | Merge unit | Rule |
|---|---|---|
| `model_catalog` (models) | whole section | A layer that provides `models` replaces the lower `ModelsConfig` entirely. |
| `model_catalog` (providers) | whole section | Same for `ProvidersConfig`. Models and providers are merged independently; a candidate is validated only after both are merged. |
| `operator_selections` | whole section | A layer that provides an `OperatorConfig` replaces it entirely (profiles included). |
| `plugin_enablement` | per plugin id | Higher layer overrides `enabled`/activation for the ids it names; other ids keep the lower value (`precedence.rs:255-260`). |
| `workspace_settings.default_model` | per field | Highest layer that sets it wins. |
| `workspace_settings.plugin_composition` | per field | Whole `PluginComposition` value from the highest layer that sets it. |
| `workspace_settings.toolsets` | per toolset name | Per-name override (`precedence.rs:269-276`). |

### 4.3 Environment layer (documented variables)

| Variable | Overrides | Notes |
|---|---|---|
| `PHOENIX_DEFAULT_MODEL` | `workspace_settings.default_model` | Trimmed; empty is ignored (`precedence.rs:109-115`). |
| `PHOENIX_ENABLE_PLUGINS` | plugin enablement | Comma list; disable wins on conflict. |
| `PHOENIX_DISABLE_PLUGINS` | plugin enablement | Comma list (`precedence.rs:117-128`). |

Any new environment variable introduced by this spec must be added to this
table and to `Layer::from_vars` in the same change, with a pure test that an
unrelated variable is ignored.

### 4.4 Path resolution is not precedence

`PHOENIX_HOME`, `APPDATA`, `XDG_CONFIG_HOME`, `HOME`, `PHOENIX_MODELS_CONFIG_FILE`,
`PHOENIX_PROVIDERS_CONFIG_FILE`, `PHOENIX_OPERATOR_CONFIG_FILE` choose **where**
the layers are read from (`model_config/locator.rs:139,147-153`, Inv MC-01); they
do not outrank a layer's contents. A path change re-registers the watcher
(reconnect) and re-evaluates the chain.

---

## 5. Secret handling

### 5.1 The `Secret` type today

`crates/platform/security/phoenix-security/src/secret.rs`:

- `Secret(String)` with `Debug` = `Secret(***)` (line 149-153), `Display` =
  `***` (155-159), `Serialize` = `"***"` (161-165), `Deserialize` maps `"***"`
  or empty to empty (167-175). Only `expose()` (91-93) returns the value.
- References: `env:NAME`, `${NAME}`, `$NAME`, `file:PATH`, literal, and
  `phoenix-auth:<provider>` (`classify_reference` 47-65; `Secret::resolve`
  103-131).

Requirement: **no new type may derive `Serialize`/`Display` over a secret
value.** Admin reads return `hint()` (`****` + last 4 chars, 140-146) or a
status, never `expose()`.

### 5.2 Redaction at read and write

| Boundary | Requirement |
|---|---|
| Write (admin API) | Accept a reference (`env:`, `file:`, `phoenix-auth:`) or a one-time literal that is immediately stored encrypted; never echo it in the response. |
| Read (admin API) | Return `{ ref, hint, status }`; never the value. |
| Logs/traces | Secret values must never appear. Redaction is enforced by the type boundary plus the existing redaction config (`crates/kernel/phoenix-core/src/redact.rs:502-535`, Inv WS-38). |
| Errors | Provider errors may name the env var/ref, never the value. |
| Audit | `diff_summary` names the field and the ref, never the value. |
| Files | Secrets only in env/file/vault/admin store; `validate.rs:175-232,397` rejects secret-looking values in model/provider/operator config. |

### 5.3 Known raw-secret gaps to close

| Field | Location | Status |
|---|---|---|
| `DelegationConfig.api_key: Option<String>` | `crates/kernel/phoenix-config/src/lib.rs:6457` | **GAP** — must become `Secret`/`SecretRef`. |
| `McpServerConfig.env: HashMap<String, String>` | `crates/plugins/tools/phoenix-mcp/src/lib.rs:45` | **GAP** — values may be secrets; admin reads must redact, writes should accept refs. |
| `DatabaseSettings.password: Option<String>` | `crates/platform/storage/phoenix-surreal-engine/src/config.rs:12` | Partially handled: `skip_serializing` and a redacting `Debug` (33-44); keep and extend to admin reads. |
| `ProviderConfig.api_key: Secret` | `crates/kernel/phoenix-config/src/lib.rs:5001-5002` | OK type; but it is resolved at boot and frozen (Inv PC-13). Target: `SecretRef` resolved per call. |

### 5.4 Credential pools

Target shape (Plan §4): `{ provider, keys: [SecretRef], strategy: round_robin }`
with per-key cooldown on 401/429 and automatic failover. Status per key is
`healthy | cooling_down(until) | invalid`; the value is never stored in the
snapshot, only the reference and status.

---

## 6. Failure semantics

| Failure | Required behaviour |
|---|---|
| Watcher parse error | Keep last good snapshot; emit `config.reload.rejected { source, section, reason }`; API keeps serving 200 (Plan §"Failure semantics"; `coordinator.rs:139-155`). |
| Watcher I/O error (file replaced/moved) | Retry with exponential backoff; warn; never die silently (`watch.rs:8-10`; backoff 250 ms → 30 s). |
| Admin write validation failure | 4xx with the full issue list; no partial apply. |
| Admin write stale version | 409 Conflict; client re-reads. |
| Admin write persistence failure | 5xx; the in-memory snapshot is not swapped (persist then publish, or publish only after durable write). |
| Provider key invalid | Mark ref unhealthy; fail over; bounded retries; never loop forever (Plan §"Failure semantics"). |
| All keys exhausted | Clear provider error naming the provider and refs, not a panic. |
| Missing config at boot | Current defaults remain; no regression (Plan §"Failure semantics"). |
| Plugin import failure | Old plugin version stays live; staged layer discarded (`RC-PL-05`). |
| Database unavailable during reload | Keep last good; retry; surface `config.reload.degraded` (proposed) rather than dropping the snapshot. |

Every failure event is structured (`event`, `source`, `section`, `reason`,
`kept_version`) and never contains a secret value.

---

## 7. Group 1 — Model catalog

Model facts come from `config/models.toml` (schema:
`crates/contracts/phoenix-model-config/src/schema.rs:109-143`) and provider
definitions from `config/providers.toml` (145-193). The editable authority is
the TOML; the generated JSON is a cache.

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-MC-01 | Model entries (identity, display name, tags, capabilities, pricing, context/max-output) | Boot `Config.models` via `model_authority.rs:130-375` (Inv MC-07); `/api/models` reads `state.config.models` (MC-30); compiled catalog `models_generated.rs:4437-4450` (MC-19); watched handle only used by overlay + `/api/config/models` (MC-06, MC-22, MC-29) | true-runtime | `config/models.toml` `[[models]]` (repo default) + admin `model_catalog` section |
| RC-MC-02 | Aliases | `ModelsConfig.aliases` merged into `Config.models[].aliases` (`model_authority.rs:130-375`; legacy `ModelConfig.aliases` `lib.rs:5061`) | true-runtime | `config/models.toml` `[aliases]` + admin `model_catalog` |
| RC-MC-03 | Per-role defaults (chat/planner/eval/judge/embedding/compaction) | Chat: operator profile `default_model` (OS-01/OS-03); eval/judge: `evolution.eval_model`/`judge_model` (`lib.rs:1172-1174`) and `harness.judge_model` (`lib.rs:1318`); embedding: `memory.embedding_model` (`lib.rs:5868`); planner/compaction: **MISSING** (inherit main model) | true-runtime (new runs) | `operator.toml` `[profiles.<p>]` + admin `operator_selections` |
| RC-MC-04 | Provider presets / definitions | `PRESETS_FROM_AUTHORITY: OnceLock` (`lib.rs:3351-3364`, MC-08); `CONFIG_PROVIDER_DEFINITIONS: OnceLock` (`declarative_loader.rs:23-41`, MC-21); `ENV_REGISTRY: OnceLock` (`env_api_keys.rs:72-80`, PC-01) | true-runtime (invalidate caches) / reconnect (clients) | `config/providers.toml` + `llm.yaml` profiles (`profile.rs:139-160`) + admin `model_catalog` |
| RC-MC-05 | Free-model availability | No dedicated mechanism; free models are ordinary entries with a `:free` suffix/tag; compiled count includes them (Inv MC-28) | true-runtime | Derived `free_models` index from `models.toml` entries tagged `free` (or `:free`), exposed read-only |

### RC-MC-01 Model entries

- **Current:** boot `Config.models` (Inv MC-07, MC-30); file watched (MC-05) but
  not consumed by the router/API (Inv "Headline").
- **Target source of truth:** `config/models.toml` `[[models]]`; admin override
  in the `model_catalog` section; path override
  `PHOENIX_MODELS_CONFIG_FILE` only.
- **Reload class:** true-runtime.
- **Validation:** `schema_version == 1`
  (`phoenix-model-config/src/validate.rs:411-428`); `canonical_id` non-empty,
  unique, `<provider>/<model>[:free]` (467-490); `provider` resolves to a
  provider entry (749-810); `upstream_name` non-empty (494-500);
  `context_window`/`max_output_tokens` are `u64` and `0` means unknown
  (allowed, 1135-1144); every price finite and ≥ 0 including tiers (510-540);
  tier `above_input_tokens > 0`; capability states are the documented enum
  (371-380); `deny_unknown_fields` rejects typos (schema.rs:111).
- **Redaction:** model metadata is public. Secret-looking values are rejected
  at parse (`validate.rs:209-232,390-398`), so nothing needs masking on read.
- **API:** `GET /api/models`; `GET /api/admin/config/model_catalog`;
  `PUT /api/admin/config/model_catalog` with `expected_version`.
- **Tests:** validation accept/reject fixtures for duplicate id, unknown
  provider, NaN/negative price, invalid tier; watcher reload integration with a
  tempdir; `/api/models` reflects the new entry; a run started before the swap
  keeps its `Arc`.
- **Acceptance:** adding a model to `models.toml` makes it appear in
  `/api/models` and selectable within 2 s, with zero rebuild; a malformed edit
  keeps the old catalog and emits `config.reload.rejected`.

### RC-MC-02 Aliases

- **Current:** `Config.models[].aliases` from boot (Inv MC-07); no alias-level
  watcher consumption.
- **Target source of truth:** `config/models.toml` `[aliases]`; admin
  `model_catalog`.
- **Reload class:** true-runtime.
- **Validation:** alias key is a valid identifier; target resolves to a
  canonical id (550-566); no collision with a canonical id or provider id
  (818-820); provider aliases are checked separately (652-663).
- **Redaction:** none.
- **API:** same as RC-MC-01.
- **Tests:** unresolved alias rejected; collision rejected; alias resolves
  after reload; removing an alias makes it unavailable.
- **Acceptance:** adding `chat = "openai/gpt-4o-mini"` makes a bot configured
  with `chat` resolve to that model on the next run.

### RC-MC-03 Per-role defaults

- **Current:** chat from `operator.toml` profile (OS-01); eval/judge from
  `Config.evolution`/`harness` (boot); embedding from `memory.embedding_model`
  (boot); planner and compaction have no pointer.
- **Target source of truth:** `operator.toml` `[profiles.<name>]`
  `default_model`, `eval_model`, `judge_model`, plus new `planner_model`,
  `embedding_model`, `compaction_model`. Inheritance: `judge_model` inherits
  `eval_model`, which inherits `default_model` (schema.rs:245-255 documents the
  first two); `planner_model`/`compaction_model` inherit `default_model`;
  `embedding_model` falls back to `memory.embedding_model` for compatibility.
- **Reload class:** true-runtime for new runs; in-flight runs keep their
  resolved role map.
- **Validation:** every pointer resolves in the catalog (validate.rs:839-877);
  caps cannot exceed canonical limits (1205-1226); the active profile must
  exist (686-690, 1228-1234).
- **Redaction:** none.
- **API:** `GET/PUT /api/admin/config/operator_selections`.
- **Tests:** inheritance chain; alias target; unknown role key rejected;
  in-flight run unchanged by a swap.
- **Acceptance:** changing the default chat model changes the next run's model
  and leaves the running one untouched.

### RC-MC-04 Provider presets / definitions

- **Current:** one-shot `OnceLock`s (MC-08, MC-21, PC-01); a provider added or
  renamed is invisible until restart even though `providers.toml` is watched
  (Inv "Highest-value reload targets" #3).
- **Target source of truth:** `config/providers.toml` `[[providers]]`
  (schema.rs:145-193) and `llm.yaml` profiles (`profile.rs:139-160`), resolved
  into the snapshot; caches keyed by snapshot generation.
- **Reload class:** true-runtime for presets/definitions; reconnect for
  provider clients built from them.
- **Validation:** provider id pattern and uniqueness (validate.rs:576-610);
  `base_url` absolute, no `/chat/completions` suffix (619-631); `api_key_env`
  valid env name (641-643); aliases unique (652-663); `wire_protocol` and
  `auth_type` are the documented enums; `shared_env` lists resolve.
- **Redaction:** `api_key_env`/`extra_env` are names; never values.
- **API:** `GET /api/admin/providers`; `PUT /api/admin/config/model_catalog`
  (providers half).
- **Tests:** add/rename provider → preset visible without restart; OnceLock
  staleness regression test; invalid env name rejected.
- **Acceptance:** renaming a provider in `providers.toml` is visible in the
  provider list within 2 s.

### RC-MC-05 Free-model availability

- **Current:** no separate mechanism; the catalog contains free entries and
  `catalog-manifest.json` carries the count (Inv MC-28).
- **Target source of truth:** derived from `models.toml`: an entry is free when
  its `canonical_id` ends with `:free` or its `tags` contain `free`. The derived
  index is read-only and recomputed on every swap.
- **Reload class:** true-runtime.
- **Validation:** `:free` suffix and `free` tag must agree (both or neither);
  a free entry must have explicit zero prices (`0.0`, not omitted); provider
  must exist and be enabled.
- **Redaction:** none.
- **API:** `GET /api/models?free=true` (proposed filter); admin read includes
  the derived index.
- **Tests:** agreement rule; index updates on reload; a paid model tagged free
  is rejected with a section-scoped error.
- **Acceptance:** adding a free model makes it available to free-tier bots
  without restart.

---

## 8. Group 2 — Provider credentials

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-PC-01 | API keys | Boot `Config.providers[].api_key` resolved at `Config::load` (`lib.rs:3761-3783`, `model_authority.rs:240-244`, Inv PC-13/PC-15/PC-01); per-call env reads only on admin/test paths (PC-03…PC-12) | true-runtime | `SecretRef` in snapshot (`env:`/`file:`/`phoenix-auth:`) + `AdminStore`; values from env/file |
| RC-PC-02 | Rotation/pools with cooldown + failover | **MISSING** — one key per provider (`ProviderConfig.api_key`) | true-runtime | Admin store pool `{ provider, keys: [SecretRef], strategy }` |
| RC-PC-03 | Base URLs / custom endpoints | `providers.toml` `base_url` + `extra_env`; legacy `ProviderConfig.base_url` (`lib.rs:5000`); `PHOENIX_INFERENCE_BASE_URL` (MC-18) | reconnect | `config/providers.toml` + admin `model_catalog` |
| RC-PC-04 | Enable/disable | `ProviderConfig.enabled` (`lib.rs:4993`), `ProviderEntry.enabled` (schema.rs:177-178), boot | reconnect | `providers.toml` + admin `model_catalog` |
| RC-PC-05 | Routing order | Provider list order + `operator.defaults.default_provider` (schema.rs:214); boot | true-runtime | `operator.toml` + admin `operator_selections` |
| RC-PC-06 | Fallbacks | `ModelConfig.fallbacks`/`fallback_mode` (`lib.rs:5079-5081`); `delegation.fallback_providers` (`lib.rs:6453`); boot. Typed `ModelEntry` has **no** fallback field (schema gap) | true-runtime | `models.toml` per-model fallbacks + admin `model_catalog` |
| RC-PC-07 | Timeouts / retries / rate limits | `ProviderConfig.timeout_ms/max_retries/retry_*` (`lib.rs:5003-5012`); `operator.defaults.timeout_ms/max_retries/retry_*` (schema.rs:216-222); boot | true-runtime (per call); limiter state reconnect | `operator.toml` defaults + provider entries + admin |

### RC-PC-01 API keys

- **Current:** resolved at boot into `Config.providers[].api_key: Secret`
  (Inv PC-13). The running router uses that frozen value, so rotation needs a
  restart (Inv "Highest-value reload targets" #2).
- **Target source of truth:** a `SecretRef` in the snapshot, resolved per call
  with a short TTL cache (Plan §4) and invalidated on admin write; provider env
  names remain declared in `providers.toml`.
- **Reload class:** true-runtime.
- **Validation:** reference classifies as `env:`/`file:`/`phoenix-auth:` or a
  one-time literal; resolved value non-empty; env name matches the pattern
  (validate.rs:641-643); no secret value in shared files (397).
- **Redaction:** `Secret` boundary (§5); admin read returns `hint`/status only;
  logs and errors never contain the value.
- **API:** `GET /api/admin/providers/{id}/keys` (redacted status);
  `POST /api/admin/providers/{id}/keys` (write-only); `DELETE
  /api/admin/providers/{id}/keys/{ref}`.
- **Tests:** rotate key with a stub provider → the next outbound call uses the
  new key; the old key never appears in logs; removing the only key yields a
  clear provider error, not a panic.
- **Acceptance:** a rotation applies to the next call, not the next boot.

### RC-PC-02 Rotation/pools with cooldown + failover

- **Current:** missing; one key per provider.
- **Target source of truth:** admin store pool per provider; status per key.
- **Reload class:** true-runtime.
- **Validation:** at least one key when the provider is enabled; strategy is
  `round_robin` (extensible); no duplicate refs; cooldown bounds (for example
  1 s…1 h); a key ref must resolve before being added (or be marked pending).
- **Redaction:** refs and status only; no values.
- **API:** as RC-PC-01; status field per key.
- **Tests:** 401 → fail over to the second key; 429 → cooldown then retry;
  all exhausted → single clear error; ordering is deterministic.
- **Acceptance:** revoking the first key leaves calls succeeding on the second;
  no infinite retry loop.

### RC-PC-03 Base URLs / custom endpoints

- **Current:** `providers.toml` `base_url` and legacy `ProviderConfig.base_url`
  at boot.
- **Target source of truth:** `providers.toml`; admin override.
- **Reload class:** reconnect (clients capture the URL at construction).
- **Validation:** absolute `http(s)` URL; no userinfo; no
  `/chat/completions`-style suffix; trailing slash normalised; localhost only
  when the sandbox/network policy allows it.
- **Redaction:** URLs are not secrets, but any query string or userinfo must be
  redacted in admin reads.
- **API:** `PUT /api/admin/config/model_catalog` (providers).
- **Tests:** validation matrix; reconnect uses the new URL; in-flight calls
  finish on the old client.
- **Acceptance:** a URL change is used by the next provider construction and
  reported as `pending_reconnect` until then.

### RC-PC-04 Enable/disable

- **Current:** boot `enabled` flags.
- **Target source of truth:** `providers.toml` + admin.
- **Reload class:** reconnect (provider registry rebuild).
- **Validation:** disabling a provider that the default model or an active
  fallback requires must either be rejected or accompanied by a fallback that
  resolves; duplicates rejected.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/model_catalog`.
- **Tests:** disable → new requests fail over or return a clear error; re-enable
  restores; validation of the dependent-default rule.
- **Acceptance:** disabling takes effect without restart.

### RC-PC-05 Routing order

- **Current:** provider list order plus `defaults.default_provider`, boot.
- **Target source of truth:** `operator.toml` + admin.
- **Reload class:** true-runtime.
- **Validation:** every provider in the order exists; no duplicates; the
  default provider is in the list (or explicitly allowed as fallback).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/operator_selections`.
- **Tests:** order preference with stubs; unknown provider rejected.
- **Acceptance:** reordering changes the provider tried first on the next
  request.

### RC-PC-06 Fallbacks

- **Current:** legacy `ModelConfig.fallbacks`/`fallback_mode` and
  `delegation.fallback_providers`, boot. The typed `ModelEntry` cannot express
  fallbacks, so the runtime snapshot cannot carry them yet.
- **Target source of truth:** `models.toml` per-model `fallbacks` +
  `fallback_mode`, after extending the typed schema; admin `model_catalog`.
- **Reload class:** true-runtime.
- **Validation:** every fallback target resolves; no cycles; max chain depth
  (proposed 4); fallback provider enabled; mode is a known enum.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/model_catalog`.
- **Tests:** cycle detection; fallback used on provider error; depth bounded;
  unknown target rejected.
- **Acceptance:** a failing primary routes to the configured fallback on the
  next request.

### RC-PC-07 Timeouts / retries / rate limits

- **Current:** provider and operator defaults at boot (`lib.rs:5003-5012`,
  schema.rs:216-222).
- **Target source of truth:** `operator.toml` defaults, provider entries, admin.
- **Reload class:** true-runtime for per-call values; reconnect for limiter
  state.
- **Validation:** `timeout_ms > 0` and ≤ a documented cap (proposed 600 000);
  `max_retries ≤ 12` (`lib.rs:2210-2213`); base delay ≤ max delay; delays ≤
  timeout; rate limit > 0.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/operator_selections` or `model_catalog`.
- **Tests:** timeout honored with a slow stub; retry count honored; rate limit
  refill; invalid values rejected.
- **Acceptance:** changing retries/timeout affects the next call.

---

## 9. Group 3 — Operator selections

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-OS-01 | Default chat model | Operator profile `default_model` → `Config.default_model` (`model_authority.rs:136-199`, OS-01; `default_model_id()` OS-03); boot | true-runtime | `operator.toml` active profile + `PHOENIX_DEFAULT_MODEL` + admin `operator_selections` |
| RC-OS-02 | Per-role pointers | Profile `default_model`/`eval_model`/`judge_model` (schema.rs:243-255) + `PHOENIX_LLM_PROFILE` (OS-02); boot | true-runtime | `operator.toml` + admin |
| RC-OS-03 | Caps / budgets | `Profile.models.*.Cap` (`max_output_tokens_cap`, `context_window_cap`) and `Defaults.budget` (schema.rs:195-254); boot | true-runtime (new runs) | `operator.toml` + admin |
| RC-OS-04 | APEX profile + mission budgets | Request fields only: `profile` defaults to `autonomous`, `budget: Value` per session (`crates/hosts/phoenix-api-company-apex/src/apex.rs:1636-1655`); no operator config section | true-runtime (new missions) | New `operator.toml` `[apex]` + admin; per-mission request override stays |
| RC-OS-05 | Execution/delegation/swarm preferences | `delegation.*` (`lib.rs:6443-6480`), `orchestrator.*` (`lib.rs:6333-6366`), `autonomy.*` (`lib.rs:6371-6394`), harness/evolution settings; boot `Config` clones into runners | true-runtime (new work) / restart-bound (already spawned) | `operator.toml`/`phoenix.toml` sections + admin `operator_selections` |

### RC-OS-01 Default chat model

- **Current:** operator profile wins; `default_model_id()` resolves over
  `Config` fields; boot (OS-01, OS-03).
- **Target source of truth:** `operator.toml` `[profiles.<active>].default_model`;
  env `PHOENIX_DEFAULT_MODEL`; admin `operator_selections`.
- **Reload class:** true-runtime.
- **Validation:** resolves via alias or canonical id (validate.rs:839-877,
  `default_model_id` at `lib.rs:4770-4779`); provider exists and is enabled.
- **Redaction:** none.
- **API:** `GET/PUT /api/admin/config/operator_selections`; existing
  `/api/config/models` exposes the catalog.
- **Tests:** precedence chain; unresolved default rejected; in-flight run keeps
  its model.
- **Acceptance:** the next run uses the new default; the running one does not.

### RC-OS-02 Per-role pointers

- **Current:** profile fields plus `PHOENIX_LLM_PROFILE` selecting `llm.yaml`
  (OS-02); boot.
- **Target source of truth:** `operator.toml`; admin.
- **Reload class:** true-runtime.
- **Validation:** active profile exists (686-690); pointers resolve; unknown
  role keys rejected (`deny_unknown_fields`, schema.rs:245-255).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/operator_selections`.
- **Tests:** profile switch; inheritance; unknown pointer rejected.
- **Acceptance:** switching the active profile changes role resolution on the
  next run.

### RC-OS-03 Caps / budgets

- **Current:** `Cap` and `Budget` from `operator.toml`, boot.
- **Target source of truth:** `operator.toml`; admin.
- **Reload class:** true-runtime for new runs.
- **Validation:** cap ≤ canonical context/max-output (1205-1226); budget values
  positive and finite; `max_cost_usd` finite ≥ 0; steps/tokens > 0.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/operator_selections`.
- **Tests:** cap honored; cap above canonical rejected; budget stops a run.
- **Acceptance:** lowering a cap clamps the next run; in-flight runs keep
  theirs.

### RC-OS-04 APEX profile + mission budgets

- **Current:** request-level only: `profile` default `autonomous`, `budget`
  value, `authority` map (`apex.rs:1636-1651`); sessions/goals are ledger rows
  (`apex_session`, `apex_goal`, `apex_approval`).
- **Target source of truth:** new `operator.toml` `[apex]` section (default
  profile, default mission budget, authority defaults) + admin
  `operator_selections`; a mission request may override within the cap.
- **Reload class:** true-runtime for new missions; running missions keep their
  session snapshot.
- **Validation:** profile is a known enum; budget non-negative and ≤ global
  mission cap; authority keys are known; mission id format.
- **Redaction:** none (budgets/authority are policy, not secrets).
- **API:** `PUT /api/admin/config/operator_selections` plus existing APEX
  session/goal routes.
- **Tests:** default profile applied to a new session; budget cap enforced;
  running session unaffected; invalid profile rejected.
- **Acceptance:** changing the default APEX profile changes the next session's
  profile.

### RC-OS-05 Execution/delegation/swarm preferences

- **Current:** boot `Config` sections; runners get clones.
- **Target source of truth:** `operator.toml`/`phoenix.toml` sections; admin
  `operator_selections`/`workspace_settings`.
- **Reload class:** true-runtime for new delegations/spawns; restart-bound for
  already-spawned workers.
- **Validation:** `delegation.max_spawn_depth ≤ 4` (`lib.rs:2562-2566`);
  `max_concurrent_children` bounded; backend name matches
  `DELEGATION_BACKEND_NAME_PATTERN` (`lib.rs:6520`); child timeout ≥ 0; model
  pointers resolve; `delegation.api_key` must be a `Secret` (gap §5.3).
- **Redaction:** `delegation.api_key` and any backend `api_key` in
  `delegation.backends` must be `Secret` and redacted in admin reads.
- **API:** `PUT /api/admin/config/operator_selections`.
- **Tests:** depth cap; backend name; secret masking; concurrency limit.
- **Acceptance:** changing max children affects the next spawn; running
  children are unaffected.

---

## 10. Group 4 — Plugins

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-PL-01 | Enablement | `config.plugins` from `phoenix.toml` (`lib.rs:147-149`, Inv PL-01); activation at composition (PL-08); boot | true-runtime (staged) / restart-bound today | `phoenix.toml` `[plugins.<id>]` + env lists + admin `plugin_enablement` |
| RC-PL-02 | Config values | `plugin_config = config.plugins.clone()` (`phoenix-host-composition/src/lib.rs:705`, PL-06); boot | true-runtime if read from snapshot; reconnect if captured at activation | Same as RC-PL-01 |
| RC-PL-03 | Tool toggles | `tools.enabled_builtins`/`disabled_builtins` (`lib.rs:5088-5090`), `security.denied_tools` (`lib.rs:6217`), tool table `OnceLock` (WS-42); boot | true-runtime | `phoenix.toml` `[tools]`/`[security]` + admin `workspace_settings` |
| RC-PL-04 | Catalog path | `PHOENIX_PLUGIN_DIR`/home (`phoenix-plugins/src/host.rs:1326-1349`, PL-03); external catalog (PL-05); `PHOENIX_PROVIDER_CATALOG_DIR` (MC-21); boot | reconnect | `phoenix.toml` `[plugins] catalog_dir` + env; watcher targets re-registered |
| RC-PL-05 | Staged reload semantics | **MISSING** — composition only at boot (PL-13) | true-runtime | Versioned staging layer (name + content fingerprint) |

### RC-PL-01 Enablement

- **Current:** boot map of `PluginActivation`; enabling/disabling needs restart
  (Inv "Highest-value reload targets" #4).
- **Target source of truth:** `phoenix.toml` `[plugins.<id>]` (read-only to
  tooling), env `PHOENIX_ENABLE_PLUGINS`/`PHOENIX_DISABLE_PLUGINS`, admin
  `plugin_enablement`.
- **Reload class:** true-runtime via staged registry reload; restart-bound
  today.
- **Validation:** `is_valid_plugin_id` (`runtime_config/snapshot.rs:260-267`);
  plugin exists in the catalog; dependencies satisfied; activation fields
  valid; disable wins over enable in the env layer.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/plugin_enablement`.
- **Tests:** enable/disable applies; unknown id rejected; dependency violation
  rejected; broken import keeps the old version.
- **Acceptance:** enabling a plugin makes its tools available without restart;
  a failed activation leaves the previous state.

### RC-PL-02 Config values

- **Current:** boot clone (PL-06).
- **Target source of truth:** per-plugin activation config in the snapshot.
- **Reload class:** true-runtime if the plugin reads the snapshot; reconnect if
  the plugin captured config at activation.
- **Validation:** plugin-specific schema; `deny_unknown_fields` where the
  plugin defines one; secrets only as refs.
- **Redaction:** any plugin config holding credentials must use `SecretRef`;
  admin reads redact.
- **API:** `PUT /api/admin/config/plugin_enablement` (per plugin id).
- **Tests:** config change visible on the next tool call; invalid config
  rejected without swapping.
- **Acceptance:** changing a plugin's config affects its next call.

### RC-PL-03 Tool toggles

- **Current:** boot tool config; tool table `OnceLock`.
- **Target source of truth:** `[tools]`/`[security]` in the workspace layer;
  admin `workspace_settings`.
- **Reload class:** true-runtime.
- **Validation:** tool names known; duplicates removed; `denied_tools` always
  wins over `enabled_builtins`; an unknown tool name is a hard error (or a
  warning if `tools.allow_unknown` is introduced).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** toggle applies on the next run; deny precedence; unknown name.
- **Acceptance:** disabling a tool removes it from the next run's tool list.

### RC-PL-04 Catalog path

- **Current:** environment/home at boot (PL-03, PL-05).
- **Target source of truth:** `phoenix.toml` `[plugins] catalog_dir` + env.
- **Reload class:** reconnect (watch targets re-registered, catalog re-imported).
- **Validation:** path exists and is a directory; catalog entries valid; path
  not inside a denied root.
- **Redaction:** none.
- **API:** none (file/env only); `POST /api/admin/config/reload` forces re-read.
- **Tests:** path change re-imports; missing directory keeps the last good
  catalog with a warning.
- **Acceptance:** adding a plugin directory is visible after reload.

### RC-PL-05 Staged reload semantics

- **Current:** missing; composition at boot only.
- **Target source of truth:** the staged registry (Plan §7): import each plugin
  tree into a versioned staging layer keyed by name + content fingerprint;
  publish only on complete import; keep the previous registrations and the old
  package in the module registry for objects already built from it.
- **Reload class:** true-runtime.
- **Validation:** fingerprint matches the staged tree; dependency closure
  complete; no partial publish.
- **Redaction:** n/a.
- **API:** `POST /api/admin/config/reload`; events `config.plugin.staged`,
  `config.plugin.published`, `config.reload.rejected`.
- **Tests:** import failure keeps the old version; concurrent reloads
  serialized by the coordinator; staging leftovers cleaned up.
- **Acceptance:** a broken plugin update leaves the old tools working.

---

## 11. Group 5 — Workspace / UI

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-WS-01 | Feature flags | Mixed: `PHOENIX_MODEL_CONFIG_V2` per request (FF-01…FF-04); ACP flags cached in `AtomicI8` (FF-05); many `OnceLock` boot flags (FF-06…FF-19) | true-runtime for config-backed flags; restart-bound for compile-time features | `phoenix.toml` workspace settings + documented env; compiled features stay binary-bound |
| RC-WS-02 | Log levels / retention | `observability.log_level/log_format/metrics_interval_sec` (`lib.rs:6259-6272`); service log paths (WS-20); DB retention envs (DB-11); boot | true-runtime (level, retention of new rows) / restart-bound (format) | `phoenix.toml` `[observability]` + admin `workspace_settings` |
| RC-WS-03 | UI defaults | **MISSING** as config: frontend/user settings; compiled themes (`PHOENIX_THEME_JSON`, FF-18/19) | true-runtime | New `[ui]` workspace defaults + per-user overrides in the DB |
| RC-WS-04 | Pagination/refresh cadence | Hardcoded handler/frontend defaults; no config | true-runtime | New `[ui.pagination]` / `[ui.refresh]` in workspace settings |

### RC-WS-01 Feature flags

- **Current:** a mix of per-request env reads, cached atomics and one-shot
  `OnceLock`s (Inv §7).
- **Target source of truth:** workspace settings for config-backed flags;
  documented env overrides; compile-time `cfg` features remain binary-bound.
- **Reload class:** true-runtime for config-backed flags; restart-bound for
  compiled features.
- **Validation:** strict boolean parsing (`true/false/1/0`); unknown flag names
  rejected; a flag that changes ABI-level behaviour is marked restart-bound.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** each flag has a toggle test; invalid value rejected; the
  restart-bound list is asserted.
- **Acceptance:** toggling a runtime flag changes the next request's behaviour.

### RC-WS-02 Log levels / retention

- **Current:** `observability` section at boot; service log retention paths;
  DB retention envs (DB-11).
- **Target source of truth:** `phoenix.toml` `[observability]`; admin.
- **Reload class:** true-runtime for level via a tracing reload handle;
  restart-bound for format; true-runtime for retention of new records.
- **Validation:** level ∈ `{trace, debug, info, warn, error}`; format ∈
  `{text, json}`; `metrics_interval_sec > 0`; retention days ≥ 0.
- **Redaction:** log fields must never include secret values; redaction config
  (`redact.rs:502-535`) stays separate.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** level change takes effect without restart; invalid level
  rejected; retention deletes only old rows.
- **Acceptance:** a log-level change is visible in the next emitted log.

### RC-WS-03 UI defaults

- **Current:** missing as configuration; themes are compiled constants.
- **Target source of truth:** new workspace `[ui]` defaults (theme id, locale,
  page size) with per-user overrides in the DB.
- **Reload class:** true-runtime.
- **Validation:** theme id known; locale is a valid i18n tag (WS-39 reads
  locale per call); page size bounded (see RC-WS-04).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`; frontend settings
  endpoints read the effective value.
- **Tests:** default applied to a new session; invalid theme rejected; user
  override wins.
- **Acceptance:** changing the default theme affects new sessions.

### RC-WS-04 Pagination/refresh cadence

- **Current:** hardcoded.
- **Target source of truth:** workspace `[ui.pagination]` (`default_page_size`,
  `max_page_size`) and `[ui.refresh]` (`list_refresh_ms`, `poll_backoff_*`).
- **Reload class:** true-runtime.
- **Validation:** page size 1…500 and `default ≤ max`; refresh ≥ 1 s;
  backoff base ≤ max.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** bounds; list endpoints use the new size; refresh cadence applied.
- **Acceptance:** the next list response uses the new page size.

---

## 12. Group 6 — Security / policy

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-SEC-01 | Approval modes | `permissions.default_mode`/`auto_max_risk` (`lib.rs:6097-6102`), `security.max_auto_risk` (`lib.rs:6215`); boot `Config`; session mode per request | true-runtime (audited) | `phoenix.toml` `[permissions]`/`[security]` + admin `workspace_settings` |
| RC-SEC-02 | Guardrails | `security.*` (`read_only`, `allow_shell`, sandbox modes, egress, guards, gate) at `lib.rs:6177-6228`; boot | true-runtime (per call); reconnect for sandbox process config | Same as RC-SEC-01 |
| RC-SEC-03 | Allowlists | `tools.shell_allowlist` (`lib.rs:5096`); `security.egress_allowed_hosts/denied_hosts` (`lib.rs:6211-6213`); `sandbox_allowed_hosts` (`lib.rs:6195`); boot | true-runtime | Same |
| RC-SEC-04 | CORS | `server.cors_origins` (`lib.rs:2835`) at router construction; boot | reconnect | `phoenix.toml` `[server]` + admin `workspace_settings` |
| RC-SEC-05 | API token rotation | `server.api_token: Option<Secret>` (`lib.rs:2833`); boot | true-runtime | `SecretRef` in snapshot + admin store |

### RC-SEC-01 Approval modes

- **Current:** boot config + per-session trust state.
- **Target source of truth:** `[permissions]`/`[security]` in the snapshot;
  per-session overrides in the DB.
- **Reload class:** true-runtime, audited; an approval already pending keeps
  the mode it was created under.
- **Validation:** known `SessionMode` (`lib.rs:1927-1932`); known risk level
  (1942-1946); lowering a policy floor requires an explicit operator write and
  an audit row (Plan non-goal).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings` (security subsection);
  audit event `config.write`.
- **Tests:** mode change applies to new approvals; invalid mode rejected; floor
  cannot be lowered without audit.
- **Acceptance:** switching mode changes the next approval; the audit row
  exists.

### RC-SEC-02 Guardrails

- **Current:** boot `SecurityConfig`.
- **Target source of truth:** snapshot security section; enforced per tool call.
- **Reload class:** true-runtime per call; reconnect if a sandbox helper process
  must be rebuilt.
- **Validation:** workspace roots exist (`lib.rs:2599-2610`); enums valid;
  egress hosts valid; gate capabilities known; `read_only`/`allow_shell` are
  booleans.
- **Redaction:** policy strings are not secrets; never echo command contents.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** `read_only` blocks writes; deny wins; sandbox mode applied; invalid
  path rejected.
- **Acceptance:** tightening a guardrail blocks the next tool call.

### RC-SEC-03 Allowlists

- **Current:** boot lists.
- **Target source of truth:** snapshot.
- **Reload class:** true-runtime.
- **Validation:** non-empty entries; host syntax; no undocumented wildcards;
  deny always wins over allow.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** allow/deny precedence; invalid host rejected.
- **Acceptance:** adding a host allows the next call; adding it to deny blocks
  it.

### RC-SEC-04 CORS

- **Current:** boot `server.cors_origins` used to build the router.
- **Target source of truth:** `[server]` in the workspace layer; admin.
- **Reload class:** reconnect (router layer rebuild).
- **Validation:** each origin is `scheme://host[:port]`, no path; `*` rejected
  when credentials are enabled.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** accepted/rejected origins; wildcard rule.
- **Acceptance:** the rebuilt router serves the new CORS headers; the API
  reports `pending_reconnect` before that.

### RC-SEC-05 API token rotation

- **Current:** boot `server.api_token`.
- **Target source of truth:** `SecretRef` in the snapshot resolved per request;
  admin store holds the current and previous token hash with a grace window.
- **Reload class:** true-runtime.
- **Validation:** non-empty; minimum length (proposed 32); no whitespace; grace
  window bounded (proposed ≤ 24 h).
- **Redaction:** `Secret`; admin read returns hint/status; audit the rotation.
- **API:** `POST /api/admin/config/api-token/rotate` (proposed) or the
  providers-keys pattern applied to the server token; `PUT` for grace window.
- **Tests:** new token works immediately; old token works during grace and
  fails after; the token is never returned.
- **Acceptance:** rotation does not lock out the operator and the old token
  expires on schedule.

---

## 13. Group 7 — Limits / scheduling / supervision

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-LIM-01 | Concurrency ceilings | `server.max_in_flight_runs` (`lib.rs:2826`, validation 2366-2371), `orchestrator.max_concurrency` (`lib.rs:6335`), `scheduler.max_parallel_jobs` (`lib.rs:5540`), `delegation.max_concurrent_children` (`lib.rs:6469`), swarm pool (`phoenix-superagent/src/autopilot/swarm.rs:60-77`); boot | true-runtime (admission) / reconnect (semaphore rebuild) | `phoenix.toml`/`operator.toml` limits + admin `workspace_settings` |
| RC-LIM-02 | Subagent limits | `orchestrator.max_delegation_depth` (`lib.rs:6339`), `delegation.max_spawn_depth` (`lib.rs:6477`, ≤ 4), `oneshot_max_children` (`lib.rs:6479`), `enable_subagents` (`lib.rs:6337`); boot | true-runtime (new spawns) | `operator.toml` + admin |
| RC-LIM-03 | Queue sizes | **MISSING** as configuration; bounded channels sized at startup | restart-bound / reconnect | New `[limits] queue_size` fields |
| RC-LIM-04 | Request timeouts | `agent.request_timeout_seconds` (`lib.rs:5622`), provider `timeout_ms` (`lib.rs:5003`), harness session/rollout (`lib.rs:1316-1317`), evolution (`lib.rs:1199-1202`), peer GitHub (`lib.rs:375`); boot | true-runtime (per request) | `phoenix.toml`/`operator.toml` + admin |
| RC-LIM-05 | Scheduler cadence/backoff/retry | `scheduler.tick_seconds/max_parallel_jobs/catch_up_*` (`lib.rs:5538-5549`), `autonomy.tick_seconds` (`lib.rs:6377`), retry logic in the scheduler; boot | true-runtime (retry/backoff) / reconnect (tick reschedule) | `phoenix.toml` `[scheduler]` + admin |
| RC-LIM-06 | Budget limits | `operator.defaults.budget` (schema.rs:195-225), evolution budget fields, provider spend limits, APEX request budget; boot | true-runtime (new runs) | `operator.toml` + admin |
| RC-LIM-07 | Health interval | `service.health_check_interval_seconds/timeout/failure_threshold` (`lib.rs:804-809`); boot + supervisor | restart-bound | `phoenix.toml` `[service]` |
| RC-LIM-08 | Startup grace | `service.startup_grace_seconds` (`lib.rs:811`) + `PHOENIX_SERVICE_STARTUP_GRACE_SECONDS` (WS-05); boot | restart-bound | `phoenix.toml` `[service]` |
| RC-LIM-09 | Progress window/cap | Context archive window settings (`lib.rs:5587-5602`); UI progress events; no dedicated progress config | true-runtime | New `[agent.progress]` in workspace settings |
| RC-LIM-10 | Restart policy | `service.restart_policy/max_restarts/restart_window_seconds` (`lib.rs:791-795`); supervisor registration | restart-bound | `phoenix.toml` `[service]` |

### RC-LIM-01 Concurrency ceilings

- **Current:** boot values; enforced by construction.
- **Target source of truth:** limits section in the snapshot.
- **Reload class:** true-runtime for admission if permits are adjusted; reconnect
  if the semaphore is rebuilt.
- **Validation:** ≥ 1 and ≤ documented caps (server 1…4096, `lib.rs:2366`);
  never zero.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** limit enforced; lowering takes effect as slots free; zero
  rejected; in-flight runs unaffected.
- **Acceptance:** a lower limit queues new runs without killing in-flight ones.

### RC-LIM-02 Subagent limits

- **Current:** boot.
- **Target source of truth:** `operator.toml`; admin.
- **Reload class:** true-runtime for new spawns.
- **Validation:** depth ≤ 4 (`lib.rs:2562-2566`); children ≥ 0 and bounded;
  enable is boolean.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/operator_selections`.
- **Tests:** depth cap; refusal is a clear error; enable/disable.
- **Acceptance:** lowering depth refuses the next spawn.

### RC-LIM-03 Queue sizes

- **Current:** missing; channels are created at startup.
- **Target source of truth:** new `[limits]` fields (for example
  `run_queue_size`, `event_queue_size`, `scheduler_queue_size`).
- **Reload class:** restart-bound (or reconnect if channels are rebuilt).
- **Validation:** > 0 and ≤ a documented cap.
- **Redaction:** none.
- **API:** `PUT` persists; response says `applies_on_restart`.
- **Tests:** capacity applied after restart; invalid rejected.
- **Acceptance:** the admin response is honest about when it applies.

### RC-LIM-04 Request timeouts

- **Current:** boot.
- **Target source of truth:** snapshot.
- **Reload class:** true-runtime per request.
- **Validation:** > 0 where required; 0 only where documented as disabled;
  ≤ cap.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** timeout enforced with a slow stub; 0 semantics.
- **Acceptance:** the next request uses the new timeout.

### RC-LIM-05 Scheduler cadence/backoff/retry

- **Current:** boot.
- **Target source of truth:** `[scheduler]`/`[autonomy]`.
- **Reload class:** true-runtime for retry/backoff; reconnect for tick
  reschedule.
- **Validation:** tick ≥ 1; grace ≥ 0; inactivity ≥ 0; retry bounds.
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** tick change reschedules; retry uses the new backoff.
- **Acceptance:** the next tick/retry uses the new values.

### RC-LIM-06 Budget limits

- **Current:** boot.
- **Target source of truth:** `operator.toml` + admin.
- **Reload class:** true-runtime for new runs.
- **Validation:** cost finite ≥ 0; steps/tokens > 0; wall clock > 0; unknown
  cost fails closed (hardening plan L-3).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/operator_selections`.
- **Tests:** budget stops a run; unknown cost fails closed.
- **Acceptance:** the next run stops at the new limit.

### RC-LIM-07 Health interval

- **Current:** boot + supervisor registration.
- **Target source of truth:** `[service]`.
- **Reload class:** restart-bound.
- **Validation:** interval 1…3600; timeout 1…600; threshold 1…100
  (`lib.rs:1066-1080`).
- **Redaction:** none.
- **API:** `PUT` persists; `applies_on_restart`.
- **Tests:** validation; supervisor uses the new value after restart.
- **Acceptance:** nothing changes before restart.

### RC-LIM-08 Startup grace

- **Current:** boot; env override `PHOENIX_SERVICE_STARTUP_GRACE_SECONDS`.
- **Target source of truth:** `[service]`.
- **Reload class:** restart-bound.
- **Validation:** ≤ 3600 (`lib.rs:1084-1088`).
- **Redaction:** none.
- **API:** `PUT` persists.
- **Tests:** env precedence; validation.
- **Acceptance:** applies on the next start.

### RC-LIM-09 Progress window/cap

- **Current:** context archive settings exist; progress presentation is not
  configurable.
- **Target source of truth:** new `[agent.progress]` (`window`, `max_events`).
- **Reload class:** true-runtime.
- **Validation:** window ≥ 1; cap ≥ window.
- **Redaction:** progress payloads must not include secrets.
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** events trimmed to the cap; window applied.
- **Acceptance:** the next run shows the new window.

### RC-LIM-10 Restart policy

- **Current:** boot + supervisor.
- **Target source of truth:** `[service]`.
- **Reload class:** restart-bound.
- **Validation:** enum; `max_restarts ≤ 1000` (`lib.rs:1024`); window 1…86400
  (`lib.rs:1030`).
- **Redaction:** none.
- **API:** `PUT` persists.
- **Tests:** validation; supervisor behaviour after restart.
- **Acceptance:** applies on supervisor restart.

---

## 14. Group 8 — Database client

The database connection itself is boot/restart-bound (Inv "Highest-value reload
targets" #6; Plan §"Target architecture" does not reload it). Client-level
tunables can be runtime if they are read per query.

| ID | Item | Current mechanism | Class | Target source of truth |
|---|---|---|---|---|
| RC-DB-01 | Query timeout | **MISSING** — `DatabaseSettings` has no timeout field (`phoenix-surreal-engine/src/config.rs:7-17`) | true-runtime (per query) | New `[database.surreal] query_timeout_ms` + `PHOENIX_SURREAL_QUERY_TIMEOUT_MS` |
| RC-DB-02 | Slow-query threshold | **MISSING** — no slow-query setting; the observability hardening plan proposes the event | true-runtime | New `[observability] slow_query_ms` + env |
| RC-DB-03 | Pool size | **MISSING** — no pool setting; SDK connection defaults | reconnect | New `[database.surreal] pool_size` + env |
| RC-DB-04 | Retry attempts | **MISSING** for the database client; provider retry exists (`phoenix-provider-contracts/src/retry.rs`) | true-runtime | New `[database.surreal] retry_attempts/retry_backoff_ms` + env |
| RC-DB-05 | MCP server list | `tools.mcp_servers` (`lib.rs:5100`), each a child process; validation at `lib.rs:2568-2586`; boot | reconnect (child processes) | `phoenix.toml` `[tools.mcp_servers]` + admin `workspace_settings` |

### RC-DB-01 Query timeout

- **Current:** missing; queries use SDK defaults.
- **Target source of truth:** `[database.surreal] query_timeout_ms`; env
  `PHOENIX_SURREAL_QUERY_TIMEOUT_MS`; admin override.
- **Reload class:** true-runtime if applied per query; reconnect if captured in
  the client.
- **Validation:** 1…600 000; 0 invalid (use "disabled" only if explicitly
  documented).
- **Redaction:** none.
- **API:** `PUT /api/admin/config/workspace_settings` (database-client
  subsection) or a dedicated section.
- **Tests:** a slow query is cancelled at the timeout; the error is mapped to a
  typed storage error.
- **Acceptance:** the next query uses the new timeout.

### RC-DB-02 Slow-query threshold

- **Current:** missing.
- **Target source of truth:** `[observability] slow_query_ms`; env.
- **Reload class:** true-runtime.
- **Validation:** 0 disables or always logs (choose one and document it);
  otherwise ≥ 1 and ≤ query timeout when both are set.
- **Redaction:** the slow-query event must contain duration, statement kind and
  table, **never** parameters or secret values (observability hardening plan).
- **API:** `PUT /api/admin/config/workspace_settings`.
- **Tests:** a query above the threshold emits exactly one redacted event.
- **Acceptance:** the event appears with no SQL parameters.

### RC-DB-03 Pool size

- **Current:** missing.
- **Target source of truth:** `[database.surreal] pool_size`; env.
- **Reload class:** reconnect.
- **Validation:** 1…256.
- **Redaction:** none.
- **API:** `PUT`; `pending_reconnect`.
- **Tests:** pool rebuilt; in-flight queries drain.
- **Acceptance:** applies after reconnect.

### RC-DB-04 Retry attempts

- **Current:** missing for DB.
- **Target source of truth:** `[database.surreal] retry_attempts` and
  `retry_backoff_ms`; env.
- **Reload class:** true-runtime.
- **Validation:** 0…10; backoff base ≤ max.
- **Redaction:** none.
- **API:** `PUT`.
- **Tests:** transient error retried; permanent error not retried.
- **Acceptance:** the next operation uses the new policy.

### RC-DB-05 MCP server list

- **Current:** boot `Vec<McpServerConfig>`; each server is a child process;
  cost policy and task tools validated at load (`lib.rs:2568-2586`).
- **Target source of truth:** workspace settings snapshot; staged start/stop.
- **Reload class:** reconnect (child processes).
- **Validation:** unique ids; non-empty command; env names/values policy;
  `CostPolicy::parse` succeeds; task tools validate; allowed tools known.
- **Redaction:** `env` values may be secrets (gap §5.3); admin reads must mask
  them and writes should accept refs.
- **API:** `GET/PUT /api/admin/config/workspace_settings` (redacted).
- **Tests:** add starts the child and exposes tools; remove stops it; invalid
  cost policy rejected; env masked.
- **Acceptance:** adding a server makes its tools available without a process
  restart.

---

## 15. Group 9 — Restart-bound list

These items are explicitly **not** runtime-reloadable. The admin API may store
them, but the response must say `applies_on_restart` and the running process
must not change.

| ID | Item | Current mechanism | Class | Why bound |
|---|---|---|---|---|
| RC-RB-01 | Ports | `server.bind`/`server.port` (`lib.rs:2820-2824`), `PHOENIX_HOST`/`PHOENIX_PORT` (WS-06), `ENDPOINTS: OnceLock` (`ports.rs:57,103-154`, WS-10), `python.port` (`lib.rs:6296`) | restart-bound | Sockets are bound at startup; all derived URLs come from the same endpoint set. |
| RC-RB-02 | Task registration | OS service/scheduled-task install and supervisor registration (`phoenix-cli/src/server/service.rs`, WS-20; `phoenix-supervisor/src/service.rs:416-442`, WS-22) | restart-bound | The operating system owns the registration. |
| RC-RB-03 | Store sidecar | SurrealDB endpoint/path and the store task (`serve.rs:294-301`, DB-13; `server/store.rs:76`, DB-14; `durable-plugin/src/plugin.rs:94-119`, DB-15) | restart-bound | Connection, migrations and the sidecar lifecycle are process-scoped. |
| RC-RB-04 | Migrations | `PHOENIX_SCHEMA_MIGRATE_ON_START` (DB-06), `PHOENIX_LEGACY_SCHEMA_INIT` (DB-07), `PHOENIX_STORAGE_CONSOLIDATION` (DB-16), `PHOENIX_MIGRATION_REBASELINE` (DB-17) | restart-bound | Migrations are append-only and applied at startup (Plan non-goal). |
| RC-RB-05 | Binary | Code, compiled catalog (`models_generated.rs:4437-4450`), `MODEL_COUNT`/`PROVIDER_COUNT` (`rules_generated.rs:70-71`) | restart-bound | Replacing code requires a new process. |

### RC-RB-01 Ports

- **Validation:** port 1…65535; bind address parseable; no duplicate ports
  across endpoints; `PHOENIX_HOST`/`PHOENIX_PORT` override the TOML topology
  (`lib.rs:2870-2905`).
- **API:** `PUT` persists; `applies_on_restart`.
- **Tests:** env override; invalid port; endpoint derivation.
- **Acceptance:** the running server keeps its port; the next start uses the
  new one.

### RC-RB-02 Task registration

- **Validation:** service name; binary path exists; user scope.
- **API:** CLI only (`service install/uninstall/status`), not the admin API.
- **Tests:** install/uninstall in a temp home; status.
- **Acceptance:** the OS registration changes only through the CLI.

### RC-RB-03 Store sidecar

- **Validation:** endpoint XOR path (`config.rs:50-53,103-105`); no embedded
  engine; credentials resolve.
- **API:** `PUT` persists; `applies_on_restart`.
- **Tests:** endpoint override; missing service yields a clear error.
- **Acceptance:** the running store is untouched.

### RC-RB-04 Migrations

- **Validation:** checksums; no rebaseline without the explicit env; legacy init
  only with the documented guard (hardening D-3).
- **API:** none.
- **Tests:** idempotent apply against an isolated namespace on the real
  SurrealDB service.
- **Acceptance:** no migration runs at runtime reload.

### RC-RB-05 Binary

- **Validation:** startup drift warning between `MODEL_COUNT` and the runtime
  catalog once Phase 5 lands (Plan §6).
- **API:** none.
- **Tests:** drift warning emitted; no failure.
- **Acceptance:** a binary change is the only thing that requires a rebuild.

---

## 16. API surface summary

### 16.1 Existing

| Route | Source | Reads |
|---|---|---|
| `GET /api/models` | `phoenix-api/src/lib.rs:1774,1850-1956` (Inv MC-30) | boot `state.config.models` / `default_model` |
| `GET /api/config/models` | `serve.rs:1728`; `model_config_plugin.rs:192-211` | watched `ModelConfigHandle` (`catalog.len()`) |
| `POST /api/config/models/reload` | `serve.rs:1728` | forces a model-config reload |
| Operator preference get/upsert | `serve.rs:614,626` (Inv OS-05) | SurrealDB `operator_pref` rows |

### 16.2 Target admin API (Plan §5)

```
GET    /api/admin/config                     -> sections with versions (redacted)
PUT    /api/admin/config/{section}           -> { value, expected_version }
GET    /api/admin/providers/{id}/keys        -> redacted list + status
POST   /api/admin/providers/{id}/keys        -> add key (write-only)
DELETE /api/admin/providers/{id}/keys/{ref}  -> remove
POST   /api/admin/config/reload              -> force re-read from disk
```

Rules (binding):

- Owner/operator principal only.
- Every write audited (`config.write { actor, section, version, diff_summary }`).
- Optimistic version checks; `409` on stale.
- No endpoint ever returns a secret value (only ref/hint/status).
- `{section}` ∈ `model_catalog`, `operator_selections`, `plugin_enablement`,
  `workspace_settings` (`runtime_config/snapshot.rs:28-50`).
- `POST /api/admin/config/reload` re-reads files but cannot override the
  precedence chain.

### 16.3 Proposed additions from this spec

| Route | Purpose |
|---|---|
| `POST /api/admin/config/api-token/rotate` | RC-SEC-05 rotation with grace window |
| `GET /api/admin/config/status` | current version, last applied at, pending reconnects, restart-bound pending list |
| `GET /api/models?free=true` | RC-MC-05 free-model filter |

---

## 17. Verification matrix

Every row is a gate an implementer must run and record. **None has been run for
this spec.** Use the repository's real SurrealDB service for integration tests
(no embedded engine). Commands assume the workspace root.

| # | Scenario | Command / observation | Expected |
|---:|---|---|---|
| V-01 | Precedence chain | `cargo test -p phoenix-config runtime_config::precedence` | All layers override the one below; partial layers merge section-by-section |
| V-02 | Rejection keeps last good | `cargo test -p phoenix-config runtime_config::coordinator` | Rejected candidate leaves the previous `Arc` installed and emits `config.reload.rejected` |
| V-03 | Watcher debounce/backoff | `cargo test -p phoenix-config runtime_config::watch` | Debounced reload; unreadable target retried with backoff; watcher never exits |
| V-04 | Add a model live | Edit a temp `models.toml` via `PHOENIX_MODELS_CONFIG_FILE`; `curl $BASE/api/models` after 2 s | New model appears; no rebuild |
| V-05 | Malformed models file | Write invalid TOML; `curl $BASE/api/models`; check logs | Old catalog stays; HTTP 200; rejection event |
| V-06 | Operator default change | `PUT /api/admin/config/operator_selections`; start a run | New run uses it; in-flight run keeps its model |
| V-07 | Rotate provider key | Stub provider; `POST /api/admin/providers/{id}/keys`; trigger a call | Next call uses the new key; response/logs contain no value |
| V-08 | Failover on 401 | Two-key pool, first key rejected by stub | Second key used; first marked cooling/invalid; no infinite retry |
| V-09 | Remove only key | `DELETE .../keys/{ref}`; trigger a call | Clear provider error naming the provider; no panic |
| V-10 | Plugin enable | `PUT plugin_enablement`; list tools | Tools appear; disabling removes them |
| V-11 | Broken plugin import | Stage an invalid plugin version | Old version still serves tools; rejection event |
| V-12 | Secret redaction | `cargo test -p phoenix-security` plus admin-read test | `Display`/`Serialize`/`Debug` never yield a value; admin read is hint/status only |
| V-13 | Precedence after restart | Write admin overrides; restart; read effective config | Admin > env > operator > workspace > repo defaults preserved |
| V-14 | Restart-bound honesty | `PUT` a port change; read status | `applies_on_restart`; running port unchanged |
| V-15 | CORS reconnect | Change `server.cors_origins`; request with an Origin | Old router until reconnect; new headers after |
| V-16 | Scheduler cadence | Change `scheduler.tick_seconds`; observe ticks | New cadence after reschedule |
| V-17 | DB query timeout | Slow query with the timeout set | Query cancelled at the configured bound |
| V-18 | Slow-query redaction | Query above the threshold | One event; no SQL parameters or secrets |
| V-19 | Docs/links | `rg "2026-12-06-runtime-configuration-spec" docs/` | This file is referenced from the plan or index |
| V-20 | Whole gate | `cargo check -p phoenix-config -p phoenix-cli` then the targeted test suites | Clean check and tests, recorded output |

Notes:

- `$BASE` is the running gateway base URL (`http://127.0.0.1:$PHOENIX_PORT`).
- The repo has a deep unverified Cargo queue; run one Cargo at a time (`-j 1`)
  per the hardening plan's environment constraints.
- Never weaken or delete a test to make a row pass.

---

## 18. Rollout and rollback

### 18.1 Rollout

| Phase | Gate | Default |
|---|---|---|
| 0 | Inventory + startup summary event; no behaviour change | always on |
| 1 | Snapshot + watcher, wired only to `/api/config/models` and `/api/models` | `PHOENIX_RUNTIME_CONFIG=0` (off) until V-01…V-05 pass |
| 2 | Secrets + pools | off until V-07…V-09, V-12 pass |
| 3 | Admin API + audit | off until V-13, V-14 pass |
| 4 | Plugin reload + operator selections | off until V-06, V-10, V-11 pass |
| 5 | Compiled-count retirement/docs | on after the full matrix |

Rules:

- Each phase is independently shippable and gated by an env switch
  (proposed `PHOENIX_RUNTIME_CONFIG` bitmask or per-section switches).
- The boot adapter (`RuntimeConfig::from_boot`) is the fallback: with the switch
  off, behaviour must equal today's.
- Runtime writes go to the SurrealDB runtime store, never to `phoenix.toml`,
  `operator.toml` or `.env` (AGENTS.md).
- Before enabling a phase, export the runtime store (backup) and record the
  command/output evidence.

### 18.2 Rollback

| Scenario | Action | Effect |
|---|---|---|
| Bad reload | Automatic: candidate rejected | Previous snapshot stays live; no operator action |
| Bad phase | Set the phase switch off, restart | Boot behaviour returns; runtime store is ignored by the old path |
| Bad binary | Reinstall the previous binary | Old binary ignores the runtime store; no migration needed for phases 1-4 |
| Corrupt runtime store | Restore the exported backup | Last known good overrides |
| Secret leak | Rotate the leaked credential immediately; disable the admin endpoint; audit | Leak contained; incident recorded |
| `MODEL_COUNT` drift | Startup warning only (Phase 5) | No failure |

Rollback triggers: repeated rejections, latency regression, any secret in a
response/log, or a failing verification row. Rollback is per phase, not
all-or-nothing.

---

## 19. Definition of done per phase

### Phase 0 — Measurement and guardrails

- [ ] Inventory committed and linked from this spec (already `85bdb01c`).
- [ ] Startup event `config.snapshot.loaded { sections, sources }` emitted.
- [ ] No behaviour change; existing tests pass.
- [ ] Evidence recorded (command + output).

### Phase 1 — Runtime snapshot + watcher

- [ ] `RuntimeConfig` + `ConfigCoordinator` wired into the server behind a
      switch.
- [ ] Watcher covers models, providers, operator and plugin enablement with
      debounce, validate, keep-last-good and backoff.
- [ ] Precedence tests (V-01), rejection tests (V-02), watcher tests (V-03),
      live add (V-04), malformed file (V-05) pass.
- [ ] `/api/models` reads the snapshot, not `state.config`.
- [ ] No reader holds a lock while awaiting.

### Phase 2 — Secrets and credential pools

- [ ] `SecretRef` resolution per call with TTL cache and admin invalidation.
- [ ] Pools with cooldown/failover; provider clients consume them.
- [ ] Redaction tests (V-12) and rotation/failover (V-07…V-09) pass.
- [ ] No secret appears in logs, errors or admin responses.

### Phase 3 — Admin API and audit

- [ ] Routes from §16.2 with operator auth, version checks, audit rows.
- [ ] Frontend Settings › Providers & Keys is live and shows status only.
- [ ] Stale version returns 409; failed persistence returns 5xx with no swap.
- [ ] Precedence after restart (V-13) and restart-bound honesty (V-14) pass.

### Phase 4 — Plugin reload and operator selections

- [ ] Staged plugin reload with fingerprint and publish-on-complete.
- [ ] Operator selections watched and applied to new runs.
- [ ] V-06, V-10, V-11 pass.
- [ ] Broken import keeps the old version.

### Phase 5 — Compiled-count retirement and documentation

- [ ] `MODEL_COUNT` becomes a runtime read or a startup drift warning.
- [ ] This spec, the plan and `STATUS.md` are updated.
- [ ] Full matrix V-01…V-20 passes on one build, with recorded evidence.

---

## 20. Open decisions

| # | Decision | Options | Default in this spec |
|---:|---|---|---|
| D-1 | `MODEL_COUNT` retirement | runtime `catalog.len()` vs startup drift warning | drift warning first, runtime count later (Plan §6 allows either) |
| D-2 | Planner/compaction pointer names | new profile fields vs a generic `roles` map | new fields `planner_model`, `compaction_model` |
| D-3 | Provider base-URL change | reconnect vs restart-bound | reconnect |
| D-4 | Runtime store location | same SurrealDB database vs isolated namespace | isolated namespace `runtime_config` on the external service |
| D-5 | CORS reload | router rebuild vs restart | reconnect |
| D-6 | Queue sizes | keep hardcoded vs configurable | configurable, restart-bound |
| D-7 | APEX config home | `operator.toml` `[apex]` vs workspace `phoenix.toml` `[apex]` | `operator.toml` (operator policy) |
| D-8 | API token endpoint shape | dedicated rotate route vs generic section | dedicated rotate route with grace window |

---

## 21. Appendix — Inventory cross-reference

| Spec group | Inventory IDs |
|---|---|
| Model catalog | MC-01…MC-30; OS-01…OS-04 |
| Provider credentials | PC-01…PC-23; MC-08, MC-09, MC-21, MC-22 |
| Operator selections | OS-01…OS-08; MC-07 |
| Plugins | PL-01…PL-14 |
| Workspace / UI | WS-01…WS-55; FF-01…FF-19 |
| Security / policy | WS-25, WS-26, WS-38, WS-49; `Config.security`/`permissions`/`server` fields |
| Limits / scheduling / supervision | WS-05, WS-10…WS-13; `Config.server/agent/scheduler/service/delegation/orchestrator/autonomy` fields |
| Database client | DB-01…DB-22 |
| Restart-bound | WS-06, WS-10…WS-13, MC-19, MC-28; DB-06, DB-07, DB-13…DB-17 |

---

*End of specification. Nothing in this document is a claim that a gate has run.*
