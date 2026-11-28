> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# Model-Configuration Duplication — Deletion Plan

**Date:** 2026-11-28 · **Status:** PLAN ONLY — nothing in this document has been executed.
**Prerequisite:** Wave 2 cutover must be green first (`PHOENIX_MODEL_CONFIG_V2=on` as default,
plugin routes and CLI wired, all consumers on the runtime catalog with legacy fallback).
**Live config rule:** `phoenix.toml`, `llm.yaml`, `.env`, `.phoenix-agent-run.toml` are
**read-only** for this agent. Operator patches are proposed, not applied.

---

## 0. Governing rule

Delete **only after** the replacement is proven, never delete-first. For every file below:

1. Capability coverage matrix: every fact the file owns exists in the new authority.
2. Equivalence gate green (cost corpus, id counts, provider counts, hash parity).
3. Zero live references (grep proof recorded).
4. Zero plugin-format surface loss (ID/route/tool/service/health in ledger or migration note).
5. Rollback tag created at the stage boundary.
6. One candidate family per commit; no "delete + refactor" combined commits.

---

## 1. What is duplicated (verified inventory)

| Family | Copies | Owner today | New authority |
|---|---|---|---|
| Model identity/caps/pricing | `config/catalogs/canonical/canonical_models.json` (8,874 ids, 5.77 MB) + `.json.zst` (152 KB) + `models_generated.rs` (152 models) + `phoenix-models/metadata.rs` (14 rows) + `registry.rs` (7 rows) + `config/models.toml` (9 models) | 6 registries | `config/models.toml` + generated `config/generated/model-catalog.json` |
| Provider endpoints/env | `config/catalogs/canonical/provider_metadata.json` (205 providers) + 50 `config/catalogs/providers/*.json` + `config/catalogs/profiles.toml` (26) + `config/catalogs/models.yaml` (38) + `phoenix-config/lib.rs:3234-3317` (14 presets) + `config/providers.toml` (7) | 6 sources | `config/providers.toml` + generated JSON |
| Pricing | `config/catalogs/model_pricing.json` (10 substring families) + `phoenix-core/cost.rs` include + `ai-types/models.rs` + `ai-types/cache_pricing.rs` + `provider-contracts/cost.rs` + `canonical/model.rs` + curated Rust tables | 5 engines | `config/generated/model-pricing.json` (exact canonical-id keys) |
| Defaults/selection | `phoenix.toml` inline `[[providers]]`/`[[models]]`, `llm.yaml`, `.phoenix-agent-run.toml`, `phoenix.toml.example`, `deploy/phoenix.production.toml`, 8 Rust `default_model` fields | 9+ value sites | operator `operator.toml` + one resolver |
| Aliases | `canonical_mapping_report.json` (263 days stale), `zai.json:42` alias `zhipu` colliding with real provider, `profiles.toml` aliases, `llm.yaml` aliases | 4 sources | `[aliases]` in `config/models.toml` + `[shared_env]` in providers |
| Compile-time embeds | 11 `include_str!/include_bytes!/include_dir!` of model data + `build.rs` zstd generation | 11 sites | runtime disk load only |

---

## 2. Deletion stages

### Stage A — preconditions (no deletions)

- Set `PHOENIX_MODEL_CONFIG_V2` default to `on`; remove `off`/`shadow` branches after one green release.
- Wire plugin HTTP routes (`/api/config/models`, `/api/config/models/reload`) with real `axum::Router`; add `axum.workspace = true` to host-composition.
- Wire CLI `list/show/explain/status/reload/doctor` (currently `SKIP`).
- Scale `config/models.toml` from 9 to all 8,874 canonical ids (generator-driven, reviewed in batches).
- **Gates:** cost corpus approved; 8,874/205 counts; plugin-format ledger clean; `cargo check` + frontend green.

### Stage B — remove compile-time embedding (data stays on disk)

Delete / replace:
- `crates/kernel/phoenix-config/src/lib.rs:78-79` — `BUILTIN_MODEL_CATALOG` `include_str!`
- `crates/kernel/phoenix-config/src/profile.rs:6-7` — `BUILTIN_PROFILES` `include_str!`
- `crates/kernel/phoenix-core/src/cost.rs:26-32` — `model_pricing.json` `include_str!` + substring matcher (`model_cost`/`price_usage` have **no production callers** outside tests — verified)
- `crates/contracts/phoenix-provider-contracts/src/canonical/catalog.rs:9-10` — provider metadata embed
- `crates/contracts/phoenix-provider-contracts/src/canonical.rs:95-101` — mapping report embed
- `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs:16-23` — `include_bytes!(OUT_DIR/*.zst)`
- `crates/contracts/phoenix-provider-contracts/build.rs` — entire file; remove `zstd` build-dependency
- `crates/plugins/models/phoenix-model-providers/src/providers/declarative/macros.rs:12-17` — provider JSON embeds

**Gate:** `git grep -nE 'include_(str|bytes|dir)!.*(model|provider|catalog|pricing)' -- crates/` → zero; CI check I7 green.

