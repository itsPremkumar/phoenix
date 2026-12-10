# 01 — Phase 1 Audit: Model Configuration Subsystem

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Scope:** `config/spec/model-config-invariants.json`, `config/models.toml`, `config/providers.toml`, `config/endpoints.json`, `config/generated/**`, `config/schema/**`, `config/operator/**`, `config/qa/**`, `scripts/check-model-config.mjs`, `scripts/generate-model-config.mjs`, `scripts/generate-model-rules.mjs`, `scripts/config-schema-check.mjs`, `crates/contracts/phoenix-model-config/src/**`, `tests/qa-gates/**`.
**Branch:** `main`, clean worktree at start of audit.
**Method:** Trail of Bits `audit-context-building` + `spec-to-code-compliance`: function-by-function reading, every claim tied to a line, trust boundaries explicit, no speculation. Read-only source pass; only this report was written. `cargo` was not run.

---

## 1. Subsystem map

### 1.1 Authority → generated → runtime flow

```
  config/spec/model-config-invariants.json            (maintainer-authored authority for RULE DATA)
        |  read by generate-model-config.mjs:33-38
        |  read by generate-model-rules.mjs:16,64-81
        +----> scripts/generate-model-config.mjs ----> config/generated/model-catalog.json
        |        (paths/counts/patterns from spec)      config/generated/model-pricing.json
        |                                               config/generated/catalog-manifest.json
        |                                                    |  read by check-model-config.mjs:208-223,381-406
        |                                                    |  read by runtime cost.rs:251-307,
        |                                                    |  provider-contracts/registry.rs:17,221,
        |                                                    |  phoenix-models/model_catalog/chain.rs:56
        |  read by check-model-config.mjs:25,42             v
        |                                              RUNTIME CACHES (not authorities)
        |
        +----> scripts/generate-model-rules.mjs ----> crates/contracts/phoenix-model-config/src/rules_generated.rs
                 (spec SHA-256 embedded at :3)              |  read by validate.rs:13-16,1244-1322
                                                             |  read by CLI models.rs:21,678-696

  config/models.toml  (identity, limits, prices, caps) -----+
  config/providers.toml (ids, one URL, env NAMES) ---------+--> generators + JS gate + Rust loader
  config/operator/models.example.toml (selections/caps) ---+    (loader.rs:217-240; additive, not wired: loader.rs:2)

  QA scripts (PowerShell) ---> config/qa/*.json ---> I10 gate (check-model-config.mjs:517-551)
                                                 ---> config/qa/status.json -> docs/STATUS.md
                                                      (production-inventory.mjs:17-22,373,481)
```

### 1.2 Entry points

| Entry point | Role | Invoked by |
|---|---|---|
| `scripts/check-model-config.mjs:148-620` | JS interpreter of I1–I10; exports `checkModelConfig(root, {quiet, enforcePriceCollision})`; CLI at `:622-631` exits 1 on issues | `.github/workflows/hardcode-check.yml:95`; `tests/qa-gates/model-config.test.mjs:37-43` |
| `scripts/generate-model-config.mjs:596-620` | Writes or `--check`s the three generated JSON files; strict TOML parser at `:319-401` is the JS-side authority reader | `hardcode-check.yml:96`, `production-verification.yml:50`, tests `:91-101` |
| `scripts/generate-model-rules.mjs:118-137` | Emits/verifies `rules_generated.rs` from spec bytes + SHA-256 | `hardcode-check.yml:97` |
| `scripts/config-schema-check.mjs:151-243` | Interprets `config/qa/config-schema.json` for endpoint/owner/protocol/redaction/default config; explicitly **not** an I1–I10 gate (`:9-12`) | `hardcode-check.yml:83` |
| `crates/contracts/phoenix-model-config/src/validate.rs:420-892` | Pure typed validators: `validate_models`, `validate_providers`, `validate_operator`, `validate_all` | `loader.rs:232`; CLI `models.rs:701-706`; unit tests `validate.rs:894-1323` |
| `crates/contracts/phoenix-model-config/src/resolve.rs:37-166` | Immutable indices; `TryFrom` validates before atomic swap | `loader.rs:239-240`; tests `resolve.rs:217-291` |
| `tests/qa-gates/model-config.test.mjs:68-314` | Positive + negative controls for the JS gate/generator | `hardcode-check.yml:98` |
| `tests/qa-gates/gate_self_test.ps1:1-140` | Negative controls for parity/CRUD/DELETE/plugin-format/mirror/status gates | `production-verification.yml:101` |

### 1.3 Trust boundaries

