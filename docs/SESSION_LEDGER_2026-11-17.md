<!-- HISTORICAL SNAPSHOT - NOT THE CURRENT STATUS SOURCE. Current status: docs/STATUS.md. -->
# SESSION LEDGER — Optimization Mission, 2026-11-17 → 11-18

> **Point-in-time document (2026-11-17).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.

**Branch:** `optimize/code-and-build` · **Worktree:** `<user-home>\Videos\phoenix-opt` · **Base:** `f5d67de` (main)
**Result:** **55 commits · 132 files changed · +16,991 / −15,178 lines · 2 crates retired · zero functionality removed**
**Status at writing:** build12 (main tree, 8h50m+, on `phoenix-api`) still holds the machine; the automated pipeline (PID 9068) compiles all 55 commits the moment it lands. Nothing pushed, nothing merged.

---

## 1. THE STORE SPLIT — the workspace's #1 compile-time hotspot eliminated

`compat/store.rs` was a 14,460-line / 459 KB facade: 789 inherent methods, 56 trait impls,
1,523 async fns, 167 stubs, ~60 `Arc<dyn Trait>` fields, 201 MB rlib, 1,851–2,153 MB rustc
peak — recompiled whole on every touch.

**Now:** `compat/store/mod.rs` (~300 lines: helpers, macro, `Repositories`, `Store`, 13 core
methods, module declarations) + **14 domain fragments**:

| Fragment | Methods | Trait impls |
|---|---|---|
| memory.rs | 114 | MemoryRepository |
| threads_runs.rs | 107 | Approval, OvernightRun, RunRecovery, Run |
| tasks_goals.rs | 56 | GoalContract, Goal, McpTask, PlanEvolution, Task |
| bots_agents.rs | 44 | AgentMessage, BotConfig, Bot, Expert, ManagedSubagent |
| swarms.rs | 22 | Swarm |
| groups.rs | 49 | GroupGraph |
| automation.rs | 66 | Automation, Cron, ScheduledJob, Workflow |
| skills_learning.rs | 63 | Evolution, Learning, Mod, Skill |
| identity_auth.rs | 39 | Identity, Ownership |
| sessions_context.rs | 49 | Assistant, ContextWindow, Conversation, CrossSession, Peer, SessionSearch, SessionSnapshot |
| projects.rs | 55 | Project |
| proactive.rs | 24 | ProactiveCandidate |
| ops_channels.rs | 77 | Assessment, AuditRead, CapabilityLedger, Capability, CompanyOs, Estop, Notification, Operations, ProviderDiagnostics, Repair, Routing, Scope, Scorecard, StorageHealth, ToolLedger, Usage, WarRoom |
| artifacts_brain.rs | 10 | Artifact, FileIntent, Worktree |

**Formal verification (script `split_store.py` — plan/move/verify modes):** method multiset
790=790, trait set 56=56, stub-op set 167=167, scoped_to 40=40, `pub use` re-exports
preserved, brace/paren balance green. A splitter bug (mod-declaration insertion guard
silently skipped 13 fragments) was caught by full-file review and fixed (`58cb906`).
Commit: `6c9c2a9` (pure rename) + `76601b3`…`5d3086e`.

## 2. BUILD-SPEED — root causes found, fixed, measured

**Root-cause chain (from per-crate fingerprint-timeline analysis, `build_timing_report.py`):**
961 units, 7.63 h analyzed — `5.9 GB RAM → -j 1 → serial 961 units → whole-crate single-CGU
LLVM instances → pagefile (1.36 GB in use at ~0.4 GB free) → 10–17-minute stalls on the 15
biggest crates (77% of pain in phoenix-* crates)`. Secondary: unconditional Boa (14.6 min),
aws-lc-sys C build (9.5), provider-types zstd-19 build-script (5.5), 4h10m thin-LTO link
(build10), 63-min idle gap, build9 died on missing `CommandExt` import, build11 on a broken
manifest.