### Stage C — delete duplicate Rust tables and generated Rust

- `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` (4,545 lines) + re-exports in `ai-types/lib.rs:8`, `agent-ai/lib.rs:17`, `ai-oauth/lib.rs:4`. Removes 110 duplicated inference URLs.
- `crates/plugins/models/phoenix-models/src/metadata.rs:22-152` curated `table()` — keep only lookup adapter.
- `crates/plugins/models/phoenix-models/src/registry.rs:18-118` curated `curated_table()` — keep only builder adapter.
- `crates/plugins/agents/phoenix-ai-types/src/cache_pricing.rs:5-69` — re-export from `provider-contracts::cost`.
- `crates/kernel/phoenix-config/src/lib.rs:3234-3317` 14 hardcoded provider presets.
- `crates/kernel/phoenix-config/src/lib.rs:4072-4087` auto-invented default; `:1599-1605` hidden alias rewrite.

**Gate:** `cargo test -p phoenix-models -p phoenix-ai-types -p phoenix-config` green; cost corpus unchanged; `price_usage` defined once.

### Stage D — delete duplicate config files

- `config/catalogs/canonical/canonical_models.json` + `.json.zst`
- `config/catalogs/canonical/provider_metadata.json`
- `config/catalogs/canonical/canonical_mapping_report.json`
- `config/catalogs/model_pricing.json`
- `config/catalogs/providers/*.json` (50 files)
- `config/catalogs/models.yaml` — keep only if UI uses it as static marketing data; otherwise delete
- `config/catalogs/profiles.toml` + `BUILTIN_PROFILES`
- `config/operator/models.example.toml` stays as template (not a duplicate)

**Gate:** `node scripts/generate-model-config.mjs --check` green; `node scripts/check-model-config.mjs` 10/10; count parity 8,874/205; no dangling references in source/CI.

### Stage E — operator live config (manual, user-applied)

Proposed patches only (documented in `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md`):
- `phoenix.toml`: delete inline `[[providers]]`/`[[models]]`; keep `[llm]` pointer only. Resolve `nemotron` collision (two upstream ids) and `eval_model` referencing an undefined id.
- `llm.yaml`: remove pricing/model identity; become a pointer or shim.
- `.phoenix-agent-run.toml`: remove its duplicate model table.
- `.env`: keep values; add any newly declared env names.

**Gate:** `phoenix config models doctor` clean; drift report compares local names to templates without printing values.

### Stage F — final prune

- Deprecated shims from earlier stages (after ≥1 release with warnings).
- `config/qa/final-gate-report.json` / `final-verification.json` — still undecided; these are committed verification records, KEEP unless owner approves deletion.
- M3/M4/M5 mirrors in `tests/cfg` (93 remaining) — each needs its own DELETE GATE packet; M5 allowlist entries in `check-endpoint-drift.ps1` must be updated in the same commit.

**Gate:** full DELETE GATE protocol; zero unexplained plugin-format removals; 30–90 day soak (cannot be completed in this session).

---

## 3. Never delete

- `config/versions.json` (single-sourced, clean)
- `config/endpoints.json`, `config/owner.json`, `config/repo.json` (topology/identity)
- `.env.example`, `config/secrets.example.env` (name templates)
- Plugin manifests, IDs, routes, tools, service keys, health checks
- `config/qa/plugin-format-ledger.json`, registration waivers, generated status
- Historical docs and audit reports
- `hermes-agent/` (untracked user work)

---

## 4. Rollback

Every stage has a git tag at its boundary (`pre-model-config-deletion`, `stage-b`, …).
- Code rollback: `git revert <stage-commit>` — legacy path retained as fallback until Stage E.
- Data rollback: none — deletion stages do not migrate data; generated JSON is reproducible from TOML.
- Operator rollback: restore the original `phoenix.toml`/`llm.yaml` from their backups (user-owned).
- If a stage fails: set `PHOENIX_MODEL_CONFIG_V2=off` and revert that stage only; keep earlier stages.

---

## 5. Verification commands

```bash
node scripts/check-model-config.mjs              # 10/10 invariants
node scripts/generate-model-config.mjs --check   # byte-identical caches
git grep -nE 'include_(str|bytes|dir)!.*(model|provider|catalog|pricing)' -- crates/
git grep -n 'BUILTIN_MODEL_CATALOG|BUILTIN_PROFILES|RAW_MODELS|curated_table'
phoenix config models doctor
cargo check -p phoenix-cli -j 1 --keep-going
pnpm -C frontend exec tsc --noEmit
powershell -File tests/qa-gates/gate_self_test.ps1
```

---

## 6. Honest status

- **Not executed.** This is a plan.
- Wave 1 (additive foundation) is committed and its gates are green.
- Wave 2 (cutover: flag on, routes, CLI) is **not done** — deletion must not start before it.
- The 480 dead M1 mirrors were already deleted in `777c4bc1`; 93 mirrors remain pending their own gates.
- Live config untouched, as requested.