1. **Repo-commit boundary (config content is untrusted even when tracked).** TOML authorities, JSON caches and QA reports all enter through git. The JS gate treats them as data (`parseToml` at `generate-model-config.mjs:320-401`); the Rust typed layer treats them as schema-constrained data with `deny_unknown_fields` (`schema.rs:66,83,97,111,135,147,175,184,199,217,231,245`). These two readers do **not** accept the same vocabulary — see F2.
2. **Generated-cache boundary.** `config/generated/**` is derived and must be byte-identical. I6 enforces regeneration (`check-model-config.mjs:361-407`) and two CI invocations exist (`hardcode-check.yml:96`, `production-verification.yml:50`; `:46-49` explicitly notes duplication pending proof of identical coverage).
3. **Spec/rule boundary.** `model-config-invariants.json` is the single source of rule data; `generate-model-rules.mjs:64-114` emits it and stamps the spec SHA (`rules_generated.rs:3`). The generator refuses malformed spec shapes (`generate-model-config.mjs:36-38`; `generate-model-rules.mjs:64-81`), but no gate proves that *emitted codes* match *declared codes* on the JS side (Rust has one at `validate.rs:1244-1322`).
4. **Operator-local boundary.** `locator.rs:26-39,244` prefers `PHOENIX_*_CONFIG_FILE` env overrides, then `.phoenix/`, then Phoenix home, then bundled template. Operators own values; tracked files own names/templates. I5 (`check-model-config.mjs:311-359`) applies only to tracked files.
5. **CI-mutation boundary.** `qa-plugin-format.ps1:15` rewrites `config/qa/plugin-format-ledger.json`; `production-inventory.mjs:481` rewrites `config/qa/status.json`. I10 reads a file that a preceding CI step regenerates (`hardcode-check.yml:71` before `:95`), so the committed copy is never the object being checked.
6. **Runtime activation boundary.** `loader.rs:2` and `locator.rs:3` state the new loader is additive and **not wired into `Config::load`**. Runtime caches are consumed by `phoenix-core/cost.rs:251-307` and `phoenix-provider-contracts/src/canonical/registry.rs:17,221`, but the typed validator's effect on production requests could not be established.

### 1.4 Who writes / who reads

| File(s) | Writer | Reader(s) |
|---|---|---|
| `config/spec/model-config-invariants.json` | Maintainer (tracked; listed as untracked in the stale `config/qa/status.json:38` snapshot) | `generate-model-config.mjs:32-35`, `generate-model-rules.mjs:16`, `check-model-config.mjs:25,42`, `tests/qa-gates/model-config.test.mjs:236-264` |
| `config/models.toml` (8,874 `[[models]]`, verified by line count) | Maintainer / migration | `generate-model-config.mjs:518-543`, `check-model-config.mjs:160-223`, Rust `loader.rs:217`, CLI projection `models.rs:485,515-549` |
| `config/providers.toml` (232 `[[providers]]`, verified by line count) | Maintainer / migration | `generate-model-config.mjs:519-540`, `check-model-config.mjs:235-255`, `loader.rs:221`, CLI `models.rs:551-571` |
| `config/operator/models.example.toml` | Maintainer | `check-model-config.mjs:163,288-309,458-493`; `locator.rs:39,244,368`; CLI `models.rs:48` via projection |
| `config/generated/model-catalog.json`, `model-pricing.json`, `catalog-manifest.json` | `generate-model-config.mjs:611-617` only | I6 gate `:371-406`, I1 key-set `:208-223`, I9 `:505-508`, runtime caches (`cost.rs:265`, `registry.rs:17`, `chain.rs:56`) |
| `config/endpoints.json` | Maintainer | `config-schema-check.mjs:211-214` through `config/qa/config-schema.json:60-108`; `crates/kernel/phoenix-config/src/validate.rs:3` (Rust mirror) |
| `config/schema/{models,providers,operator,endpoints}.schema.json`, `config/schemas/user-theme.schema.json` | Maintainer | Editor hints via `#:schema` comments (`models.toml:1`, `providers.toml:1`, `operator/models.example.toml:1`, `endpoints.json:2`). **No CI validator invokes these files** (searched `scripts/**` and `.github/workflows/*.yml`: only comments/docs reference them). |
| `config/qa/plugin-format-ledger.json` | `scripts/qa-plugin-format.ps1:15` (CI rewrites it) | I10 gate `check-model-config.mjs:518-550`, `production-inventory.mjs:18` |
| `config/qa/status.json` | `production-inventory.mjs:481` | `qa-plugin-format.ps1:37,287`, `production-inventory.mjs:373` |
| `config/qa/{plugin-reachability,mirror-manifest,delete-gate-check-all,endpoint-manifest,baseline-get}.json` | Corresponding PowerShell/Node scripts | `production-inventory.mjs:17-22`; QA gates (see §4) |
| `config/qa/delete-gate/*.evidence.json` vs `*.json` | Operator-authored evidence vs gate-generated packet (`config/qa/delete-gate/README.md:6-16`) | `qa-delete-gate.ps1 --check-all` (`production-verification.yml:94`) |
| `crates/contracts/phoenix-model-config/src/rules_generated.rs` | `generate-model-rules.mjs:131-134` only (header says never hand-edit) | `validate.rs:13-16`, CLI `models.rs:21,682-686` |
| `tests/qa-gates/model-config.test.mjs` | Maintainer | `hardcode-check.yml:98` |

---

## 2. Spec-vs-code compliance matrix

Verdicts: **MATCH** = declared engine(s) implemented and CI-enforced with no contradiction; **DRIFT** = implemented differently, partially, or contradicted by the spec/decision; **MISSING** = declared engine not implemented or no gate.

### 2.1 Invariants I1–I10

