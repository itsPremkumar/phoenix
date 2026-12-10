> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.

﻿# 02 â€” Phase 1 Audit: Rust crates (model config, provider contracts, kernel, CLI, models)

**Scope (read-only):** `crates/contracts/phoenix-model-config/**`, `crates/contracts/phoenix-provider-contracts/**`,
`crates/kernel/phoenix-config/**`, `crates/kernel/phoenix-core/**`, `crates/hosts/phoenix-cli/**`,
`crates/plugins/models/phoenix-models/**`, `crates/plugins/agents/phoenix-ai-types/**`,
`crates/hosts/phoenix-host-composition/**`, plus `git log --oneline bd874fa2..HEAD` and `git show` for
`14c164ce`, `9db454cf`, `98bd101d`, `2e07f2aa`, `d4ed23a0`, `0afb3012`, `e49b39fa`.
**Method:** Trail of Bits `rust-review`, `zeroize-audit`, `audit-context-building` skills. Evidence is exact
`file:line`; each finding carries an attack scenario, severity, confidence and a minimal fix. Rust-review and
zeroize findings are kept in separate sections (per the skills' boundary: rust-review does not cover zeroization).
**Constraints honoured:** no `cargo` command run, no commit, no source modified. **No actual secret value is
reproduced anywhere in this report** â€” secret handling is described by type and location only.

## Executive summary (ranked)

1. **`config models validate --json` is a weaker gate than the validator it wraps** â€” it hardcodes `schema_version = 1`,
   drops provider `display_name`, model `tiers`, cap fields and all but the first capability map, so secret-shaped
   values and schema drift pass it silently (`commands/config/models.rs:515-604,701-706`). Also silently ignores `--file`
   (`:166-171`). **High** for gate integrity.
2. **Gemini credential is placed in the request URL query string** (`phoenix-models/src/adapters.rs:287`), which flows
   into reqwest error strings, proxy logs and capture events; capture redaction is the only backstop. **High**.
3. **Panic on non-char-boundary byte slice of a provider response** (`phoenix-models/src/capture.rs:392`). **Medium**.
4. **Eight poisonable `Mutex::lock().unwrap()` calls in the catalog cache request path** (`model_catalog/cache.rs:112,143,164,200,217,284,293,351`). **Medium**.
5. **Untrusted reported cost can produce NaN/Inf billing** (`cost.rs:279-294,299-332`) â€” no finiteness guard on the
   reported value or the division result, unlike `phoenix-core::price_usage`. **Medium**.
6. **Unbounded `fs::read` before the 32 MiB cap** on a path re-read on every model resolution
   (`model_catalog/transports.rs:94-97`, `chain.rs:145-150`). **Medium**.
7. **TOCTOU between config discovery and open** (`model_config/locator.rs:222,250` â†’ `loader.rs:70-77`). **Medium**.
8. **`OnceLock` caches first-attempt results permanently** for provider presets and env names
   (`phoenix-config/src/lib.rs:3266-3279`, `ai-types/env_api_keys.rs:72-80`), so a startup miss or a later
   `reload()` is invisible to these tables. **Medium**.
9. **OAuth token and credential structs are plain `String` with derived/`Clone` copies and no zeroize-on-drop**
   (`oauth_token_fields.rs:72-77`, `credentials.rs:5-10`). **Medium**.
10. **Tier price validation accepts `nan`/`inf` and ignores cache rates** (`validate.rs:484-494`). **Medium**.

---

## 1. Architecture / trust-boundary map

```
   operator / editable files (TRUSTED-ish, but locally writable)
   config/models.toml, providers.toml, operator.toml, generated/*.json, .env
        |
        | discover() [locator.rs:165-252] -> read_source() [loader.rs:69-108]
        |   -> validate_all() [validate.rs:702+] -> ResolvedCatalog [resolve.rs]
        |   -> Arc swap in ModelConfigHandle (atomic snapshot)
        v
   phoenix-config::model_config  ---->  phoenix-host-composition routes
   (kernel; file IO + caching)          /api/config/models, /api/config/models/reload
        |                              (model_config_plugin.rs:173-228)
        | preset overlay (OnceLock) --------------+
        v                                        |
   phoenix-cli (composition root)                 |
   serve.rs:1495-1515 mounts canonical routes     |
        |                                        |
        +--> phoenix-models (Router, CatalogCache, ProviderAdapter)
        |       |                                 |
        |       +--> remote provider HTTP         |
        |       +--> remote catalog fetch (fetch.rs)
        v
   phoenix-provider-contracts / phoenix-core / phoenix-ai-types
   (pure contracts: Usage, Pricing, CostMath, CostBreakdown)
```

**Boundaries and what crosses them**

| Boundary | Untrusted input | Enforcement observed |
|---|---|---|
| Remote provider â†’ `phoenix-models` | JSON usage/cost fields, tool args, response bodies | serde parsing; `Bounded` capture; **no finiteness gate on `reported_cost`** (R-03) |
| Remote catalog â†’ `CatalogCache` | JSON body up to 8 MiB, ETag | `fetch.rs:117-144` bounded; parse-closure errors kept as last-good |
| Editable config â†’ kernel | TOML/JSON config, env var **names**, paths | schema `deny_unknown_fields`, `validate_all`, 16 MiB cap, SHA-256 provenance |
| Env â†’ kernel/CLI | secret **values** | `Secret` wrapper at config boundary; several plain-`String` copies inside (Z-02, Z-05) |
| Local filesystem â†’ discovery | paths, symlinks, file replacement | `is_file()` check-then-open (R-05/R-06); size checks after read (R-04) |
| Operator â†’ HTTP admin routes | reload requests | synchronous disk IO in async handler (R-11); auth is outside this crate's router |

`phoenix-model-config` and `phoenix-provider-contracts` are intentionally IO-free and pure; the IO, environment and
process-global caching live in `phoenix-config`, `phoenix-cli` and `phoenix-models`. That split is sound, but the
*pure* crates inherit validation gaps from the *authority projection* (R-16/R-17) rather than owning them.

---

## 2. rust-review findings

Severity is impact Ã— reachability under the observed trust model; confidence is evidence strength (High = direct code
path with concrete trigger; Medium = trigger plausible but needs a precondition; Low = needs inference).

### R-01 â€” Panic slicing redacted provider body at an arbitrary UTF-8 byte index
- **Location:** `crates/plugins/models/phoenix-models/src/capture.rs:388-395` (specifically `:392`).
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** A provider streams a response whose redacted representation exceeds `MAX_CAPTURE_BODY_BYTES` (64 KiB).
  `bounded()` slices `body[..MAX_CAPTURE_BODY_BYTES]` by **byte** offset. If byte 65536 lands inside a multi-byte UTF-8
  sequence (common with CJK/emoji tool results), Rust panics with "byte index is not a char boundary". The call is on the
  request path from `build_event()` (`capture.rs:382-384`), invoked for every captured completion/stream. An attacker
  controlling provider content (or a hostile proxy) can reliably fail requests that enable capture.
- **Fix:** Use a char-boundary-safe truncation, e.g.
  `let mut end = MAX_CAPTURE_BODY_BYTES.min(body.len()); while !body.is_char_boundary(end) { end -= 1; }`
  then slice `..end` (or `body.char_indices().take_while(...)`). Add a regression test with multibyte content crossing the cap.

### R-02 â€” Poisoned mutex panics all subsequent catalog-cache requests
- **Location:** `crates/plugins/models/phoenix-models/src/model_catalog/cache.rs:112,143,164,200,217,284,293,351`.
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** `state: Mutex<CacheState<T>>` (`:70`) is unwrapped on eight paths. If any holder panics while holding
  it â€” `read_snapshot()`/`parse` at `:125-131`, the `opts.is_current` callback at `:220`, or the `Drop` at `:351` â€”
  the mutex becomes poisoned. Every later `get()`/`refresh()`/`clear()` then panics at `.unwrap()`, taking down the
  model-resolution path for the whole process. The rest of the workspace consistently uses
  `unwrap_or_else(|e| e.into_inner())` (e.g. `credentials.rs:51`, `env_api_keys.rs:52`, `capture.rs:71`), so this is
  an inconsistency, not an intentional policy.
- **Fix:** Replace all eight with `lock().unwrap_or_else(|poisoned| poisoned.into_inner())`, matching the codebase convention.

### R-03 â€” Non-finite reported cost yields NaN/Inf billing from untrusted usage JSON
- **Location:** `crates/contracts/phoenix-provider-contracts/src/cost.rs:279-294` (`reported_cost`) and `:299-332`
  (`scale_to_reported_cost`, division at `:306`, components at `:308-311`).
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** `convert.rs:464-483` (outside scope, read for reachability) feeds provider JSON straight into
  `reported_cost()`. The filter `filter(|cost| *cost > 0.0)` admits positive infinities and does not reject
  non-finite values; `scale_to_reported_cost` then computes `reported / estimated_total` with no finiteness check.
  With a tiny but positive estimate and a huge reported cost, `scale` overflows to infinity and the breakdown becomes
  `Inf`/`NaN`. Those values are stored in `UsageCost` and later serialized; `serde_json` refuses to serialize NaN,
  turning a billing bug into a request failure. `phoenix-core::price_usage` (`cost.rs:104-106,129`) *does* gate on
  `is_finite() && >= 0.0`, so the unified CostMath refactor left the two call sites with different validity rules.
- **Fix:** In `reported_cost`, require `cost.is_finite()`; in `scale_to_reported_cost`, return `breakdown` unchanged
  (or `None`) when `reported`/`scale` is not finite, before writing components. Prefer a shared `CostMath::sanitize`
  used by both wrappers so the gates cannot drift again.

### R-04 â€” Full file read before size cap on every model resolution
- **Location:** `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:93-97`; called from
  `model_catalog/chain.rs:145-150` (`runtime_catalog_models`, documented as "re-read on every call") and `:170-175`.
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** `std::fs::read(path)` allocates to the file's full size **before** `bytes.len() > MAX_RUNTIME_CATALOG_BYTES`
  (32 MiB) is checked. A local actor who can replace/truncate the generated catalog with a sparse multi-gigabyte file
  (or a symlink to one, see R-05) forces an unbounded allocation per `resolve()` call â€” a memory-exhaustion DoS in a
  hot request path. `loader.rs:82` demonstrates the correct pattern (`file.take(MAX + 1)`).
- **Fix:** Open the file and use `Take` (as `loader.rs:69-108` does), or check `metadata().len()` **and** cap the read;
  reject on both.

### R-05 â€” TOCTOU between config discovery and use (symlink/file swap)
- **Location:** `crates/kernel/phoenix-config/src/model_config/locator.rs:221-228` (env override `is_file()`),
  `:248-251` (candidate `find(|c| c.is_file())`); consumed by `loader.rs:69-77` and `watch.rs:60-70`.
- **Severity:** Medium Â· **Confidence:** Medium (requires local write access to a search directory).
- **Scenario:** Discovery records only a path after checking `is_file()`; the later `File::open` (`loader.rs:77`) and
  the watcher's `metadata()` (`watch.rs:64`) act on whatever the path points to *then*. A local unprivileged process
  with write access to a `.phoenix/` ancestor (or to the env-override path) can swap in a symlink between the two,
  injecting model IDs, provider base URLs, prices, or a fake provenance stamp. The stamped `(len, mtime, sha256)` in
  `loader.rs:98-106` is computed from metadata of one inode and bytes of another, so the hash gate cannot detect the swap.
- **Fix:** Use `O_NOFOLLOW` where available (or `symlink_metadata` + compare `(dev, ino)` from `MetadataExt`),
  or open once and validate the opened handle (`metadata()` on the `File`) rather than re-checking the path. Hash the
  bytes actually read and stamp from the same open handle.

### R-06 â€” Metadata-then-open size check is check/use inconsistent
- **Location:** `crates/kernel/phoenix-config/src/model_config/loader.rs:70-77` and `:93-106`.
- **Severity:** Low Â· **Confidence:** Medium.
- **Scenario:** `fs_metadata(path)` supplies `len` used for `Vec::with_capacity(len)` and the provenance `mtime`, then a
  *separate* `File::open` supplies the bytes. The `take(MAX+1)` bounds memory, so this is not R-04, but a swap yields
  a `SourceStamp` describing a different file than the parsed content, weakening the watcher's hash/mtime gate
  (`watch.rs:131`).
- **Fix:** Call `file.metadata()` on the opened handle and use that for both the cap and the stamp.

### R-07 â€” `OnceLock` caches first-attempt results permanently (stale/failed authority)
- **Location:** `crates/kernel/phoenix-config/src/lib.rs:3266-3279` (`PRESETS_FROM_AUTHORITY`) and
  `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:72-80` (`ENV_REGISTRY`); onboarding equivalent at
  `crates/hosts/phoenix-cli/src/ops/onboard.rs:91-100` (`provider_authority`), mapping report at
  `crates/contracts/phoenix-provider-contracts/src/canonical.rs:171-178`.
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** Both registries call `get_or_init` **once per process**. If the authority file is absent, malformed or
  temporarily unreadable at first use (startup ordering, first request before install), the empty/legacy table is
  cached forever â€” even after `ModelConfigHandle::reload()` installs a good snapshot. Conversely, a later edit to
  `providers.toml` (new prefix, changed `api_key_env`, changed alias) never reaches these consumers, despite the
  atomic snapshot being designed for live reload. This defeats the "authority-backed shim" intent of `98bd101d`.
- **Fix:** Derive both tables from the already-atomically-swapped `ModelConfigHandle::snapshot()` on each lookup (cheap
  `Arc` clone + map lookup), or keep the `OnceLock` as an immutable fallback and add a generation/epoch check that
  rebuilds when the snapshot generation changes. Never cache a *failure* as authoritative.

### R-08 â€” `Box::leak` interning has no release path on config change
- **Location:** `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:84-85`,
  `crates/kernel/phoenix-config/src/lib.rs:3475-3480`, `crates/hosts/phoenix-cli/src/ops/onboard.rs:162-163`,
  `crates/kernel/phoenix-core/src/redact.rs:383-385`.
- **Severity:** Low Â· **Confidence:** High.
- **Scenario:** Runtime strings are leaked to satisfy `&'static str` APIs. The leak is bounded by the authority size for
  a single init, but combined with R-07 a config change both leaks new strings and keeps the old ones reachable; a
  long-lived process that repeatedly re-initialises (tests, embedded hosts) accumulates them. `redact.rs` leaks only
  detection **patterns**, not secret values â€” that site is informational, not a zeroize concern.
- **Fix:** Keep as-is only where the value is truly process-lifetime; otherwise store `Arc<str>`/`String` in the
  cached struct and return `&str` with the struct's lifetime, or bound the interner and reject new distinct values.

### R-09 â€” Mapping report `Lazy` never observes catalog changes
- **Location:** `crates/contracts/phoenix-provider-contracts/src/canonical.rs:171-178` with fallback at `:129-169`.
- **Severity:** Low Â· **Confidence:** High.
- **Scenario:** `mapping_report()` is a `Lazy` that reads either `PHOENIX_MAPPING_REPORT_FILE` or the generated catalog
  once. After `98bd101d` set `MAPPING_REPORT_RELATIVE` to `""` (`:106`), the generated-catalog fallback is the only
  default; edits to `config/generated/model-catalog.json` at runtime are invisible to wire-name lookups. The
  `.expect("mapping array")` at `:162` is logically infallible (the `or_insert_with` just inserted a `Value::Array`),
  so it is not a practical panic path.
- **Fix:** Re-derive from the current snapshot, or document the mapping view as immutable and require an explicit
  process restart after catalog changes.

### R-10 â€” `.expect()` on an engine-produced JSON shape in an async route
- **Location:** `crates/hosts/phoenix-cli/src/server/serve.rs:2364-2366`.
- **Severity:** Low Â· **Confidence:** Medium.
- **Scenario:** `outcome.as_object().expect("the outcome is always a JSON object")` assumes an executor always returns
  an object. A plugin/engine returning `null`, a string or an array (malformed output, version skew) panics inside the
  async task handling the request; with `panic=unwind` the connection dies, with `panic=abort` the process dies.
- **Fix:** `if let Some(obj) = outcome.as_object()` and otherwise log + skip the merge, leaving the recorded body intact.

### R-11 â€” Blocking disk IO inside async HTTP handlers
- **Location:** `crates/hosts/phoenix-host-composition/src/model_config_plugin.rs:214-228` (`reload`) and
  `crates/hosts/phoenix-config` (loader) called synchronously from it; `phoenix-core/src/cost.rs:321-327`
  (`GeneratedPricingHandle::from_runtime_disk`, re-read per price lookup).
- **Severity:** Low Â· **Confidence:** High.
- **Scenario:** `handle.reload()` performs discovery + three file reads + TOML parse + full validation on the async
  runtime thread. A large or slow config file (or a slow disk) stalls unrelated requests on that worker. The pricing
  handle re-reads `config/generated/model-pricing.json` from disk on every `price_usage_default` call
  (`phoenix-core/src/cost.rs:239-248`), multiplying the cost.
- **Fix:** Wrap `reload()` in `tokio::task::spawn_blocking`; cache the pricing file with the same generation check
  used by the model snapshot (and the same bounded-read pattern as `loader.rs:82`).

### R-12 â€” `expect()` in a `OnceLock` initializer reached from async fetch
- **Location:** `crates/plugins/models/phoenix-models/src/model_catalog/fetch.rs:68-75`.
- **Severity:** Low Â· **Confidence:** Medium.
- **Scenario:** `http_client_builder().build().expect("catalog reqwest client")` panics if the TLS/client builder
  fails (e.g. damaged platform cert store). Because `fetch()` is async and may be the first catalog operation, the
  panic surfaces in a request task. `OnceLock` itself recovers on retry, but the first caller is lost.
- **Fix:** Store `Result<Client, ...>` in the `OnceLock` and map the error to `FetchError::Transport`.

### R-13 â€” Second lock-poisoning `expect()` in catalog chain
- **Location:** `crates/plugins/models/phoenix-models/src/model_catalog/chain.rs:159-168` (`:162`).
- **Severity:** Low Â· **Confidence:** Medium.
- **Scenario:** `phoenix_scope_seen.lock().expect("scope observation lock")` â€” `credentials_changed()` is called during
  model resolution; a poisoned lock turns a cache-observation helper into a request-path panic.
- **Fix:** Same as R-02 (`unwrap_or_else(|e| e.into_inner())`).

### R-14 â€” Tier prices bypass the finite/non-negative price gate
- **Location:** `crates/contracts/phoenix-model-config/src/validate.rs:468-494`.
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** Base rates are checked with `!value.is_finite() || value < 0.0` (`:475`), but tier prices are checked
  only with `tier.input < 0.0 || tier.output < 0.0` (`:486`). TOML accepts `nan`, `inf` and `-inf` as float literals;
  `NaN < 0.0` is false, so `input = nan` in a tier passes validation. Tier `cache_read`/`cache_write` (schema
  `:88-91`) are not checked at all. `Pricing::estimate_cost` (`canonical/model.rs:81-95`) selects a tier first, so a
  poisoned tier overrides an otherwise valid base rate and produces NaN/Inf costs. Also note the duplicate
  `ModelEntry.tiers` field (`schema.rs:128`) is never validated â€” only `cost_per_million.tiers` is.
- **Fix:** Apply the same `is_finite() && >= 0.0` check to all four tier rates, and validate `ModelEntry.tiers` too
  (or remove the duplicate field). Emit `E_PRICE_INVALID` for both.

### R-15 â€” Integer overflow / wrap in `Usage` aggregation
- **Location:** `crates/kernel/phoenix-core/src/model.rs:223-225` (`total_tokens`) and `:227-233` (`accumulate`).
- **Severity:** Medium Â· **Confidence:** Medium.
- **Scenario:** `u64 + u64` on token counts sourced from provider responses and accumulated across turns. In a debug
  build this panics; in release it wraps to a small number, under-reporting token usage and therefore cost/budgets.
  `TokenCounts::total()` in `cost.rs:57-64` shows the intended pattern (`saturating_add`).
- **Fix:** Use `saturating_add` in `total_tokens()` and `accumulate()` (and for cached/reasoning token sums).

### R-16 â€” `validate --json` silently ignores `--file`
- **Location:** `crates/hosts/phoenix-cli/src/commands/config/models.rs:166-171` and `:701-706`.
- **Severity:** Medium Â· **Confidence:** High.
- **Scenario:** The legacy branch honours `args.file` (`:174-179`, albeit as a skip notice); the new `--json` branch
  returns `validate_with_rust()` **before** reading it, which always calls `load_catalog(true)` (`:485-505`) against
  discovered authority files. A user who runs `... validate --json --file <candidate>` gets a verdict about the
  *authority files*, not the candidate â€” a false "clean" result for the file under review.
- **Fix:** Either reject the combination (`--json` conflicts with `--file` via clap `conflicts_with`) or implement a
  file-scoped projection for `--json` and honour it. Do not silently discard an explicit validation target.

### R-17 â€” `validate --json` re-typing drops fields and hardcodes schema_version (gate bypass)
- **Location:** `crates/hosts/phoenix-cli/src/commands/config/models.rs:515-604`, especially `:522-541` (model rows),
  `:551-565` (provider rows), `:573-603` (operator rows), `:604-608` (`schema_version: 1`).
- **Severity:** High Â· **Confidence:** High.
- **Scenario:** `validate_all` is only as strong as the data handed to it. The `--json` adapter drops:
  provider `display_name` (so the `E_ENV_VALUE` secret scan at `validate.rs:369-375` cannot see a credential placed
  there), model `tiers`, `Cap.tags`/`context_window_cap`, and all capability maps except `.first()` (`:524`). Worse,
  `schema_version` is hard-coded to `1` for all three configs (`:545,568,604`), so `check_schema_version`
  (`validate.rs:381-392`) can never fire in `--json` mode. Any gate that adopts `--json` therefore reports success for
  configs the direct Rust validator would reject. This is a refactor-specific regression introduced by `9db454cf`.
- **Fix:** Project **every** field of the authority into the typed contracts (derive the row from the typed config's
  serialization rather than a hand-written subset), and carry the real `schema_version` from the projection into
  `ModelsConfig`/`ProvidersConfig`/`OperatorConfig`. Add a parity test that runs both the legacy gate and
  `validate_with_rust` over a fixture containing: a secret-shaped `display_name`, a tier, a second capability map,
  and `schema_version = 2`, and assert identical codes.

### R-18 â€” Precision loss in cost math for large token counts
- **Location:** `crates/contracts/phoenix-provider-contracts/src/cost.rs:96-100` and `:147-158`.
- **Severity:** Low Â· **Confidence:** Medium.
- **Scenario:** `u64` token counters (provider-controlled) are cast to `f64` before arithmetic; above 2^53 the value
  is rounded, so per-million cost can be skewed. The `#[allow(clippy::cast_precision_loss)]` annotations document but
  do not bound the effect. Impact is financial accuracy, not memory safety.
- **Fix:** If exact accounting matters, accumulate in `u128` and convert only the final quotient, or clamp token
  counters to a documented maximum at ingestion.

### R-19 â€” Foreign-key check weakened by canonical-prefix policy
- **Location:** `crates/contracts/phoenix-model-config/src/validate.rs:736-758`; spec decision at
  `config/spec/model-config-invariants.json` (`model_provider_canonical_prefix_policy`).
- **Severity:** Low Â· **Confidence:** High.
- **Scenario:** A model whose `provider` has no `providers.toml` record is accepted whenever the canonical id's prefix
  equals the provider string and matches `PROVIDER_ID_PATTERN`. This is intentional (added for the 232 prefix records),
  but it means the FK invariant is no longer "provider must be declared" â€” a typo that happens to look like a prefix
  is accepted. Track as a documented trust-boundary relaxation, not a bug, but ensure the JS gate applies the same rule.
- **Fix:** If unintended, emit a warning-level issue (`E_FK_PROVIDER_MISSING` with a `prefix-fallback` note) so the
  relaxation is visible; keep the hard error for malformed ids.

### R-20 â€” Error-code registry and emitted codes are not symmetric
- **Location:** `crates/contracts/phoenix-model-config/src/validate.rs:609-618` emits `E_ALIAS_COLLISION`,
  `:762-783` emits it again; `rules_generated.rs` `CODES` has no `E_ALIAS_COLLISION` entry. The parity test
  (`validate.rs:1140+`) checks only registryâ†’emitted, not emittedâ†’registry.
- **Severity:** Low Â· **Confidence:** High.
- **Scenario:** `validation_json` (`models.rs:678-696`) defaults unknown codes to `"error"`, so behavior today is
  acceptable, but a future severity change in the spec for `E_ALIAS_COLLISION` would not propagate.
- **Fix:** Add the code to the spec and regenerate; extend the parity test to assert `emitted âŠ† registry âˆª {JS-only codes}`.

---

## 3. zeroize-audit findings

Per the zeroize skill's evidence thresholds: these are **source-level** findings (`MISSING_SOURCE_ZEROIZE`,
`SECRET_COPY`, secret-in-error/log). No `cargo`/nightly/LLVM-IR step was run, so "optimized away" and
"stack retention" claims are **not** made. No secret values are printed below.

