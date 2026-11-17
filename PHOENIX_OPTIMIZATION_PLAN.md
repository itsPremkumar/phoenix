# Phoenix Optimization — Deep Analysis & Implementation Plan

**Worktree:** `C:\Users\PREM KUMAR\Videos\phoenix-opt` · **Branch:** `optimize/code-and-build` (HEAD `f5d67de`, clean)
**Machine:** 5.9 GB RAM (~0.4–1 GB free), 16 cores, `-j 1` mandatory, MSVC 1.100.0 + rust-lld, sccache off, target dirs `C:/phx-t` (main tree, build12 in flight) and `C:/phx-opt` (this worktree only).
**Rule of the whole mission:** no feature, route, tool, model or config key may disappear. Refactor + measure only.

---

## 1. Deep analysis — what the code actually is

### 1.1 Workspace shape (measured)
| Metric | Value |
|---|---|
| `.rs` files in `crates/` | 2,784 (35.7 MB, ~1,007,300 lines) |
| Compile units in a full `phoenix-cli` build | ~700 |
| Workspace dependency declarations | 129 |
| `phoenix-cli` phoenix-crate dependencies | 59 |
| Largest rlibs | `phoenix-api` 267.8 MB, `phoenix_storage_surrealdb` 201.6 MB, `boa_engine` 56.7 MB |
| Observed full release build | 3h 23m (build9, thin-LTO) → build12 (LTO off) still hours, `-j 1` |

### 1.2 Ranked compile-time hotspots (measured, from BUILD_TIME_ANALYSIS.md)
| Rank | Hotspot | Evidence | Verdict |
|---|---|---|---|
| 1 | `phoenix-storage-surrealdb` + `compat/store.rs` | 201 MB rlib; rustc peak 1,851–2,153 MB; OOM-killed repeatedly | **split (A2)** — highest-value source change |
| 2 | `phoenix-api` merged router, 9,855-line lib.rs | 267 MB rlib; ~1 h in build9 | profile overrides already applied; router split = follow-up, not this pass |
| 3 | Derive avalanche `custom_requests.rs` (211) + `cli.rs` (160) | ~900+ generated impls | no behavior-preserving quick win; document, don't touch |
| 4 | `phoenix-agent` (15,283 ln) + `phoenix-tools` (10,829 ln) monolith roots | 197/180 async fns | module-split candidates; only if time remains after A2 |
| 5 | Thin-LTO 4 h link | **already fixed** (`lto = false`) | preserve |
| 6 | Boa JS engine | 56.7 MB rlib w/ `fuzz`; 13+ min, 796 s CPU | **A5 feature-gate + A6 fuzz removal** |
| 7 | SurrealDB cluster + `aws-lc-sys` C build | 2 GB peaks guarded by `opt-level = 0` | preserve guards |
| 8 | Localization build.rs (3.2 MB → `i18n_data.rs`) | regenerates on any `.ftl` change | A6 candidate (only with byte-verification) |
| 9 | Vendored swiftide files (brain-agent, excluded) | not compiled | nothing to do |
| 10 | provider-types zstd-19 build-time compression (5.6 MB catalog) | seconds per clean build | **A6: check in the `.zst`** |