| ID | Spec basis | JS gate | Rust | Generated rule | CI enforcement | Verdict |
|---|---|---|---|---|---|---|
| I1 | `model-config-invariants.json:44-45` (unique id, exact key set) | `check-model-config.mjs:189-224` (line scan + exact key-set equality) | `validate.rs:424-442`, `497-520` | `rules_generated.rs:82-95` (E_MODEL_DUP_ID, E_COUNT_MISMATCH) | `hardcode-check.yml:95-98`, `production-verification.yml:50,114` | **MATCH** (case-folded duplicates fall outside I1; see F4) |
| I2 | `:46,62-64` (one URL, no suffix, distinct ids) | `:226-255` (block/URL assignment count, suffix, duplicate id) | `:533-587` | `rules_generated.rs:96-101,208-228` | `hardcode-check.yml:95`; `production-verification.yml:114` | **DRIFT** — disabled-provider empty-URL exemption is code-only (F3) |
| I3 | `:47` (env name shape) + `:20,38` (leading digit allowed) | `:257-285` (pattern from spec + shared-env declaration) | `:153-160,589-598`; **no shared-env field in typed schema** (`schema.rs:147-181`) | `rules_generated.rs:102-109`; pattern at `:6` | `hardcode-check.yml:95`; `production-verification.yml:114` | **DRIFT** — Rust cannot parse the tracked authority's `[shared_env]`/`extra_env` (F2) |
| I4 | `:48,67-68,70-71` | `:287-309` (one default, alias/canonical/local resolution) | `:634-661,664-692,791-823` | `rules_generated.rs:110-117,242-277` | `hardcode-check.yml:95`; `production-verification.yml:114` | **MATCH** (JS uses one code for eval/judge; see F12) |
| I5 | `:49` (no secret-looking values; blank `.env*`) | `:311-359` (prefix regex `:64-68`, key/value checks, `.env` checks) | `:175-216,322-379` | `rules_generated.rs:118-121`; prefixes `:16-36` | `hardcode-check.yml:95`; narrow secret sweep `:51-56` | **DRIFT** — scan scope and heuristics differ (F8) |
| I6 | `:50,61` (manifest hash, byte-identical regeneration; collision code) | `:361-407` hashes/bytes; `:559-575` advisory collisions | none declared for rust | `rules_generated.rs:122-129,200-207` | `hardcode-check.yml:95-97`, `production-verification.yml:50` | **DRIFT** — collision policy at spec `:41` not implemented, severity at `:61` not honored (F4) |
| I7 | `:51` (no compile-time embedding) | `:409-422` (`include_str!`/`include_bytes!` regex, `build.rs` check) | none declared for rust | `rules_generated.rs:130-133` | `hardcode-check.yml:95` | **MATCH** with scope caveat (F11) |
| I8 | `:52,55,59,69,72-73` (FK/cap/alias/schema, caps ≤ canonical) | `:424-494` | `:420-526,702-892` | `rules_generated.rs:134-141,154-197,278-293` | `hardcode-check.yml:95`; `production-verification.yml:114` | **DRIFT** — JS misses `context_window_cap`; alias/provider divergence (F5, F6) |
| I9 | `:53,60` (exact-id pricing only) | `:496-514` (operator price keys, generated rule keys, authority rule keys) | `:302-320,324-348,468-494` | `rules_generated.rs:142-145,194-201` | `hardcode-check.yml:95`; `production-verification.yml:114` | **MATCH** |
| I10 | `:54` (no unexplained ledger removals) | `:516-551` | none declared for rust | `rules_generated.rs:146-149` | `hardcode-check.yml:71` then `:95`; `production-verification.yml:71` | **DRIFT** — skip-on-missing and substring doc match (F9) |

### 2.2 All 30 spec codes

`Gen` = `crates/contracts/phoenix-model-config/src/rules_generated.rs`. JS = `scripts/check-model-config.mjs`. Rust = `crates/contracts/phoenix-model-config/src/validate.rs`. CI-JS = `.github/workflows/hardcode-check.yml:95` (plus `:96`/`:97` where generator/rules are implicated). CI-Rust = `.github/workflows/production-verification.yml:114` (`cargo test --workspace`), with the registry-completeness test at `validate.rs:1244-1322`.