### Z-01 â€” Gemini API key embedded in URL query string
- **Location:** `crates/plugins/models/phoenix-models/src/adapters.rs:273-291` (`:287`).
- **Severity:** High Â· **Confidence:** High (`MISSING_SOURCE_ZEROIZE` + disclosure path).
- **Scenario:** For `ProviderKind::Gemini`, `endpoint()` appends `?key=` + the exposed credential to the URL. That
  URL is passed to reqwest (`:303-304`, `:342-343`) and to `build_event` as the captured `url`
  (`:256-268`, `capture.rs:375`). Query strings are routinely persisted by proxies, error messages and HTTP logs;
  capture redaction (`capture.rs:259-267` registers the secret; `:375` redacts the URL) is the only mitigation and is
  disabled when `capture_provider_traffic` is off (`capture.rs:256-258`). The `format!` at `:287` also creates an
  extra plain `String` copy that is dropped without zeroization.
- **Fix:** Send the key in the `x-goog-api-key` header (the code already checks for that header at `:281-285`), and
  never place credentials in URLs. Keep the redactor registration as defence in depth.

### Z-02 â€” Environment secret values read into plain `String` and discarded
- **Location:** `crates/kernel/phoenix-config/src/lib.rs:3674` (`std::env::var(first).is_ok_and(...)`).
- **Severity:** Medium Â· **Confidence:** High (`MISSING_SOURCE_ZEROIZE`).
- **Scenario:** To decide whether a configured env var is set, the full credential value is materialized as a
  `String`, consumed by `is_ok_and`, and dropped without zeroization. The config stores only `env:NAME` (good), but
  the transient heap copy survives until reused. This check runs for every provider on every `Config::load`.
