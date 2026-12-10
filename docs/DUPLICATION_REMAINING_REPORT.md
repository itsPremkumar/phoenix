# Remaining backend duplication analysis

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-11-18
**Scope:** read-only scan of `crates/` on the merged tree (`f368272`)
**Method:** 26,877 functions re-scanned; 8-line normalized sliding-window blocks
(644 clusters). Cross-checked against `SESSION_LEDGER_2026-11-17.md` and
`DUPLICATE_FEATURES_REPORT.md` so already-fixed items are not re-reported.

> **HISTORICAL ANALYSIS — NOT CURRENT STATUS.** This 2026-11-18 scan, its verdict and its
> `file:line` values are retained unchanged for history. The single current-status source is
> `docs/STATUS.md` (generated from `config/qa/status.json`); the live work plan is
> `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`. **Current disposition** below records what has
> landed since — do not read the ranked findings as an open to-do list.

---

## Verdict on the prior agent's claim

**Substantially correct, but too strong at the block level.**

- Whole-function / whole-feature duplication: **none** remains. The documented
  merges are intact in the tree (`forward_scoped_to!` ×36, `collapse_slug`,
  `now_rfc3339`, `safe_record_id_checked`, `short_id`).
- **Block-level** duplication (repeated preambles/wrappers inside otherwise
  different handlers) is what remains — the prior whole-function hashing method
  could not see it. ~1,900 lines of consolidation potential.

---

## Ranked remaining duplication

### 1. Capability-ledger handler preamble — ~800 lines, LOW-MED risk
`let ledger = match ledger_for(&state,&principal){ Ok(ledger)=>ledger, Err(response)=>return response };`
- **269 occurrences (268 byte-identical) across 27 files**, 4 lines each
- Evidence: `hosts/phoenix-api/src/routes/parity/{completion.rs:1352, company_ops.rs:117, arena_ext.rs:83}`, `routes/company/enterprise_{pipeline,releases}.rs`, `routes/collaboration/{supervision,group_coordination,subagent_batches}.rs`
- **Fix:** local `macro_rules! require_ledger` in `phoenix-api` (`routes/mod.rs`), 1 line per site. `ledger_for` is already shared.
- Caveat: preserve `Err(response)=>return response`; one site binds `Ok(value)` — macro should parameterize the binding name.

### 2. Raw timestamp `chrono::Utc::now().to_rfc3339()` — 126 files, LOW risk
- **414 occurrences** (~380 in compiled crates), canonical helper exists at `phoenix-utils/src/time.rs:6-8` (`now_rfc3339`), but only 54 calls.
- Evidence: `phoenix-api/src/lib.rs:1983,3866,4881`, `routes/execution/{projects.rs:336, workflows.rs:188}`, `phoenix-storage-surrealdb/src/repositories/peer_repository.rs:413`, `phoenix-cli/src/ops/{apply.rs:135, kanban.rs:122}`
- **Fix:** adopt `phoenix_utils::time::now_rfc3339`. Caveat: `phoenix-api/Cargo.toml` lacks a `phoenix-utils` dep — add it or re-export from phoenix-core.
- Value is consistency/single-source, not line savings (byte-identical output).

### 3. Streaming provider wrapper — ~400 lines, MED-HIGH risk
spawn → `AssistantMessage` init → `run_stream` → match Done/Err → `record_stream_failure` → `writer.end`
- **9 copies × ~45 lines** in `phoenix-agent-ai`: `providers/azure_openai_responses.rs:248`, `anthropic/stream.rs:124`, `google_vertex.rs:139`, `google.rs:80`, `openai_responses.rs:103`, `bedrock/mod.rs:221`, `mistral/stream.rs:45`, `openai_codex_responses/mod.rs:104`, `openai_completions/stream.rs:463`
- **Fix:** local macro/generic helper in `phoenix-agent-ai` parameterizing `api:` expr + error mapper. 7/9 differ only in `api:`; bedrock/mistral/openai-completions differ in error message mapping and `now_ms()` path — parameterize or leave those 2–3 separate.
- Risk: diagnostics strings may be test-pinned.

### 4. `copy_tree(src,dst)` recursive copy — ~54 lines, LOW risk
- **4 byte-identical × 18 lines:** `phoenix-harness/src/proposer.rs:1082`, `selection.rs:697`, `substrate/codex.rs:682`, `substrate/opencode.rs:675`
- **Fix:** one `pub(crate) fn` in `phoenix-harness` (e.g. `src/fs_util.rs`), used via `use`.
- 5th copy `context.rs:442` differs (skips `__pycache__`/`.pyc`, returns `usize`) — keep separate.