| # | Code (spec line) | Invariant / engines | JS implementation | Rust implementation | Generated rule | CI | Verdict |
|---|---|---|---|---|---|---|---|
| 1 | `E_MODEL_DUP_ID` (`:44`) | I1 js,rust | `:202,206,214,219,222` | `:435-441` | `Gen:83` | CI-JS + CI-Rust | **MATCH** |
| 2 | `E_COUNT_MISMATCH` (`:45`) | I1 js | `:191-197,228-234`; generator `:526-530` | not declared (constants unused: `Gen:70-71`) | `Gen:90` | CI-JS | **MATCH** (test stale, F1) |
| 3 | `E_PROVIDER_MULTI_URL` (`:46`) | I2 js,rust | `:241,246,252` | `:552-561` | `Gen:97` | CI-JS + CI-Rust | **MATCH** (authority unparsable in Rust, F2) |
| 4 | `E_ENV_KEY_SHAPE` (`:47`) | I3 js,rust | `:264-284` | `:589-597` | `Gen:104` | CI-JS + CI-Rust | **MATCH** (I3 gap F2) |
| 5 | `E_DEFAULT_UNRESOLVED` (`:48`) | I4 js,rust | `:291,298,305` | `:666-672,791-800` | `Gen:111` | CI-JS + CI-Rust | **MATCH** |
| 6 | `E_ENV_VALUE` (`:49`) | I5 js,rust | `:328,343,355` | `:178-216,369-375` | `Gen:118` | CI-JS + CI-Rust | **DRIFT** (F8) |
| 7 | `E_HASH_MISMATCH` (`:50`) | I6 js | `:368,374,378,387,398,404` | — | `Gen:125` | CI-JS | **MATCH** |
| 8 | `E_EMBEDDED_CONFIG` (`:51`) | I7 js | `:416,419` | — | `Gen:132` | CI-JS | **MATCH** (F11) |
| 9 | `E_CAP_OVER_CAP` (`:52`) | I8 js,rust | `:433,441,467,475,482,489` | `:833-857` | `Gen:139` | CI-JS + CI-Rust | **DRIFT** (F5, F6) |
| 10 | `E_SUBSTRING_PRICING` (`:53`) | I9 js,rust | `:502,507,511` | `:305-311,333-347` | `Gen:146` | CI-JS + CI-Rust | **MATCH** |
| 11 | `E_PLUGIN_FORMAT` (`:54`) | I10 js | `:527,537,542,545,548` | — | `Gen:153` | CI-JS | **DRIFT** (F9) |
| 12 | `E_SCHEMA` (`:55`) | I8 js | `:174,595` | — | `Gen:160` | CI-JS | **MATCH** |
| 13 | `E_SCHEMA_VERSION` (`:56`) | I8 rust | — | `:381-392` (called `:422,531,632`) | `Gen:167` | CI-Rust | **MATCH** |
| 14 | `E_MODEL_ID_EMPTY` (`:57`) | I1 rust | — | `:427-433` | `Gen:174` | CI-Rust | **MATCH** |
| 15 | `E_UPSTREAM_NAME_EMPTY` (`:58`) | I1 rust | — | `:451-457` | `Gen:181` | CI-Rust | **MATCH** |
| 16 | `E_LIMIT_INVALID` (`:59`) | I8 rust | — | `:459-465` | `Gen:188` | CI-Rust | **MATCH** |
| 17 | `E_PRICE_INVALID` (`:60`) | I9 rust | — | `:468-494` | `Gen:195` | CI-Rust | **MATCH** |
| 18 | `E_PRICE_KEY_COLLISION` (`:61`) | I6 **js**, severity **error** | Warning `:568-575`; promoted only with flag `:608-611` | — | `Gen:202` | CI-JS *advisory only* (`hardcode-check.yml:92`) | **DRIFT** (F4) |
| 19 | `E_PROVIDER_ID_EMPTY` (`:62`) | I2 rust | — | `:537-550` | `Gen:209` | CI-Rust | **MATCH** |
| 20 | `E_PROVIDER_URL_MISSING` (`:63`) | I2 rust | — | `:568-574` (only when `enabled`) | `Gen:216` | CI-Rust | **DRIFT** (F3) |
| 21 | `E_PROVIDER_URL_SUFFIX` (`:64`) | I2 rust | condition reported as `E_PROVIDER_MULTI_URL` `:246` | `:576-586` | `Gen:223` | CI-Rust | **MATCH** (code mapping note F12) |
| 22 | `E_ALIAS_INVALID` (`:65`) | I1 rust | — | `:502-510,600-608` | `Gen:230` | CI-Rust | **MATCH** |
| 23 | `E_ALIAS_UNRESOLVED` (`:66`) | I1 rust | condition reported as unregistered `E_ALIAS_COLLISION` `:455` | `:512-518` | `Gen:237` | CI-Rust | **MATCH** (F7, F12) |
| 24 | `E_PROFILE_UNDEFINED` (`:67`) | I4 rust | — | `:634-641` | `Gen:244` | CI-Rust | **MATCH** |
| 25 | `E_RETRY_ORDER` (`:68`) | I4 rust | — | `:650-661` | `Gen:251` | CI-Rust | **MATCH** |
| 26 | `E_CAP_INVALID` (`:69`) | I8 rust | — | `:349-359,674-690` | `Gen:258` | CI-Rust | **MATCH** |
| 27 | `E_EVAL_UNDEFINED` (`:70`) | I4 rust | reported as `E_DEFAULT_UNRESOLVED` `:301-307` | `:801-810` | `Gen:265` | CI-Rust | **MATCH** (F12) |
| 28 | `E_JUDGE_UNDEFINED` (`:71`) | I4 rust | reported as `E_DEFAULT_UNRESOLVED` `:301-307` | `:812-823` | `Gen:272` | CI-Rust | **MATCH** (F12) |
| 29 | `E_FK_MODEL_MISSING` (`:72`) | I8 rust | reported as `E_CAP_OVER_CAP` `:466-469` | `:860-865` | `Gen:279` | CI-Rust | **MATCH** (F12) |
| 30 | `E_FK_PROVIDER_MISSING` (`:73`) | I8 rust | reported as `E_CAP_OVER_CAP` `:470-476` | `:443-449,640-648,740-758,867-888` | `Gen:286` | CI-Rust | **DRIFT** (F5) |

**Reverse-direction drift (behavior with no spec entry):** `E_ALIAS_COLLISION` is emitted by JS (`:449,452,455`) and Rust (`:613,766,777`), asserted by tests (`model-config.test.mjs:190-192`; `validate.rs:1020-1025`), but is **absent** from the 30-code registry (`model-config-invariants.json:43-74`; `Gen:81-292`). The CLI severity lookup therefore falls back to `"error"` for it (`crates/hosts/phoenix-cli/src/commands/config/models.rs:682-686`). See F7.