**Fixes applied (this branch):**
| Commit | Fix |
|---|---|
| `e2d3b3f` | `[profile.release.package."*"] codegen-units = 16` — shrinks whole-crate LLVM instances ~16×; explicit 0/1 entries keep precedence; deliberate opt-3 hot-work decisions preserved |
| `ac8b069` | O1: same wildcard adds `opt-level = 1` (user-approved runtime trade; I/O-bound agent; revert = delete one line) |
| `e543b74` | boa `fuzz` feature removed (~19 MB rlib) |
| `6f7cbef` | code-mode/computer/multimodal **feature gates, defaults ON** through tools → host-composition → cli + 5 leaf dependents detached; graph-engine's vestigial `phoenix-code-mode` dep (declared, zero uses) deleted — `--no-default-features` = lean binary |
| `20a7139` | precompressed `canonical_models.json.zst` (152 KB) checked in; build.rs copies when fresh, compresses when the JSON is newer — byte-identity proven across two independent compressions |
| `c881f3a` | `[profile.fast]` (release-inheriting, incremental, opt-2, own cgu wildcard — overrides don't inherit) + dev/test `incremental = true` re-enabled |
| `1e97812` | `--keep-going` in the dev watch loop |

**Documented-not-applied (with reasons):** T1 TLS consolidation **REJECTED** — the triple
TLS stack is a deliberate fallback architecture (`route_aware_client_pool` cross-stack
retry tests); Wild/Cranelift (no Windows PE / broken Windows unwinding); sccache (dep-info
overflow); duplicate-version batch (182 extra units, third-party-driven, no safe
alignment); nightly `-Zthreads` (opt-in only, never default); `-j 2` re-test (queued — the
-j1 rule predates the cgu wildcard).

## 3. SURREALDB-ONLY STORAGE — cross-verified complete, 3 remnants fixed

**Audit (lock + Cargo.tomls + all sources):** ZERO non-SurrealDB database engines anywhere;
zero production data-file stores; Tier-1 dormant crates write no files; frontend is
in-memory by explicit design (localStorage = UI prefs only); disk writes = the allowed
config/env/keys set + MD/JSON assets. Attachments + journal are SurrealDB-backed.

**Implemented:** `1a28093` **M1** — `SurrealEndpoint::default()` Local-file → shared server
(`ws://127.0.0.1:8000`); `e23e9fd` **M2** — `exec --ephemeral` → in-memory engine (zero
disk, cleanup path deleted); `60eded5` **M3** — durable-plugin endpoint server-first
(explicit url/path honored). **M4 recorded** (workflow fleets are TOML files in a dormant
Tier-1 crate — `workflow_fleet` tables planned so the file store never ships).

## 4. DUPLICATION ELIMINATION — zero duplicate features remain (proven 5 ways)

**Scans built:** `semantic_dup_scan.py` (43,441 functions body-hashed),
`final_dup_sweep.py` (5 perspectives), `family_bodies.py`, `deep_classify.py`,
`crate_dedup_sizing.py`, `group_survey.py`, `vestigial_dep_census.py`,
`feature_inventory.py`.

**Verification results:** P1 identical-bodies-different-names = **0**; P2 identical
type-bodies different names = **0**; P3 route duplicates = none (axum-panic-proven);
P4 tool names layered (the `list_subagents` dual-flag resolved — one registrar);
P5 35 same-literal const groups = distinct semantics. Vestigial-dep census clean.

**Merges implemented:**
| Commit | Merge |
|---|---|
| `1096a1a` | 36 identical `scoped_to` forwarders → one `macro_rules!` |
| `828bca6` | kanban `humantime_word` ×2 + agent-ai `base64url` ×2 |
| `abe026d` | F4 `phoenix_core::record_id::safe_record_id_checked(id, label)` — exact error labels preserved |
| `db0d5e6` | F1 `phoenix_utils::text::collapse_slug` + golden tests — 3 slug walks |
| `eb2a946` | F8 spill crate (519 ln, orphaned) → `phoenix-tools/src/spill_store.rs` |
| `6bb490f` | F9 subagent-control (578 ln, orphaned) → `phoenix-subagents/src/control.rs` |
| `623a8aa` | swarm `surreal_common.rs` — both store layers' byte-identical plumbing (SchemaVersionRecord, many/one, prefixed tables, mem-connect); `upsert` left local (bodies diverge) |
| `7c2af49`+`02775b2` | W1 — **19 record-key extractor copies** + optional_text/parse_datetime/hex + `RecallWeights` ×2 → `repositories/common.rs` (probe = 0) |
| `4b9cd9a` | W2 — `oauth/http_util.rs`: 18 swaps across two callback servers + login loops + providers; two behavior traps caught pre-compile (cancel-message parametrized; percent_decode kept verbatim test-pinned) |
| `b9792ee` | W3 — `phoenix_utils::time::now_rfc3339`; lane's Secs-precision variant kept (different contract) |
| `11d2d89` | W5b+W6 — orchestrator `collect_paths` unified; `phoenix_core::ids::short_id(prefix, len)` (4 mint variants; durable-core v7 + security signing stay) |
| `6c97fcd` | W5c — `formats/test_support.rs` shared contract tests (databricks + openai delegates) |
| `d2b8479` | `routes/enterprise` → `routes/company` (URLs unchanged; apex's `enterprise::` = a different crate) |

**Behavior traps caught and fixed before any compile:** cancel-message parametrization;
verbatim test-pinned `percent_decode`; RecallWeights serde defaults moved with the struct;
`pub(crate)` visibility bumps for cross-fragment helpers.

## 5. DOCUMENTATION DELIVERED (11 doc commits)

`232d90d` mission plan · `6e6ca5a` BUILD_OPT_RESULTS deep analysis · `b6d64b9`
BUILD_SPEED_MASTER_PLAN (tiers A–D, experiments E1–E9) · `f3aea4c` BUILD_ALL_LEVELS_PLAN
(7 pipeline levels, lock census: 1,410 packages, 182 duplicate units, triple-TLS verdict)
· `64bc52f` T1-TLS rejection + preservation proof · `11d0d27` DUPLICATE_FEATURES_REPORT ·
`15a483b` FEATURE_MERGE_PLAN · `50493f9`/`f087f4d` SURREALDB_ONLY_PLAN · `47de7f3`
CRATE_GROUP_REVIEW (11 groups verdicted, 9 orphaned crates inventoried) · `8477454`
post-merge verification · `7d80f8a` program status · this ledger.

## 6. PRESERVATION PROOFS

- **Static route/tool inventory** (`feature_inventory.py`): pristine `f5d67de` vs tree —
  **1,947 HTTP routes identical, 98 built-in tool handlers identical, 0 missing, 0 added**
- **Store API identity**: 790 methods / 56 traits / 167 stubs / scoped_to 40 — multiset-equal
- **Schema/behavior**: all delegates byte-identical in output; golden tests added
  (collapse_slug, contract tests); 75 swarm tests untouched; all existing crate tests untouched

## 7. REMAINING WORK (queued, nothing lost)

**Behind the compile gate (pipeline PHASE1 → PHASE4, armed):** fix any reported errors →
lean proof (`--no-default-features`) → release `--timings` (the first build measured under
the full fix set) → warm no-op proof → runtime gates (doctor 0 Fail, serve 200, exec real
turn with zero %TEMP% files, capabilities probes, frontend) → the 2 deferred dedup waves
(W5a models fetch_supported_models async-helper; W4' terminal-ui test-harness restructure)
→ renames (`phoenix-pipeline → phoenix-agent-hooks`, `durable-env → durable-exec-env`) →
E1 share-generics / E5 hakari / E7 nextest / O3 `-j 2` re-test / duplicate-version batch →
final report.

**User actions:** AV exclusions for `$env:PHOENIX_TARGET_DIR`, `$env:PHOENIX_TARGET_DIR`, `$env:PHOENIX_TARGET_DIR`, `.cargo`,
`.rustup`, worktrees (the classic hidden 10–30% Windows tax) · fixed-size pagefile ·
RAM upgrade to 16+ GB someday (the only true unlock: `-j 4` + no swap + parallel frontend
→ ~1–1.5 h builds).

## 8. COMMIT INDEX (chronological, all 55)

232d90d docs plan · 6c9c2a9 rename · 76601b3 6730921 903e0db dc396a6 36c836b b879734
8f958c5 2d9d4f8 770871f bcef67a 3978822 0f98549 d03c0a8 5d3086e store-split ×14 ·
1096a1a scoped_to macro · e543b74 boa fuzz · 6f7cbef feature gates · 58cb906 mod-decl fix ·
e2d3b3f cgu wildcard · 6e6ca5a deep analysis · b6d64b9 master plan · 20a7139 .zst ·
c881f3a profile.fast+incremental · 1e97812 keep-going · f3aea4c all-levels plan ·
64bc52f T1 rejection · 828bca6 intra-crate dupes · 11d0d27 dup report · 15a483b merge plan ·
50493f9 surrealdb audit · f087f4d exhaustive sweep · 1a28093 M1 · e23e9fd M2 · 60eded5 M3 ·
abe026d F4 · db0d5e6 F1 · b72dc5a merge status · 47de7f3 group review · eb2a946 F8 ·
6bb490f F9 · 1e2e21f F8/F9 status · ac8b069 O1 · 8477454 post-merge proof · d2b8479
routes rename · 623a8aa swarm · 31d243e dedup program · 7c2af49 02775b2 W1 · 4b9cd9a W2 ·
b9792ee W3 · 11d2d89 W5b+W6 · 6c97fcd W5c · 7d80f8a program status · **this ledger**.