### 5. Route-local `api_error` helper — ~48 lines, MED risk (key trap)
`{"error": message}` helper duplicated in 14 files + 2 near-identical:
`routes/{cognitive/agent_memory.rs:922, cognitive/memory.rs:2341, cognitive/proactive.rs:989, collaboration/capability_mesh.rs:483, collaboration/groups.rs:2636, core/auth.rs:483, evolution/evolution.rs:662, evolution/skills.rs:1156, execution/operations.rs:2168, execution/projects.rs:2479, execution/workflows.rs:1408, governance/audit.rs:88, integrations/automations.rs:349, integrations/captures.rs:72}`; variants `core/threads.rs:2441`, `evolution/recipes.rs:301`
- **Fix:** one shared helper in `phoenix-api` taking `impl Into<String>`.
- **TRAP:** crate-level `api_error` at `lib.rs:6609` emits `{"detail":…}`, locals emit `{"error":…}`. Merging these would change observable JSON. Keep TWO helpers.

### 6. Swarm `run()` wrapper — ~200 lines, MED risk
`begin_run(SwarmType::X,…)` → `self.execute(task)` → `finish_run` → result
- **~25 sites / 15 files** in `phoenix-swarm/src/swarms/structures/{agent_router.rs:78, auto_swarm_builder.rs:119, batched_grid.rs:79, council.rs:75, …}`
- **Fix:** local macro `impl_run!(SwarmType::X)`. Preserve variant + `SwarmType` import.

### 7. `storage_error` 3-line inherent methods — ~57 lines, LOW value
19 defs in `phoenix-storage-surrealdb/src/repositories/*`. Shared `common::storage_error` free fn would work; type-bound call syntax (`Self::storage_error`) means low value. Optional.

### 8. Read-permission forwarders — ~9 lines, LOW
4 identical `require_permission(…, Resource::Workflows, Action::Read)` in `company/apex.rs:446`, `company/enterprise_pipeline.rs:40`, `company/enterprise_releases.rs:32`, `parity/completion.rs:60`. `collaboration/subagent_batches.rs:729` uses `Resource::Threads` — must stay separate.

---

## Similar but must stay SEPARATE (do not merge)

- **Admin permission helpers** (4): distinct test-visible 403 strings ("enterprise RFC mutations…", "Enterprise mission and sprint…", "Enterprise release…", "completion mutations…"). Merge only if error text becomes a parameter.
- **`validate_settings` ×22**: different logic + distinct error strings.
- **HTTP client setup** (65 `reqwest::Client::builder()` sites): different timeouts/TLS/CA; canonical helper exists at `platform/network/phoenix-http-client/src/client_builder.rs:318`; TLS consolidation **explicitly rejected** in the ledger (fallback architecture) — skip.
- **Owner/scope extraction**: 9 `scope_for`/`owner_from` over different types; canonical `memory_owner_for_principal` at `phoenix-api/src/lib.rs:470`.
- ~~**Excluded `experimental/phoenix-brain-agent`**~~ — removed from the tree in the third-party cleanup; it had zero compile impact.
- **Type-bound boilerplate**: per-type `new` ×68, `health_check` ×37, `input_schema`/`capabilities` — prior classification holds.
- **`phoenix-lane/src/registry.rs:91` `now_rfc3339`** uses Secs precision — different contract.

---

## Recommendation

Highest value / lowest risk, in order: **#1** (ledger macro, ~800 lines), **#2** (timestamp helper, consistency), **#4** (copy_tree), **#8** (permission forwarders). **#3** and **#6** need careful parameterization; **#5** has an observable-JSON trap. None should be applied while a build/check is in flight — each source change invalidates fingerprints.

---

## PA-14 addendum — architectural reachability, not just byte hashes (2026-11-27)

The analysis above still uses normalized text (whole-function or sliding-window
hash) as its main lens. That lens cannot answer "is this registered feature
ever consumed?" Two implementations can be textually distinct yet both live,
or textually unique yet completely dead. Byte-hash equality is neither
necessary nor sufficient for architectural duplication.

`scripts/qa-plugin-reachability.ps1` adds the missing axis. It parses source
rather than comparing bytes:

1. `PluginSet` registration sites (host composition, CLI, API) -> plugin type;
2. `PhoenixPlugin::activate()` on that type -> `register_service`,
   `register_tool`, `register_required_route` contributions;
3. contributions -> runtime consumers (`ToolRegistry`, `PluginContext::service`,
   `register_plugin_routes`) and explicit Rust/frontend/config call sites.