- **Fix:** Use a zeroizing wrapper (`Zeroizing<String>` / `phoenix_security::Secret`) for the probed value, or track
  presence without buffering the value where the platform API allows.

### Z-03 â€” OAuth token containers are plain `String` with derived `Debug`
- **Location:** `crates/plugins/agents/phoenix-ai-types/src/oauth_token_fields.rs:72-77` (`ValidatedTokenFields`
  with `access: String`, `refresh: String`, `#[derive(Debug, Clone, PartialEq)]` at `:72`), populated at `:99-112`.
- **Severity:** Medium Â· **Confidence:** High (`MISSING_SOURCE_ZEROIZE`; secret-in-error risk).
- **Scenario:** Access and refresh tokens received from an OAuth responder are stored in ordinary `String`s with no
  `ZeroizeOnDrop`, and the derived `Debug` prints both fields verbatim. Any `unwrap_or_else(|e| panic!("{e:?}"))`,
  `tracing::debug!(?fields)` or error chain carrying this type leaks live credentials. `Clone` silently creates
  further untracked copies.
- **Fix:** Wrap fields in `secrecy::SecretString` (or `Zeroizing<String>`), implement `Debug` manually to print only
  a redaction marker, and derive `ZeroizeOnDrop`. Update the call sites in the OAuth flows accordingly.

