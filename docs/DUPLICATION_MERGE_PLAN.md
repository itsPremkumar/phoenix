# Duplication merge plan — safe, incremental, behavior-preserving

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-11-18
**Scope:** items ranked in `DUPLICATION_REMAINING_REPORT.md` (~1,900 lines potential).
**Rule:** one item per commit, `cargo check -p <crate> -j 1` after each, revert on any error.
**Never** apply during a running build/check. Current tree must be check-clean first.

> **HISTORICAL PLAN — NOT CURRENT STATUS AND NOT THE ACTIVE MERGE SEQUENCE.** This 2026-11-18
> item-by-item plan is retained unchanged for history. The single current-status source is
> `docs/STATUS.md` (generated from `config/qa/status.json`); the live work plan is
> `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`. **Current disposition** below records which
> consolidation waves actually landed and what remains open — do not execute the unchecked boxes
> below without reconciling against that plan first.

---

## Phase 0 — PREREQUISITES (must be green before any merge)

- [ ] `cargo check --workspace --all-targets -j 1` passes (fix merge defects until it does)
- [ ] record baseline: `git rev-parse HEAD`, `phoenix doctor` = 0 Fail
- [ ] open a dedicated branch: `git checkout -b refactor/dedup-wave2`

---

## Phase 1 — LOW RISK, HIGH VALUE (do in order)

### Item 1 — capability-ledger preamble macro (~800 lines, 27 files)
- **Target:** `phoenix-api` only. Add `macro_rules! require_ledger` in `routes/mod.rs`.
- **Shape:** `($state:expr, $principal:expr, $bind:ident) => { let $bind = match phoenix_api::...::ledger_for($state, $principal) { Ok(v)=>v, Err(r)=>return r }; }`
- **Steps:**
  1. Add macro + `#[macro_export]` or `macro_use` module wiring.
  2. Convert ONE file first (`routes/parity/completion.rs`), check, diff review.
  3. Batch the remaining 26 files in groups of ~5, check after each batch.
  4. Verify `Err(response)=>return response` preserved at all 269 sites; the one site binding `Ok(value)` is handled by the `$bind` parameter.
- **Gate:** `cargo check -p phoenix-api -j 1`, then grep count of `ledger_for(` must be equal or lower, no behavior change.
- **Commit:** `refactor(api): capability-ledger preamble macro (269 sites)`.

### Item 2 — `now_rfc3339()` adoption (414 sites, 126 files) — PARTIAL, staged
- **Target:** central helper already at `phoenix-utils/src/time.rs:6-8`.
- **Steps:**
  1. Add `phoenix-utils.workspace = true` to `phoenix-api/Cargo.toml` (and any other crate missing it).
  2. Convert one crate at a time, starting with `phoenix-api/src/lib.rs` batch.
  3. Skip `phoenix-lane/src/registry.rs:91` (Secs precision — different contract).
  4. Skip the 17 test-only and ~16 excluded brain-agent occurrences (zero build impact, churn).
- **Gate:** `cargo check -p <crate> -j 1` after each crate byte-identical output (`now_rfc3339()` calls `Utc::now().to_rfc3339()`).
- **Commit:** per crate, or one `refactor: adopt now_rfc3339 in N crates`.
- **Note:** this is consistency/DRY value, not line savings. Optional — can defer.

### Item 4 — `copy_tree()` into `phoenix-harness` helper (~54 lines)
- **Target:** `phoenix-harness/src/fs_util.rs` (new), `pub(crate) fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()>`.
- **Steps:** move the byte-identical body from `proposer.rs:1082`, replace 4 sites with `use crate::fs_util::copy_tree`. Leave `context.rs:442` (different behavior).
- **Gate:** `cargo check -p phoenix-harness -j 1`; 75 swarm tests untouched.
- **Commit:** `refactor(harness): single copy_tree helper`.

### Item 8 — read-permission forwarders (~9 lines)
- **Target:** `phoenix-api`. Add `fn require_workflows_read(...)` in a shared module, call from 4 sites. Leave `subagent_batches.rs:729` (`Resource::Threads`).
- **Gate:** `cargo check -p phoenix-api -j 1`.
- **Commit:** `refactor(api): shared workflows-read permission helper`.

---

## Phase 2 — MEDIUM RISK (after Phase 1 fully green)

### Item 5 — route-local `api_error` (16 defs)
- **TRAP first:** crate-level `api_error` at `lib.rs:6609` emits `{"detail":...}`; the 14+2 locals emit `{"error":...}`. **Keep two helpers** — never merge across the JSON shape.
- **Steps:** add `fn api_error_json(...) -> Response` (emits `{"error":...}`) in a shared `routes` module; replace 16 local defs with imports/calls. Leave `lib.rs:6609` as-is.
- **Gate:** check + grep that response bodies are byte-identical; if any test pins the `{"error":...}` shape, it must still pass.
- **Commit:** `refactor(api): shared error-JSON helper (error shape)`.

### Item 6 — swarm `run()` wrapper macro (~200 lines, 25 sites)
- **Target:** `phoenix-swarm`, local `macro_rules! impl_run`.
- **Steps:** macro emits the 3-line tail parameterized by `SwarmType::Variant`; convert one structure file first, check, then batch. Preserve `SwarmType` import.
- **Gate:** `cargo check -p phoenix-swarm -j 1`; 75 swarm tests untouched.
- **Commit:** `refactor(swarm): impl_run! macro for 25 run wrappers`.