### 1.3 `compat/store.rs` anatomy (fresh inventory, this session)
- **14,384 lines / 459 KB.** Header is 4 lines: `pub use crate::core_records::*;`, `pub use crate::memory_types::{MemoryRow, PendingMemoryProposalRow};`, `use crate::*;`, `use phoenix_core::PhoenixError;`
- `fn unavailable<T,E>()` — 167 call sites (declared-but-unimplemented stubs). `fn parse_key<T>()` — key parser.
- `pub struct Repositories` (~60 `Arc<dyn Trait>` fields) + `impl Repositories { scoped_to }` (owner re-binding).
- `pub struct Store { repositories: Arc<Repositories>, owner_id: String }` — two fields, everything else is methods.
- `impl Store` inherent facade (lines 162–7660): **789 `pub` methods, zero private methods, zero cfg blocks** — all real delegators (497 `self.repositories.` sites) or `unavailable()` stubs.
- **56 trait impls** (lines 7661–14384, ending `WorktreeRepository` at 14373), each beginning with a ~3-line `fn scoped_to(&self, owner_id) -> Arc<dyn Trait>` forwarder — pure boilerplate, ideal centralization target.
- **No `#[cfg(test)]`, no `#[cfg(windows)]`, no feature attrs anywhere in the file** → whole-block moves are safe; API preservation is provable by path identity (`phoenix_storage_surrealdb::compat::store::{Store, Repositories}` — `compat/mod.rs` is just `pub mod store;`, so converting `store.rs` → `store/` dir changes no path).

### 1.4 Domain buckets of the 789 inherent methods (scripted count, this session)
| New module | Methods | Contents (name families) |
|---|---|---|
| `store/mod.rs` (core) | 13 + structs | constructors/accessors, `new`, `health_check`, `execute_statement`, `schema_version`, `vacuum_into`, `kv_get/set/del`, helpers, `Repositories`, `Store` |
| `store/memory.rs` | ~110 | affective, scenarios, memory records/fts/vectors/relations/prefs/summaries/conflicts/lifecycle, episodic/semantic/procedural/working/prospective, consolidation, journal, cognitive, beliefs, experiences, extraction, utility, daily logs |
| `store/threads_runs.rs` | ~75 | thread lifecycle/state/history/branches/uploads/artifacts/suggestions/roster, messages, runs + events + tool invocations + permissions, child runs, run glue (browser prep, model binding) |
| `store/tasks_goals.rs` | ~112 | tasks + deps + claims/leases, goals, goal contracts/loops, goal-task graph, recipes, jobs |
| `store/bots_agents.rs` | ~75 | bots, profiles/revisions/proposals, routines, model config, agent messages/inbox, subagent batches, managed subagents, kill switch |
| `store/swarms.rs` | ~35 | swarms, members, plans, incidents |
| `store/groups.rs` | ~45 | group tree/members/messages/presence/activity/resources/rules/links/goals/events/parents/relays |
| `store/automation.rs` | ~64 | automations + runs + receipts, autopilot, cron jobs/runs, scheduled jobs/runs, workflows |
| `store/skills_learning.rs` | ~70 | skills + tiers/proposals/revisions/graph/curator, mods/holds, evolution (experiments/candidates/evaluations/examples/traces/versions/decisions), learning, feedback, decisions, benchmarks, credentials |
| `store/identity_auth.rs` | ~35 | users, sessions/PATs, ownership/legacy claims, peer identity/invites/pairings/receipts |
| `store/sessions_context.rs` | ~40 | session search/index, session messages, side effects, context windows, session peers, compat threads/runs, assistants |
| `store/projects.rs` | ~45 | projects, instructions, threads, decisions, locks, handoffs, conflicts, checkpoints, claims, evidence, approvals, crew, presence, events, trajectories |
| `store/proactive.rs` | ~25 | the `proactive_*` family |
| `store/ops_channels.rs` | ~60 | audit, channels/deliveries, notifications, war rooms, repair, routing/RSI, usage, queue, estop, health, operations, restore/export, harness, boards, companies, capabilities |
| `store/artifacts_brain.rs` | ~15 | artifact lineage, brain files/proposals, worktrees, file intents |

The 56 trait impls distribute into the same files by domain (e.g. `MemoryRepository` → memory.rs, `RunRepository`/`TaskRepository` → threads_runs.rs / tasks_goals.rs, …). A verification script asserts **every method lands in exactly one fragment** (789 = 13 core + 776 fragments) and that no name is duplicated or lost.