### Z-04 â€” Credential pool holds secrets in plain `String` with `Clone`
- **Location:** `crates/plugins/models/phoenix-models/src/credentials.rs:5-10` (`Credential.secret: String`,
  `#[derive(Clone, PartialEq, Eq)]`).
- **Severity:** Medium Â· **Confidence:** High (`MISSING_SOURCE_ZEROIZE`, `SECRET_COPY`).
- **Scenario:** `Credential` derives `Clone`, so any caller cloning a credential creates an untracked copy of the
  secret; `CredentialPool::new` (`:31-39`) takes `Vec<Credential>` by value and sorts it, moving (and potentially
  reallocating) secrets. There is no zeroization on drop. The custom `Debug` at `:12-19` correctly omits `secret`,
  and its regression test at `:147-152` proves that â€” keep it.
- **Fix:** Change `secret` to a zeroizing secret type, implement `ZeroizeOnDrop`, and avoid deriving `Clone` (or
  implement it explicitly with documented copies).

### Z-05 â€” Private key copied into a plain `String` for the link client
- **Location:** `crates/hosts/phoenix-cli/src/server/serve.rs:1521-1534`, specifically `:1522-1526`.
- **Severity:** Medium Â· **Confidence:** High (`SECRET_COPY`).
- **Scenario:** `config.phoenix_link.private_key` is `expose()`d, resolved, then copied again with
  `.map(|resolved| resolved.expose().to_string())` and passed as `private_key` to `PhoenixLinkConfig`. The `String`
  copy is outside the `Secret` wrapper and is dropped without zeroization; it lives as long as the link client config.