### Item 3 — streaming provider wrapper (9 × ~45 lines) — LAST, MOST CARE
- **Target:** `phoenix-agent-ai` local macro/generic helper with `api:` expr + error-message mapper parameters.
- **Steps:** 
  1. Start with the 7 near-identical files (differ only in `api:`).
  2. Leave `bedrock/mod.rs`, `mistral/stream.rs`, `openai_completions/stream.rs` separate unless parameterization is proven safe (different error message mapping + `now_ms()` path).
  3. Diagnostics strings may be test-pinned — run all `phoenix-agent-ai` tests after.
- **Gate:** `cargo check -p phoenix-agent-ai -j 1` + full crate tests.
- **Commit:** `refactor(agent-ai): shared streaming wrapper (7 providers)`.

---

## Phase 3 — OPTIONAL / SKIP

- **Item 7** `storage_error` — low value, type-bound call syntax; skip unless touching those files anyway.
- **Never merge:** admin permission helpers (distinct 403 strings), `validate_settings` ×22, HTTP client setup (deliberate triple-TLS fallback), owner/scope fns, excluded brain-agent duplicates, type-bound boilerplate.

---

## PER-COMMIT CHECKLIST (every item)

1. `git diff --stat` — only intended files
2. `cargo check -p <crate> -j 1` — 0 errors
3. Behavior spot-check: route/tool inventory unchanged (`feature_inventory.py` if available)
4. Commit with scoped message; no `git add -A`
5. If a check fails → `git revert <commit>` immediately, diagnose, re-plan

## FINAL GATE (after all items)

- [ ] `cargo check --workspace --all-targets -j 1` clean
- [ ] 1,947 HTTP routes + 98 tool handlers unchanged (from ledger baseline)
- [ ] `phoenix doctor` 0 Fail; serve 200; exec real turn
- [ ] Total lines removed reported honestly

**Time estimate:** Phase 1 ≈ 2–4 h of edits + checks; Phase 2 ≈ 2–3 h; all on a 5.9 GB box with `-j 1`. Do not merge into main until the full workspace check and runtime gates are green.

---

## Current disposition (2026-11-28)

This item-by-item plan is a historical artifact; it is superseded as a status statement by
**`DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`** (added in commit `0776992`; §4 roadmap W0–W6,
§7 progress tracker). Current machine status is `docs/STATUS.md`. The phases above are kept
verbatim; the notes below are the only current-status content in this file.

- **W0 governance / status layer — FIXED.** `e8b0a5f`, `133dd5e`, `0776992`, `25167d9`
  (arch-test harness now a real workspace member, `Cargo.toml:95-97`; exact drift allowlists).
- **W1 additive shims — FIXED.** `fe997ca`, `99f8a15`, `356855a`, `dc86780`, `fcd9cb0`, `6cea256`.
- **W2 low-risk cutovers — FIXED.** `8884078` (parity helper), `b211075` (frontend wrappers/SSE),
  `079fec7` (config/schema/toolchain pin), `0776992` (formatter routing). Some of this canonical
  work overlaps the item shapes above; exact disposition is tracked in the master plan's §1
  inventory rather than in this historical checklist.
- **W3 scheduler + work execution — FIXED.** `f09033f`, `f21139a`, `cc4ab2b`.
- **W4 storage — PARTIAL.** `0fabb34` (stage migrations 0026–0029), `35d15f3` (opt-in attested
  staged migrations), `8ce0c53` (backup attestation/conflict-safe commits),
  `898fd29`/`83719f1` (admin-only unscoped group graph + owner-scoped call sites), `82ee8dd`
  (canonical DTO adapters, durable projection, audit detail), `a6d7465` (mirror triage), `bd112f3`.
  The cutover is **not enabled by default**: `PHOENIX_STORAGE_CONSOLIDATION=1` is required
  (`crates/platform/storage/phoenix-storage-schema/src/migrations.rs:118-133`; gated at
  `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:450,542`); no `0030`
  destructive drop exists.
- **Mirror deletions — OPEN / plan-only.** `config/qa/mirror-triage.json` and
  `scripts/qa-mirror-manifest.ps1` (`a6d7465`) are planning evidence;
  `config/qa/delete-gate-check-all.json:5-6` = 0 candidates / 0 failed candidates. No S5 deletion
  has been executed, so the FINAL GATE above is not re-declared green.
- **Still OPEN:** binary rebuild + live smoke (no completed build/install/hash evidence) and the
  30–90 day soak (no `config/qa/soak/<date>.json` artifacts). `docs/STATUS.md` is a
  `partial-fallback` regeneration of `config/qa/status.json` (no cargo metadata; four BOM-prefixed
  reports render as `{}` with `parse_error`).

### Wave 3 Stage D — legacy model catalog deletion (2026-11-28)

**Current disposition: legacy catalog files deleted in Wave 3; authorities are
`config/models.toml` / `config/providers.toml`.** The 57 duplicate catalog files
under `config/catalogs/` and the one-off `scripts/migrate-canonical-model-config.mjs`
were removed after per-file grep proof found no live consumer other than Rust
embeds being retired in the parallel Stage B work. `quota-claims.json`,
`voice_models.json` and `themes/*.json` are intentionally kept: their runtime
readers are outside this stage. No item in the historical checklist above was
re-opened by this deletion.