### 1.5 Dependency duplication (`cargo tree -d`, saved to `.tmp/cargo_tree_dupes.txt`)
Same-version duplicates (feature-set splits — usually benign): `anyhow 1.0.104`, `aho-corasick 1.1.5`, `data-encoding 2.11.1`, …
Cross-version duplicates: `darling 0.20/0.23/0.24`, `base64 0.22/0.23`, `bitflags 1/2`, `block-buffer 0.10/0.12`, `convert_case 0.10/0.11`, `cpufeatures 0.2/0.3`, `crypto-common 0.1/0.2`, …
**B3 policy:** align only *patch-level-safe* pairs via `cargo update -p X --precise Y`; verify with a full check + tests. Never force majors. Most cross-version pairs here are semver-incompatible → expected honest outcome: few or no safe alignments; documented as such.

### 1.6 Feature wiring today (why lean builds are impossible)
```
phoenix-cli → phoenix-tools → phoenix-code-mode → boa_engine (+icu_*)
phoenix-cli → phoenix-tools → phoenix-computer, phoenix-multimodal (unconditional pub use in tools/lib.rs:10-68)
phoenix-cli → phoenix-host-composition → phoenix-tools (same)
phoenix-graph-engine → phoenix-code-mode
```
`[code_mode] mode = "off"` in phoenix.toml only hides the tool at runtime — Cargo still compiles Boa. Only Cargo features can skip it.

### 1.7 Already-fixed (MUST preserve — all diagnosed with hard evidence)
Short target dir (os-error 206), WMI-detached launches (harness-kill), `-j 1` (OOM), profile overrides (2 GB peaks), `lto = false` (4 h link), sccache removal (dep-info overflow), duplicate-route panic, OpenRouter `/v1/models`, workspace jail, SurrealDB 4.0.1 pin. **None of these may be reverted.**

---

## 2. Part A — Code optimization plan (no feature removal, ever)

### A2. Split `compat/store.rs` → `compat/store/` directory (the centerpiece)

**Target layout:** `store/mod.rs` + 14 domain modules (table §1.4). `store.rs` is converted to `store/mod.rs` containing: the exact 2 `pub use` re-export lines, helpers, `Repositories` + its impl, `Store` + its constructor/accessor impl, `mod` declarations. Every other line moves verbatim.

**Mechanics (scripted, idempotent, grep-verified after each step):**
1. Python script (uv cpython 3.13.14, run with `-I`, written to `.tmp/`) parses method/impl boundaries by line numbers captured from the pristine file (never re-derived mid-edit).
2. One domain per execution: cut the line range → write fragment file with header
   ```rust
   use super::{parse_key, unavailable, Store};
   use crate::*;
   use phoenix_core::PhoenixError;
   ```
   → delete the range from mod.rs → re-verify counts → `cargo check`.
3. **Fragment ordering rule:** because sibling modules can't see each other's private items, any `fn` without `pub` found during extraction is bumped to `pub(crate)` (externally invisible either way — API unchanged). Current inventory says there are none, the script asserts this rather than assuming it.
4. Trait impls move as **whole blocks only** (a trait impl must stay complete). Method-fragment files may hold multiple `impl Store` blocks — legal in Rust.
5. `pub use crate::core_records::*;` and `pub use crate::memory_types::{…}` stay **exactly once, in mod.rs** — that keeps `compat::store::*` re-exports identical for every caller.
6. Unused-import warnings in fragments are fixed by pruning the per-file header to what each fragment actually references (script pass after check is green).

**Incremental protocol (per mission):** move ONE domain → `cargo check -p phoenix-storage-surrealdb -j 1` (fast: only the crate re-type-checks; deps warm) → on green, milestone check `cargo check -p phoenix-cli -j 1` → `git add` ONLY the split files → commit `refactor(storage): split store facade — <domain>`. First check after the baseline build is cold (~1.5–2.5 h); subsequent per-domain checks are minutes.