- **Fix:** Pass the `Secret` (or `Zeroizing<String>`) through to the client without an intermediate plain `String`,
  or wrap the final value in a zeroizing container before handing it over.

### Z-06 â€” Request logger serializes payload and model config without redaction
- **Location:** `crates/contracts/phoenix-provider-contracts/src/request_log.rs:66-88` (`start_log`) and `:100-133`.
- **Severity:** Medium Â· **Confidence:** Medium (`SECRET_COPY` / log disclosure, depends on caller payload).
- **Scenario:** `start_log` writes `json!({"model_config": model_config, "input": payload})` verbatim to the installed
  `RequestLogger`. Unlike the capture path (`capture.rs:356-385`), no `Redactor` is applied. Any credential included
  in a prompt, tool argument or model config by a user/provider is persisted in the request log in cleartext.
- **Fix:** Route both `data` and `error` through the same `Redactor` used by capture, or document and enforce that
  callers pass only redacted payloads. Add a test asserting a registered secret never appears in the serialized log line.

### Z-07 â€” Malformed tool-argument error embeds a snippet of untrusted output
- **Location:** `crates/contracts/phoenix-provider-contracts/src/json.rs:130-169` (`:142-157` snippet, `:166-169` message).
- **Severity:** Low Â· **Confidence:** Medium (secret-in-error string).
- **Scenario:** `truncation_error_message` appends the last 80 characters of model-generated tool arguments to an
  error shown to users and likely logged. A model that echoes a credential from conversation context places it in
  the error string. This is not a stack/heap retention issue, but it is a disclosure channel the zeroize skill asks
  us to flag.