---

## 3. Ranked findings

### F1 — CI test asserts 205 providers while spec, generator and authority all use 232 (HIGH, confirmed)

**Evidence.** `tests/qa-gates/model-config.test.mjs:75-80` names the test "exact 8,874/205 migration counts" and asserts `provider_count === 205`; `config/spec/model-config-invariants.json:17` says `232`; `scripts/generate-model-config.mjs:58,529-530` enforces 232; `config/generated/catalog-manifest.json:8` records 232; `config/providers.toml` contains 232 `[[providers]]` headers (programmatic line count); `config/providers.toml:10` still says "205 providers". The test is invoked by `.github/workflows/hardcode-check.yml:98`.
**Reproduction (allowed read-only run):** `node --test tests/qa-gates/model-config.test.mjs` → 18 pass / 1 fail; `AssertionError ... 232 !== 205 at model-config.test.mjs:79:10`.
**Impact.** Every PR on `main` has a red Hardcode checks workflow on the model-config step; a permanent red gate trains reviewers to ignore it, and the "205" comment in the authority misleads maintainers about the migration baseline.
**Minimal fix.** Change `:79` to assert `SPEC.counts.providers` (and `:78,80` to `SPEC.counts.models`) instead of literals, rename the test, and update `config/providers.toml:10` to 232. No feature removal.

### F2 — Rust typed schema cannot parse the tracked provider authority (HIGH, derived from serde semantics; cargo not run)

**Evidence.** `schema.rs:147-181` declares `ProviderEntry` (`:149-173`) and `ProvidersConfig` (`:177-181`) with `#[serde(deny_unknown_fields)]` (`:148,176`). Neither struct has `extra_env` nor `shared_env`. The authority uses `extra_env` at `config/providers.toml:437,526,879,1353,1596,1784` and the `[shared_env]` root table at `:2588-2602`. The JSON schema explicitly allows both (`config/schema/providers.schema.json:17-26,63-69`), and the JS parser accepts them (`check-model-config.mjs:259` reads `shared_env`). Rust's loader calls `toml::from_str::<ProvidersConfig>` on that file (`crates/kernel/phoenix-config/src/model_config/loader.rs:221-225`), which under `deny_unknown_fields` rejects unknown keys. The CLI `validate --json` path does **not** catch this because its projection re-builds providers with only `id/base_url/api_key_env/aliases/wire_protocol` (`crates/hosts/phoenix-cli/src/commands/config/models.rs:551-571`).
**Impact.** The planned runtime loader fails to load the checked-in authority before it reaches `validate_all`; unit tests pass because they construct typed fixtures, not the tracked TOML. Latent today because `loader.rs:2` and `locator.rs:3` say the module is additive and unwired.
**Minimal fix.** Add `extra_env: Vec<String>` to `ProviderEntry` and `shared_env: BTreeMap<String, Vec<String>>` to `ProvidersConfig` (both with `#[serde(default)]`), add a Rust I3 check that each shared env's provider list matches usage, and add a regression test that parses the tracked `config/providers.toml` through `toml::from_str`. Also carry `enabled`/`extra_env` through the CLI projection.

### F3 — Nine `NEEDS_ENDPOINT` providers with empty `base_url` feed 565 models; I2's exemption is code-only (HIGH)

**Evidence.** `config/providers.toml:2291-2300` (`aihubmix`), `:2335-2344` (`azure-cognitive-services`), `:2368-2377` (`cohere`), `:2390-2399` (`gitlab`), `:2423-2432` (`google-vertex-anthropic`), `:2445-2454` (`merge-gateway`), `:2500-2509` (`qvac`), `:2522-2531` (`sap-ai-core`), `:2566-2575` (`watsonx`) each set `base_url = ""` and `enabled = false` with a `NEEDS_ENDPOINT` marker; the policy is described at `:2282-2289`. Rust exempts empty URLs only for disabled providers (`validate.rs:564-575`), a condition absent from the spec (`model-config-invariants.json:46,63`; `docs/ARCHITECTURE.md:93` says "Exactly one base URL per provider"). JS `checkI2` only counts `base_url` *assignments*, so empty values pass (`check-model-config.mjs:237-248`). A read-only parse of `config/models.toml` shows 565 models whose `provider` is one of these nine ids (153, 86, 17, 30, 17, 193, 9, 55, 5 respectively); JS I8 actually requires that equality (`check-model-config.mjs:430-437`). `resolve.rs:40-49` indexes every provider regardless of `enabled`, and `provider_for` (`:95-102`) has no enabled filter.
**Impact.** Catalog entries that resolve to a provider with no endpoint can be selected; request construction has no URL to use. No production request path was proven because the loader is unwired (`loader.rs:2`), so this is a latent trap rather than an observed outage.
**Minimal fix.** Record the disabled-provider exemption in the spec (`decisions`), then add a cross-file gate (both engines) that no **enabled** model may reference a disabled provider or a provider with empty `base_url`; alternatively populate the nine endpoints from authoritative sources. Keep the exemption explicit so it cannot be widened silently.