**API-preservation guarantees (checked by script + final diff):**
- Same public paths: `compat::store::{Store, Repositories}`; same inherent method set (789); same 56 trait impls; same stub count (167 `unavailable` sites preserved verbatim); same re-exports.
- Post-split proof: `grep -c` totals on the new tree (methods, impls, stubs) must equal the pristine-file counts recorded in §1.3.

### A3/A4. Duplication removal + reuse (only where behaviour is byte-identical)
| Candidate | Action | Risk control |
|---|---|---|
| 56 × `fn scoped_to` forwarders in trait impls | if bodies are the identical one-liner shape → one `macro_rules!` helper generating each forwarder inside its impl | diff bodies first; expand-match test; commit isolated |
| `unavailable`/`parse_key` duplicates elsewhere in the crate | grep for second definitions → centralize | grep-verified before/after |
| Duplicated constants (javascript.rs limits and similar) | hoist to a `pub(crate) const` in the same crate | only exact-value duplicates |
| `expand_tilde`, `canonical_json`, `truncate_chars`, `estimate_tokens`, notify-redaction vendoring | **already consolidated 2026-11-12 on main** — verify still clean, skip | — |
| `personalized_pagerank` ×2, `parse_json_with_repair` ×2, browser sync/async stacks | **SKIP — deliberately different implementations** (documented false-positives/known-divergent) | — |
| Shared helpers into existing crates (`phoenix-core`, `phoenix-utils`, `phoenix-contracts`) | only when ≥2 crates share byte-identical logic | no new crates created |