- **Fix:** Redact the snippet with the shared redactor before formatting, or omit the snippet and log only length/truncation state.

### Z-08 â€” Validation messages echo config values
- **Location:** `crates/contracts/phoenix-model-config/src/validate.rs:394-415` (`:413`), `:435-441` (`:440`),
  `:502-519` (`:517`), `:544-560` (`:549,559`), `:609-618` (`:615`), `:860-865` (`:864`).
- **Severity:** Low Â· **Confidence:** Medium.
- **Scenario:** These messages interpolate the *value* of IDs/aliases/provider ids into `ConfigIssue.message`, which
  is returned over HTTP (`model_config_plugin.rs:196-211,217-227`) and printed by the CLI. The secret scanner itself
  is careful (`:369-375` reports only the path, never the value â€” **good**, keep it), but a credential accidentally
  placed in one of these fields would be echoed by a different rule.
- **Fix:** Truncate/quote identifiers with a redaction check (`looks_like_secret`) before interpolating, or keep
  values in `path` only and use generic messages.

### Z-09 â€” JWT payload decode leaves claims in memory
- **Location:** `crates/plugins/agents/phoenix-ai-types/src/oauth_helpers.rs:20-38` (`:27-31`).
- **Severity:** Low Â· **Confidence:** Medium (`SECRET_COPY` of claims, not of the token itself).
- **Scenario:** `extract_account_id` base64-decodes the middle JWT segment into a `Vec<u8>` and then a
  `serde_json::Value`; both are dropped without zeroization. The account ID is returned as a plain `String`. The
  token itself is only borrowed, so this is a claim-retention issue rather than a full credential copy.
- **Fix:** Wrap the decoded bytes/value in `Zeroizing<Vec<u8>>` where practical; avoid retaining the full payload when
  only one claim is needed.

### Z-10 â€” Informational: `Box::leak` sites do not hold secret values
- **Location:** `env_api_keys.rs:84-85` (env **names**), `phoenix-config/src/lib.rs:3475-3480` (env **names**),
  `onboard.rs:162-163` (env names / base URLs), `phoenix-core/src/redact.rs:383-385` (detection **patterns**).
- **Assessment:** Not findings under the zeroize skill â€” these are names/patterns, not credentials. Recorded here so
  the next auditor does not re-file them. The memory-growth aspect is tracked as R-08 (rust-review).

---

## 4. Refactor-specific regression risks