### F4 — Two case-collision pricing keys; generator policy and spec severity not implemented (HIGH/MEDIUM)

**Evidence.** Spec decision `:41` = `reject_case_insensitive_duplicate_keys_in_generator`; spec code `:61` = `E_PRICE_KEY_COLLISION`, engines `js`, severity `error`. Generator instead only warns (`generate-model-config.mjs:482-486,547-553`) and still emits both keys (`:542-543`). JS gate documents advisory behavior (`check-model-config.mjs:9-11`), warns at `:568-575`, and promotes to an error only with `--enforce-price-collision` (`:608-611`, CLI flag `:626`); CI explicitly keeps it advisory (`hardcode-check.yml:92`). Test `model-config.test.mjs:293-314` locks in advisory behavior. Actual collisions in `config/generated/model-pricing.json:28388` vs `:28436` (`moark/DeepSeek-V4-Flash` 0.5/0.5 vs `moark/deepseek-v4-flash` 0.15/0.3) and `:30872` vs `:30884` (`nano-gpt/moonshotai/Kimi-K2-Instruct` vs lowercase, same rates); sources `config/models.toml:106730,106752,114624,114646`. Read-only recomputation: 8,874 keys, 2 case-folded groups, 8,872 unique folded keys. `--check` passes with warnings.
**Impact.** The declared generator policy is violated and the spec's error severity is not enforced. The concrete risk is ambiguous rates for case-normalizing consumers: for the `moark` pair the input price differs by 0.35/M tokens. **Claim calibration:** JSON keys are case-sensitive and this runtime inserts keys verbatim (`crates/kernel/phoenix-core/src/cost.rs:273-307`), so the "strict JSON parsers silently drop a price" claim in `docs/ARCHITECTURE.md:105,2296` is **not** reproduced by the code in scope; no case-folding lookup was found in the audited files.
**Minimal fix.** After operator decision on which ids are distinct, implement the spec's generator rejection (fail `computeArtifacts` on `caseCollisions` rather than warn), remove the advisory flag, update `model-config.test.mjs:293-314` and CI comment; or, if deferral is intended, change the spec severity to `warning` and record the sign-off in `decisions` so spec and gate agree.

### F5 — Operator `provider = "ollama"` is accepted by JS and rejected by Rust (MEDIUM)

**Evidence.** `config/operator/models.example.toml:43-47` sets `provider = "ollama"` on the local-chat cap. `config/providers.toml:1434-1441` defines `id = "ollama-cloud"` with `aliases = ["ollama"]` (bridge documented at `:13-14`). JS I8 builds `providerAliases` and accepts aliases (`check-model-config.mjs:446-476`, specifically `:471-474`). Rust `validate_all` checks only `provider_ids.contains(provider)` (`validate.rs:867-875`) and emits `E_FK_PROVIDER_MISSING`; `resolve.rs:95-102` does support aliases at runtime, so the validator is stricter than the resolver. The CLI projection preserves `cap.provider` (`models.rs:581-588`), so `phoenix config models validate --json` (`models.rs:701-706`) would report the tracked template as invalid; no workflow invokes that command (searched `.github/workflows/*.yml`).
**Impact.** Two engines disagree on the same tracked template; the gate that is actually in CI passes while the typed validator would fail, and the discrepancy is invisible to CI.
**Minimal fix.** Mirror `ResolvedCatalog::provider_for` in `validate_all` by accepting declared provider aliases, and add a cross-engine parity test using the tracked template. Alternatively change the template to `provider = "ollama-cloud"` and document alias bridging — but that removes the intended local alias, so prefer validator parity.

### F6 — JS I8 does not enforce `context_window_cap` (MEDIUM)

**Evidence.** Spec `E_CAP_OVER_CAP` engines `js,rust` (`:52`), I8 = "operator caps ≤ canonical limits" (`docs/ARCHITECTURE.md:99`). Rust checks both `max_output_tokens_cap` and `context_window_cap` (`validate.rs:833-858`). JS checks only `max_output_tokens_cap` and forbids the authoritative field names `context_window`/`max_output_tokens` (`check-model-config.mjs:477-491`); the Rust `Cap` type has `context_window_cap` (`schema.rs:226`), which JS never compares. The negative control tests only the token cap (`model-config.test.mjs:185-188`).
**Impact.** An operator can raise `context_window_cap` above the canonical `context_window` in the tracked template and pass the CI gate; Rust would reject it. Undetected widening of a declared invariant.
**Minimal fix.** Add the symmetric numeric check in `checkI8` using `canonical.context_window`, plus a negative-control test.

### F7 — `E_ALIAS_COLLISION` is emitted but not in the 30-code registry (MEDIUM)

**Evidence.** JS `:449,452,455`; Rust `:613,766,777`; tests `model-config.test.mjs:190-192`, `validate.rs:1020-1025`; registry `model-config-invariants.json:43-74` and generated `rules_generated.rs:81-292` contain no such code; CLI severity falls back to `"error"` (`models.rs:682-686`). The spec's code-count test asserts exactly 30 codes (`model-config.test.mjs:238`) and therefore cannot detect the extra emitted code.
**Impact.** Consumers that map issue codes through the generated registry see an unknown code with an assumed severity; spec governance (severity, engine ownership, messages) does not cover a live failure mode.
**Minimal fix.** Add one `E_ALIAS_COLLISION` entry to the spec with `invariant: I1` and `engines: ["js","rust"]`, regenerate `rules_generated.rs`, and extend `model-config.test.mjs:236-264` to assert every emitted code is registered (the Rust side already has `validate.rs:1244-1322`).