### A5. Feature-gate optional subsystems (defaults ON — nothing changes for existing users)
Feature tree (exact propagation mapped from the chains in §1.6, refined during execution):
```
phoenix-tools:   code-mode   = ["dep:phoenix-code-mode"]
                 computer    = ["dep:phoenix-computer"]
                 multimodal  = ["dep:phoenix-multimodal"]
                 default = ["code-mode","computer","multimodal"]
phoenix-graph-engine: code-mode = ["dep:phoenix-code-mode"] (+ cfg-gate its code-mode use)
phoenix-host-composition: code-mode/computer/multimodal/graph-engine pass-through (+ cfg-gate config mapping)
phoenix-cli: code-mode/voice/computer/multimodal/graph-engine = pass-through; default = all ON
```
- `pub use phoenix_multimodal::*` etc. become `#[cfg(feature = "…")]`; tool-registration sites get matching `#[cfg]` so a lean build registers everything else unchanged; `ToolRegistry` field for `CodeModeConfig` becomes `#[cfg(...)]`-gated or kept with a `None` default (whichever compiles cleaner).
- Runtime switch `[code_mode] mode = "off"` stays, untouched.
- Lean build (documented, tested): `cargo check -p phoenix-cli --no-default-features -j 1` must PASS (that's the A5 gate), while default builds are bit-for-bit the same feature set as today.

### A6. Small verified removals / pre-generation
1. Root `Cargo.toml`: `boa_engine` `features = ["fuzz"]` → `[]` (prior analysis: no compiled crate uses boa fuzz APIs; saves ~19 MB rlib + LLVM work). One-line change, verified by rebuild.
2. `phoenix-provider-types`: check in `canonical_models.json.zst`, build.rs decompresses when present (falls back to compressing). Byte-equality asserted between both paths before commit.
3. Localization pre-generation: attempt only if the generator is deterministic; verify generated `i18n_data.rs` byte-identical; otherwise leave and document.
4. `phoenix-diagnostics`: **stays in workspace members** (mission instruction; zero effect on the binary build).

---

## 3. Part B — Build-time optimization (measure first, one change at a time)

| Step | Protocol | Decision rule |
|---|---|---|
| **B1 baseline** | When build12 finishes (RAM freed): WMI-detached `cargo build --release -p phoenix-cli -j 1 --timings` in the worktree, `CARGO_TARGET_DIR=C:\phx-opt`, `TEMP/TMP=C:\phx-opt\build-tmp`. Record top-3 crates + link time in `BUILD_OPT_RESULTS.md` | — (baseline; nothing changed) |
| **B2 no-op×2** | Run the same build twice after baseline; second must compile nothing. If not: `CARGO_LOG=cargo::core::compiler::fingerprint=info` → fix bad `rerun-if-changed` declarations | fix only real always-dirty build scripts |
| **B3 dupes** | Align safe patch versions only; full check + tests after each | honest null result acceptable |
| **B4.1 share-generics** | `-Cshare-generics=y` via `RUSTFLAGS`, one measured run (hub crates at opt 0/1 + cgu=16 are the exact case where it helps) | keep only if measured win; else revert flags |
| **B4.2 profile.fast** | `[profile.fast] inherits release, lto=off, opt-level=2, codegen-units=16, incremental=true`; measure cold + incremental dev-loop times | keep only if it beats release-incremental for the dev loop |
| **B4.3 -Zthreads** | nightly-only, OPTIONAL documented path in BUILD_OPT_RESULTS.md (never default toolchain) | document, don't adopt |
| Forbidden | sccache, mold, `-j>1`, in-repo target dir, casual profile-key edits | hard rules |

All measurements keep target dir/toolchain/flags constant; every number recorded with command + log path.

---

## 4. Verification gates (after every meaningful change + at the end)
```
cargo check -p phoenix-cli -j 1                      (0 errors; warnings documented)
cargo check --workspace --all-targets -j 1           (every REAL error fixed)
cargo build --release -p phoenix-cli -j 1            (binary runs)
phoenix doctor        → 0 Fail
phoenix serve         → /api/health 200
phoenix exec "<prompt>" → real turn, ≥1 tool call, exit 0
bunx tsc --noEmit ; node --test tests/unit/*.test.mjs   (frontend untouched → expected green)
cargo test (per-crate / batched; RUST_MIN_STACK=64 MB already set)
phoenix --help + doctor feature list + API route list   → before/after identical
```

## 5. Execution order & realistic timeline
1. **Now:** build12 finishes in main tree (no contention) — read-only prep done meanwhile ✅
2. **B1 baseline** (cold, ~2.5–3.5 h, detached) → while it runs: NO source edits (fingerprints must stay honest)
3. **A2 split** (first check cold ~1.5–2.5 h, then ~14 domain steps × minutes) + commits
4. **A3/A4 dedup** → **A6 small items** → **A5 feature gates** (each gated by check)
5. **B2/B3/B4** measured experiments on the warm tree
6. **Full verification gates** → **BUILD_OPT_RESULTS.md + final report**

## 6. Risks & mitigations
- **RAM (0.4–1 GB free):** one cargo at a time, ever; WMI-detached; monitor before/after each launch; never kill the harness.
- **Mid-build edits invalidate fingerprints:** source edits frozen during B1; edits allowed during A2's own check runs (storage compiles late, we check immediately per step).
- **Store API drift:** scripted count-assertions + `phoenix --help`/routes/doctor before/after diffs.
- **Piped-cargo false success:** always explicit `EXIT=$?` capture, logs read for `error[E]`.
- **Subagent cap (1–2):** work inline, serialized; no parallel agents.

## 7. Commit plan (worktree branch only — no push, no merge)
Scoped commits after each verified step (`refactor(storage): split store facade — <domain>`, `refactor(storage): centralise scoped_to forwarders`, `feat(build): feature-gate optional subsystems (defaults on)`, `build(deps): drop boa fuzz feature`, `build(provider-types): check in precompressed catalog`, `docs: build optimization results`). Stage ONLY files this mission changed; never `.env`/`phoenix.toml`/`llm.yaml`; never `git add -A`.

## 8. "Done" means
store.rs split with unchanged public API; measured duplication reductions; feature gates with defaults ON and a passing lean build; before/after build numbers recorded; ALL verification gates green in the worktree; honest report including null results.