Test-only code (`#[cfg(test)]`, `tests/`, `examples/`, `benches/`) is excluded.
The generated report is `config/qa/plugin-reachability.json`; CI runs the
script as a **blocking** check (no `-ReportOnly`), so a registered plugin with
zero reachable consumers fails the build. Registrations that cannot be resolved
statically (dynamic factories, declarative manifests) are listed in the report
under `unresolved_registration_sites` for manual review rather than being
counted as passes. This does not replace the block-level duplicate findings
above — it complements them with a question hashing cannot ask, and it makes
"no duplicates" a claim about reachability as well as bytes.

---

## Current disposition (2026-11-28)

This historical analysis is superseded as a status statement by
**`DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`** (added in commit `0776992`; see its §1 inventory,
§4 roadmap and §7 progress tracker). Current machine status is `docs/STATUS.md`. Nothing in the
ranked list above or the PA-14 addendum was deleted; the notes below only say what changed after
this snapshot.

- **W0 governance / status layer — FIXED.** `e8b0a5f` (DELETE GATE + generated status),
  `133dd5e` (gate self-test, waiver registry), `0776992` (QA ledgers), `25167d9` (arch-test harness
  restored and wired at `Cargo.toml:95-97`, exact drift allowlists, honest reachability
  classification). The PA-14 claim that the checker "could never fail" is obsolete.
- **W1 additive shims — FIXED.** `fe997ca`, `99f8a15`, `356855a`, `dc86780`, `fcd9cb0`, `6cea256`.
- **W2 low-risk cutovers — FIXED.** `8884078` (single `parity_helpers` implementation), `b211075`
  (frontend transport/helpers/formatters/SSE contracts), `079fec7` (config discovery/defaults
  parity/schema/toolchain pin), `0776992` (formatter routing). Several block-level families above
  overlap this canonical-helper work (for example the `api_error`/`ErrorProfile` trap at #5);
  their exact disposition is tracked in the master plan's §1 inventory, not in this historical list.
- **W3 scheduler + work execution — FIXED.** `f09033f`, `f21139a`, `cc4ab2b`.
- **W4 storage — PARTIAL.** `0fabb34` (stage migrations 0026–0029), `35d15f3` (opt-in attested
  staged migrations, fail-closed), `8ce0c53` (backup attestation/conflict-safe commits),
  `898fd29`/`83719f1` (owner-scoped group graph + admin capability), `82ee8dd` (canonical DTO
  adapters, durable projection, audit detail), `a6d7465` (mirror triage evidence), `bd112f3`.
  The dual-read/write cutover is **not** enabled by default: `0026`–`0029` require
  `PHOENIX_STORAGE_CONSOLIDATION=1` (`crates/platform/storage/phoenix-storage-schema/src/migrations.rs:118-133`,
  enforced at `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:450,542`), and
  no destructive `0030` migration is checked in.
- **Mirror deletions — OPEN / plan-only.** `config/qa/mirror-triage.json` and the hardened
  `scripts/qa-mirror-manifest.ps1` are evidence only (`a6d7465`);
  `config/qa/delete-gate-check-all.json:5-6` records 0 candidates and 0 failed candidates.
- **Reachability numbers updated:** `config/qa/plugin-reachability.json` now reports 85
  definitions / 18 registered / 13 reachable / **12 unreachable** / 57 library-only /
  3 family-template / 12 unresolved registrations (after `25167d9`), replacing the older
  "78 unreachable" figure quoted elsewhere.
- **Still OPEN regardless of consolidation:** binary rebuild + live smoke (no completed build /
  install / binary-hash evidence) and the 30–90 day soak (no `config/qa/soak/<date>.json`).

### Wave 3 Stage D — legacy model catalog deletion (2026-11-28)

**Current disposition: legacy catalog files deleted in Wave 3; authorities are
`config/models.toml` / `config/providers.toml`.** After grep proof of zero live
non-Rust consumers, the 57 legacy model/provider catalog files were removed
(`canonical/canonical_models.json` + `.json.zst`, `provider_metadata.json`,
`canonical_mapping_report.json`, `model_pricing.json`, 50 `providers/*.json`,
`models.yaml`, `profiles.toml`) together with the one-off
`scripts/migrate-canonical-model-config.mjs`. Only files with live readers
outside this stage remain under `config/catalogs/`: `quota-claims.json`,
`voice_models.json`, `themes/*.json`. The drift-check allowlist was tightened by
removing the now-dead `config/catalogs` entries; no allow entry was weakened.