### F8 — I5 secret scan has material scope and heuristic gaps (MEDIUM)

**Evidence.** `checkI5` scans only three TOML files, `config/generated/**`, `config/schema/**` and two `.env` templates (`check-model-config.mjs:316-358`); it does not scan `config/qa/**`, `config/catalogs/**`, or the other tracked `config/*.json` files. Its prefix regex requires 12 trailing characters (`:64-68`), while Rust uses independent length thresholds and an extra high-entropy rule (`validate.rs:178-216`). The separate CI secret sweep matches one narrow literal pattern (`scripts/verify-hardcodes.ps1:24`, wired at `hardcode-check.yml:51-56`), not the spec's prefix list (`model-config-invariants.json:23-28`).
**Impact.** A secret-looking literal placed in an unscanned tracked config file passes both gates; a short credential matching a declared prefix may be judged differently by the two engines.
**Minimal fix.** Drive a single shared scan list from `SPEC.paths` plus a tracked-file walker from `scripts/lib/fs-walk.mjs:22-31`, and add a negative control that plants a value under `config/qa/`. Align the length heuristics by moving thresholds into the spec.

### F9 — I10 can skip entirely and uses substring documentation matching (MEDIUM)

**Evidence.** `check-model-config.mjs:519-522` logs `[SKIP]` and returns success when `config/qa/plugin-format-ledger.json` is absent, although the spec marks `E_PLUGIN_FORMAT` as error (`model-config-invariants.json:54`). Documentation evidence is `migrations.includes(value)` on the whole file (`check-model-config.mjs:533-538`), so an unrelated mention satisfies it. In CI the ledger is regenerated by `qa-plugin-format.ps1` before the JS gate (`hardcode-check.yml:71` before `:95`; `production-verification.yml:71`), so the committed ledger's byte content is not the checked artifact; the script header states it writes the file (`scripts/qa-plugin-format.ps1:15`).
**Impact.** A missing ledger is silently accepted; an undocumented removal can pass if the value appears anywhere in the migration doc; tampering with the committed ledger is masked by regeneration rather than detected.
**Minimal fix.** Treat a missing ledger as `E_PLUGIN_FORMAT`, require a row-level match in `docs/PLUGIN_MIGRATIONS.md`, and add a `--check` mode to the PowerShell generator so CI verifies the committed ledger before any rewrite.

### F10 — Runtime loader's 1 MiB cap is smaller than the authoritative `models.toml` (LOW/MEDIUM)

**Evidence.** `loader.rs:17-18,36-37` sets `MAX_CONFIG_BYTES = 1024 * 1024`; `config/generated/catalog-manifest.json:20` records `config/models.toml` at 4,346,926 bytes. The loader is explicitly additive and not wired into `Config::load` (`loader.rs:2`, `locator.rs:3`).
**Impact.** If the loader is wired as-is, the tracked authority is rejected as `TooLarge` before validation; the test suite uses tiny fixtures (`resolve.rs:173-215`) and cannot catch this.
**Minimal fix.** Raise the cap for the tracked authority with bounded streaming/hash checks, or scope the cap to operator-local overrides and document that split; add a test that loads the tracked files.

### F11 — I7 scanner blind spots (LOW)

**Evidence.** `check-model-config.mjs:411-421` scans only `.rs/.mjs/.js/.ps1/.sh/.toml` and matches a literal `include_str!`/`include_bytes!` path containing `config/models.toml`, `config/providers.toml`, `operator.toml` or `config/generated/`. `build.rs` detection depends on the exact basename; YAML/workflow files and `concat!("config/", "models.toml")` forms are outside the pattern. Depth is capped at 12 (`scripts/lib/fs-walk.mjs:24-31`).
**Impact.** A compile-time embedding written in an unscanned extension or composed path is not caught, although the byte-level spirit of I7 is violated.
**Minimal fix.** Add `.yml/.yaml/.json` to the extension set, resolve Cargo `build = "..."` script paths, and add a negative control using a composed path.

### F12 — Cross-engine issue-code mapping is inconsistent (LOW, informational)

**Evidence.** JS reports eval/judge resolution failures as `E_DEFAULT_UNRESOLVED` (`check-model-config.mjs:301-307`) although the spec has dedicated rust-only `E_EVAL_UNDEFINED`/`E_JUDGE_UNDEFINED` (`model-config-invariants.json:70-71`; Rust `:801-823`); JS reports unknown FK targets as `E_CAP_OVER_CAP` (`:466-476`) although rust-only `E_FK_MODEL_MISSING`/`E_FK_PROVIDER_MISSING` exist (`:72-73`; Rust `:860-875`); JS reports the `/chat/completions` suffix as `E_PROVIDER_MULTI_URL` (`:246`) while Rust uses `E_PROVIDER_URL_SUFFIX` (`:576-586`). JS's model-provider rule is stricter than Rust's: it requires `model.provider === canonical_id.split("/")[0]` (`check-model-config.mjs:430-437`, asserted at `model-config.test.mjs:276-291`) while Rust accepts any declared provider id (`validate.rs:740-758`).
**Impact.** Logs, doctor JSON and dashboards cannot compare engines by code; a model with a deliberately non-prefix provider passes Rust and fails JS. No spec text explicitly requires either mapping, so this is governance/telemetry drift rather than a proven spec violation.
**Minimal fix.** Document the mapping in the spec (a `code_aliases` section) or emit the dedicated codes in JS where the data is available, and add a parity test that runs both engines over the same fixture.