### 4.1 CostMath wrappers (`14c164ce`) â€” FP order, cached fallback, free short-circuit
- **FP order preserved:** `CostMath::per_million` (`cost.rs:96-100`) keeps `rate / 1e6 * tokens`; `breakdown`
  (`:105-123`) keeps per-component order and the cache-write override; `estimate_total` (`:147-159`) keeps the legacy
  "sum products, then divide" order and the `.max(0.0)` cache clamp; `core_total` (`:127-131`) keeps fresh/cached/output
  order. The bit-for-bit parity corpus at `:479-730` covers chat, cached-input, free and tiered cases. **Low risk.**
- **Cached fallback divergence:** `Pricing::estimate_cost` (`canonical/model.rs:79-115`) and registry
  `estimate_cost` (`phoenix-models/registry.rs:250-275`) still differ: the canonical path clamps cached tokens to the
  input count, the registry path uses `saturating_sub` and does **not** read tier prices. This was true before the
  refactor but is now easier to miss because both call the same `CostMath`. Keep two parity fixtures, not one.
- **Free short-circuit:** `phoenix-core::price_usage` returns `Some(0.0)` for free costs before doing math
  (`cost.rs:108-110`), while `CostMath::breakdown` would still compute from zero rates. The registry's `is_usable()`
  gate (`registry.rs:254-256`) treats an all-zero price as *unusable* (`model.rs:72-85`) and returns `None`, so a free
  model is costed as `Some(0.0)` in phoenix-core but `None` in the registry. **Medium** behavioural divergence to
  resolve explicitly (no feature removal: make both gate through one `CostMath::is_free` helper).
- **Validity gate drift:** only phoenix-core gates `is_finite` (R-03); `breakdown`/`estimate_total` do not. Fix with a
  shared sanitizer.

### 4.2 Generated rules consumer (`9db454cf`, `2e07f2aa`)
- `rules_generated.rs` is a generated artifact with a recorded spec SHA-256 (`:1-4`); the Rust validator interprets
  regex patterns with a hand-written engine (`validate.rs:48-149`). Risk: the interpreter supports only anchored
  `[...]` classes with `?/*/+`; a future spec pattern using alternation, escapes or `{n,m}` would silently return
  `false` (`:144-146`) and fail **open**. **Medium** â€” add a generator-side assertion that every published pattern
  parses, and fail validation closed (emit `E_SCHEMA_VERSION`/a new code) when a pattern is unsupported.
- `PROVIDER_COUNT` moved 205 â†’ 232 while the JS/Rust count gate `E_COUNT_MISMATCH` is JS-only (spec `engines`)
  and the Rust validator does not check counts. A stale generated constant therefore cannot fail a Rust-only run.
  **Low/Medium** â€” mirror the count invariant in `validate_all` or make `--json` report it.
- `looks_like_secret` (`:178-216`) now derives minimum lengths from prefix character classes; the opaque-token
  branch (`:208-215`) is unchanged. Review the derived `min_len` when adding vendor prefixes â€” an all-uppercase
  prefix with a lowercase-bearing variant can change from "decisive" to "length-gated" unnoticed. CI parity gate with
  the JS checker is the mitigation; keep the fixtures in sync.

### 4.3 Provider preset authority overlay (`98bd101d`)
- Covered by R-07/R-08: `OnceLock` freezes the first result; `Box::leak` interns names; disabled providers (now
  allowed to have an empty `base_url` by `2e07f2aa`) are included in `runtime_preset_index`
  (`lib.rs:3379-3389`) even though `Config::load` filters them out at `:1570`, so a disabled id can be selected as a
  preset and yield a provider with no endpoint (`:3618` skips inserting an empty base URL). **Medium** â€” filter
  `entry.enabled` in the runtime index.
- `runtime_wire_kind_str` (`lib.rs:3463-3469`) maps any unknown protocol to `open_ai_compatible` while
  `runtime_wire_kind` (`:3450-3460`) uses a wildcard arm; future authority-only variants will be silently
  mis-classified rather than rejected. **Low** â€” validate the vocabulary instead of wildcarding.

### 4.4 `validate.rs` FK / alias changes (`9db454cf`)
- Canonical-prefix FK relaxation (`:744-758`) and alias-bridged caps (`:727-734`, `:827-831`) are both spec-sanctioned,
  but the alias bridge requires the alias target to be a canonical id; chained aliases are filtered out and then
  reported as `E_FK_MODEL_MISSING` (`:860-865`). If the generator ever emits aliasâ†’alias, caps break. **Low**.
- Cap provider check (`:867-875`) still requires an exact `providers.toml` id and does **not** apply the
  canonical-prefix relaxation used for models â€” asymmetric FK policy. **Low**.
- Tier price validation gap: R-14.

### 4.5 CLI `validate --json` (`9db454cf`)
- R-16 (`--file` ignored) and R-17 (field loss + hardcoded schema version) are the material regressions.
- `issue_line()` (`models.rs:621-676`) is best-effort and returns `0` for operator issues; consumers must not treat
  `line: 0` as a valid source location. **Low**, document in the flag help.
- `validation_json()` (`:678-696`) defaults unknown codes to `"error"`; combined with R-20 this masks registry drift.

---

## 5. Prioritized remediation list (minimal patches, no feature removal)

| # | Finding | Minimal patch | Effort |
|---|---|---|---|
| 1 | R-17, R-16 (`validate --json` gate bypass) | Project all authority fields + real `schema_version`; make `--file` conflict with `--json`; add a two-gate parity fixture. | S |
| 2 | Z-01 (Gemini key in URL) | Move credential to `x-goog-api-key` header in `adapters.rs:273-291`; keep header-detection branch as the single path. | S |
| 3 | R-02, R-13 (lock poisoning) | Replace 9 `lock().unwrap()/expect()` calls with `unwrap_or_else(\|e\| e.into_inner())`. | S |
| 4 | R-01 (UTF-8 slice panic) | Char-boundary-safe truncation in `capture.rs:388-395` + regression test. | S |
| 5 | R-03, 4.1 (cost finiteness drift) | Add `CostMath::sanitize` (finite + non-negative) and call it from `reported_cost`, `scale_to_reported_cost`, `breakdown`, `estimate_total`; unify free/zero handling. | Sâ€“M |
| 6 | R-04 (unbounded read) | Switch `transports.rs:94` to `File::take(MAX_RUNTIME_CATALOG_BYTES + 1)`; check `file.metadata().len()`. | S |
| 7 | Z-03, Z-04 (token/credential containers) | Introduce a shared zeroizing secret type in `phoenix-ai-types`/`phoenix-models`; manual `Debug`; derive `ZeroizeOnDrop`. | M |
| 8 | R-07, 4.3 (stale registries) | Rebuild preset/env/onboard tables from the generation-bearing snapshot; never cache a failed load as authoritative; filter disabled providers. | M |
| 9 | R-05, R-06 (TOCTOU) | Open once with `O_NOFOLLOW`/compare `(dev,ino)` and stamp from the opened handle. | M |
| 10 | Z-02, Z-05, Z-06, Z-07, Z-08 | Wrap probed env values and link keys in zeroizing types; apply the capture `Redactor` to request logs and error snippets; avoid echoing config values. | M |
| 11 | R-14, R-15 (validation/overflow) | Finite+non-negative check for all tier rates and `ModelEntry.tiers`; `saturating_add` in `Usage`. | S |
| 12 | R-10, R-11, R-12, R-18, R-19, R-20 | Defensive `as_object`, `spawn_blocking`, `Result` in `OnceLock`, exact token accounting, symmetric code registry, document FK relaxation. | Sâ€“M |

Sequencing note: items 1â€“6 remove the concrete gate-bypass/DoS/disclosure paths and are safe to land independently.
Items 7â€“10 change secret types and public signatures; land them together with call-site updates. Item 8 should be
coordinated with the existing atomic-snapshot generation counter so no second source of truth is introduced.

---

## 6. Confidence + coverage limits

**Method limits.** No `cargo`, `cargo check`, nightly, MIR/LLVM-IR or assembly step was run (explicit constraint), so:
- Zeroize findings are **source-level only**. No `OPTIMIZED_AWAY_ZEROIZE`, `STACK_RETENTION` or `REGISTER_SPILL`
  claim is made; those require compiler evidence the zeroize skill treats as non-negotiable.
- No PoC was compiled or executed; severity reflects code-path reasoning, not a demonstrated exploit.
- Test suites were not run. Where a test existed in source (e.g. the CostMath parity corpus, `credentials.rs`'s
  "secret never printed" test) it was read as evidence of intent, not as a passing result.

**Coverage.** All files listed in the scope were enumerated via `git ls-files`; the following were read in full or in
targeted sections: `cost.rs`, `validate.rs`, `rules_generated.rs`, `schema.rs`, `resolve.rs` (contracts);
`canonical.rs`, `canonical/model.rs`, `request_log.rs`, `json.rs` (provider contracts); `lib.rs`, `locator.rs`,
`loader.rs`, `watch.rs` (config); `cost.rs`, `model.rs`, `redact.rs` (core); `cli.rs` diff,
`commands/config/models.rs`, `server/serve.rs`, `config/secrets.rs`, `ops/onboard.rs` (CLI); `capture.rs`,
`adapters.rs`, `credentials.rs`, `router.rs`, `registry.rs`, `model_catalog/{cache,chain,fetch,transports}.rs`
(models); `env_api_keys.rs`, `oauth_helpers.rs`, `oauth_token_fields.rs`, `models.rs`, `models_generated.rs`
(ai-types); `model_config_plugin.rs` (composition). Large request-handler bodies outside the named scope
(`phoenix-api`, `phoenix-ai-providers`) were consulted only for reachability (e.g. `convert.rs:450-486`) and were
**not** audited.

**Explicitly unaudited / deferred:**
- FFI and `unsafe`: no `unsafe` block exists in the named scope except test code (`phoenix-cli/src/commands/tui.rs:101`).
  Platform FFI lives in `phoenix-agent-types-platform`, `phoenix-sandbox`, `phoenix-computer` and is out of scope â€”
  the `unsafe-boundary` cluster is therefore **not covered** by this report.
- `phoenix-cli` files not read in detail (all of `cognitive/**`, `governance/**`, most of `ops/**` and `server/**`) may
  contain additional panic/logging issues; this report is risk-first, not exhaustive.
- Async cancellation was checked in `model_catalog/cache.rs` (`SettleOnDrop` at `:340-363` correctly settles
  cancelled drivers and notifies waiters) and `watch.rs` (cooperative token, join-on-drop); it was not checked across
  the wider CLI server.
- Lock poisoning in files other than `cache.rs`/`chain.rs`/`credentials.rs`/`env_api_keys.rs`/`capture.rs` was not
  enumerated exhaustively.
- The generated-rules JS interpreter parity (`scripts/check-model-config.mjs`, `generate-model-rules.mjs`) was read
  only via the commit diffs, not line-by-line; JS-side gate parity is asserted by the repo's own QA gates, not by
  this audit.

**Overall confidence:** High for findings R-01, R-02, R-03, R-04, R-07, R-14, R-16, R-17, Z-01â€“Z-05; Medium for
R-05, R-06, R-10, R-13, R-15, Z-06â€“Z-09; Low for R-08, R-09, R-11, R-12, R-18, R-19, R-20 (design/robustness
concerns that need a runtime or cross-crate check to confirm impact).