---

## 4. Coverage gaps

**Files with no gate / weak gate**

- `config/schema/*.json` and `config/schemas/user-theme.schema.json` — referenced only by `#:schema` comments (`models.toml:1`, `providers.toml:1`, `operator/models.example.toml:1`, `endpoints.json:2`) and docs. No script or workflow validates TOML/JSON against them (searched `scripts/**` and `.github/workflows/*.yml`; `config-schema-check.mjs:165` reads a different file, `config/qa/config-schema.json`). Their `additionalProperties: false` rules therefore do not enforce field vocabulary; the Rust structs do, but only on the loader path.
- `config/catalogs/**` legacy registries — explicitly excluded from I5 by the gate's scope note (`check-model-config.mjs:13-15`) and described as import-only until S5; no I1–I10 gate covers them.
- `config/qa/baseline-get.json` and `config/qa/endpoint-manifest.json` — only read for status roll-up (`production-inventory.mjs:17-22`); no freshness, count or structure gate. `qa-crud-smoke.ps1:11` can read the endpoint manifest, but no workflow invokes that script (workflow search: no matches).
- `config/qa/mirror-manifest.json` — produced by `qa-mirror-manifest.ps1:37,396`; the script is exercised only on a throwaway tree in `gate_self_test.ps1:105-119`, never against the checked-in report in a workflow. The checked-in report is unguarded.
- `config/qa/registration-waivers.json` — consumed by `qa-plugin-reachability.ps1:505` (CI at `production-verification.yml:80`), but the file itself declares waivers report-only (`:4-5`), so expired/invalid entries are reported, not gate failures.
- `config/qa/plugin-format-ledger.json` — rewritten by CI before I10 reads it (F9), so the committed bytes have no gate.
- `config/versions.json` — partially gated: pnpm pin assertion at `hardcode-check.yml:40-49`; no gate for its `node`/`rust` values beyond being read at `:34-38`.
- `config/repo.json`, `config/protocol.json` (partially covered by `config-schema-check.mjs:186-247`), `config/security-redaction.json` (`:248-283`) — no semantic checks beyond the small generated rule vocabulary (`config-schema-check.mjs:35-104` has no regex/entropy rules).

**Gates not in CI / not self-tested**

- `scripts/qa-mirror-manifest.ps1`, `scripts/qa-crud-smoke.ps1` (real manifest), `scripts/verify-production.mjs/.ps1`, `scripts/propose-live-config-patches.mjs` — no invocation found in `.github/workflows/*.yml`; only `gate_self_test.ps1` exercises some of them on temporary trees.
- `tests/qa-gates/gate_self_test.ps1:1-140` does **not** cover the model-config gates; their negative controls live in `model-config.test.mjs:103-214`, which is currently failing (F1).
- The JS gate's registry-completeness test (`model-config.test.mjs:236-264`) checks only that every spec code has an engine — not that every emitted code is registered, which is why F7 survived.
- `cargo test --workspace` (`production-verification.yml:114`) covers the Rust validator only through unit fixtures; no test parses the tracked TOML authorities through `toml::from_str` (F2, F10).

---

## 5. Confidence and coverage limits

**Confidence: high for findings F1, F3, F4, F5, F6, F7, F9, F10, F11, F12; medium-high for F2 and F8.**

- Read in full: the spec, all scripts in scope, all Rust files in scope, both QA gate test files, all schemas, `config/endpoints.json`, `config/operator/models.example.toml`, `config/generated/catalog-manifest.json`, and the QA reports' relevant headers.
- `config/models.toml` (~172k lines) and `config/generated/model-catalog.json` (~6.5 MB) were not read line-by-line. Counts, provider prefixes and pricing collisions were derived with read-only Node parsing of the actual files, and collision lines were verified by direct grep.
- Read-only verification actually run: `node scripts/generate-model-config.mjs --check` (pass, 2 collision warnings), `node scripts/generate-model-rules.mjs --check` (pass, spec SHA `c95cabc968e2`), `node --test tests/qa-gates/model-config.test.mjs` (18 pass / 1 fail, `232 !== 205`). No source, config or CI file was modified.
- **`cargo` was not run** per instruction. F2's parse-failure conclusion follows from `#[serde(deny_unknown_fields)]` on `schema.rs:148,176` plus the unknown keys in `config/providers.toml`; it is a derivation, not an executed test. F10's runtime impact is likewise bounded by the loader's own "additive / not wired" comments (`loader.rs:2`, `locator.rs:3`).
- Out of scope / not examined: git history and CI run history, live operator files under `.phoenix`/`PHOENIX_HOME`, secret values, the full runtime request path outside the cited loader/cost/provider-registry call sites, and the legacy `config/catalogs/**` content beyond its exclusion from the gates.
- No claims are made about severity in production where the runtime wiring is explicitly absent; those findings are described as latent traps with the enabling line cited.
