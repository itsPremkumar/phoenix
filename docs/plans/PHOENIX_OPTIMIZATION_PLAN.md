# Phoenix Optimization Plan (verified edition)

**Baseline revision:** 2026-12-18, HEAD `47a781dff9d43a9c632ea4d0aac6d6d27e55e258`
**Status:** point-in-time audit; refresh the revision and dirty-tree count after optimization commits
**Sources:** current source files, `PHOENIX_BUG_TRACKER.md`, `PHOENIX_AGENT_HANDOFF.md`,
`PHOENIX_RELEASE_READINESS.md`, `PHOENIX_LIVE_TEST_RESULTS.md`, and four source sweeps
(feature gating, build profiles, frontend, database).
**Rule:** a status here is a claim only with the evidence noted next to it. `DONE` means
evidence exists in the repo; `PARTIAL` means groundwork exists without recorded results;
`REQUIRED` means no implementation found.

---

## 0. Corrections to the first edition of this plan

| Earlier claim | Verified reality |
|---|---|
| Release binary ~886 MB | Historical comment only. Measured gateway binary (2026-12-15): **171,530,240 bytes (~171 MB)**, built in 9m30s. |
| Enable Thin LTO for release | Repo documents a **4h10m** thin-LTO link on this 5.9 GB machine (`Cargo.toml:494-505`). Keep `lto = false` here; treat LTO as a measured experiment on a stronger machine only. |
| `panic = "abort"` in release | Not applied and not yet justified; plugins may rely on unwind. Treat as an experiment with a crash-path test, never a blind default. |
| Build stalls 10-17 min | Historical (`BUILD_OPT_RESULTS.md`, deleted from tree). Current profiles already contain the cgu-16 mitigation; no fresh measurement exists. |

---

## 1. Build performance - PARTIAL

### Already applied (evidence: `Cargo.toml`, `.cargo/config.toml`)
- `[profile.release]`: `lto = false` (deliberate), `codegen-units = 1` for the workspace,
  `[profile.release.package."*"] opt-level = 1, codegen-units = 16`
- Per-crate caps: `surrealdb` opt 0; `phoenix-storage-surrealdb` opt 0 / cgu 16;
  `phoenix-api` opt 0 / cgu 64; `phoenix-supervisor` and `phoenix-cli` opt 1 / cgu 16
- `[profile.fast]` (opt 2, incremental). The tracked root manifest now sets
  `debug = 0` and `incremental = false` for dev/test. A verbose Cargo check on
  2026-12-19 showed that the user-level
  `C:\Users\PREM KUMAR\.cargo\config.toml` sets dev debug info to
  `line-tables-only`, which takes precedence over the manifest. The checked-in
  `.cargo/config.toml` therefore also pins `debug = 0` and `incremental = false`
  for dev/test so direct workspace builds keep the disk policy even with that
  user setting. Verify the resulting compiler flags after the override is in
  place. The dev profile also uses `panic = "abort"`, sparse crates.io, and
  rust-lld on windows-msvc.
- Session-only sccache scripts (`powershell/build/Enable-Sccache.ps1`,
  `Verify-Sccache.ps1`): measured 112s -> 24.5s warm (135 hits / 0 misses, 2026-12-15)

### Required
1. **Measurement pass (highest value):** record wall time, peak RAM and binary size for
   `cargo build --release -p phoenix-cli -j 1` before/after each experiment. The
   historical experiment tables were never filled.
2. Queued experiments: `-C share-generics=y` (E1), incremental linking for dev (E4),
   `cargo-hakari` (E5), `cargo-nextest` (E7), checked-in `.zst` catalog (E8),
   aws-lc prebuilt bindings (E9), `-j 2` re-test if RAM allows.
3. Machine-level (operator): AV exclusions, fixed pagefile, SSD target dir.
4. sccache stays session-only: CI rejects it due to the Windows 32,767-char command line.

---

## 2. Binary size / feature gating (PA-10) - PARTIAL

### Already done
- `phoenix-tools` leaf defaults empty (`default = []`); workspace deps use
  `default-features = false` (root `Cargo.toml:358`)
- **code-mode gating complete** (all sites; commit `af581455`); documents gating complete
- All re-exports gated; host/CLI feature plumbing exists

### Required
1. Gate **computer** in `phoenix-tools`: `lib.rs:873` (`computer_policy`), constructors
   `1186-1190`, `1649-1654`, specs `392-436`/`1440-1443`, executors `3322-3480`,
   `handlers.rs:389-405,655-656`, `builtins.rs:101` (`COMPUTER_FAMILY`).
2. Gate **multimodal**: `lib.rs:182-192` (config fields), `358-373` (audio config),
   `651-662` (tool names), `861` (audio field), constructors `1178-1179`, `1641-1642`,
   specs `1431-1438`, executors `3263-3312`, `3902-3944`, `handlers.rs:344-369,613-615,837`.
3. Gate `phoenix-host-composition` policy fields (`126-140`, `166-168`) and the
   `phoenix.tools.computer` bundle (`1300-1302`); add CLI-side gating
   (`ops/capabilities.rs:662`, `config/features.rs:195-201`, `server/serve.rs:2698`).
4. **Feature-unification blocker:** `phoenix-api` (multimodal), `phoenix-api-parity-rest`
   (multimodal) and `phoenix-api-execution` (computer) enable these in the same graph, so
   `--no-default-features` still compiles them. Only code-mode is genuinely droppable today.
   Decide per consumer whether it truly uses the subsystem before claiming a lean profile.
5. Afterwards: measure binary size per profile (`minimal`, `cli`, `tui`, `desktop`) and
   record the numbers.

---

## 3. Frontend - PARTIAL (splitting good, runtime optimization missing)

### Already exists (`frontend/src`)
- 42 lazy workspace sections (`workspace-view.ts` `VIEW_REGISTRY`) plus lazy routes
  (`App.tsx`: BotDetailView, DesignSystemView) and a `next/dynamic` equivalent (`dynamic.ts`)
- Vendor manual chunks (react / markdown / icons), `sourcemap: false`, ES2022 target,
  `optimizeDeps.include` + `server.warmup` for dev

### Done 2026-12-17 (this lane)
- **Bundle budget ratchet:** `scripts/check-bundle-budget.mjs` (pure `logicalName`,
  `collectSizes`, `evaluateBudget` + a main guard), `bundle-budget.json`, script
  `check:bundle`, wired into `verify`, unit test `tests/unit/bundle-budget.test.mjs`.
  Baseline after the build: **JS 3426.8 KiB (gzip 969.9 KiB), CSS 99.2 KiB, 71 chunks**;
  largest chunk `index.js` 842.0 KiB (245 KiB gzip) - the main app entry, over Vite's
  500 KiB warning. Growth beyond 1 KiB tolerance fails.
- **Transcript windowing:** `src/lib/transcript-window.ts` (pure `nextWindowState`,
  `ensureIndexVisible`, `initialStart`, `revealEarlier`, `earlierLabel`; `INITIAL = 60`,
  `CHUNK = 40`) wired into `ChatView.tsx` - bounded DOM at the live tail, frozen while the
  operator reads history, always renders the current search hit, "Show earlier" pins the
  window per thread. Search scrolling now defers one frame so a just-expanded hit is
  mounted. Tests: `tests/unit/transcript-window.test.mjs` 7/7.
- Deferred with reasons: gzip/brotli precompression (the gateway's `ServeDir` does not
  serve precompressed files, so it would only bloat dist); `BotLogsPanel` virtualization
  with `@tanstack/react-virtual` (package.json/bun.lock are shared with active
  concurrent lanes - needs an integrator window).

### Required
1. True virtualization for read-only unbounded lists (bot logs first) once the lockfile
   is free; chat transcript/kanban full virtualization waits for a runnable browser suite.
2. Move heavy main-thread work (markdown parsing, QR decode) into Web Workers - none exist.
3. Optional dev-only bundle visualizer; Lighthouse CI with a performance budget.
4. Non-null Suspense fallbacks (currently `null`) and prefetch on nav intent.
5. Tauri bundle: no size/compression tuning recorded - review after the above.

---

## 4. Database performance (SurrealDB 4.1.0, external server) - PARTIAL

### Already exists
- **564 unique `DEFINE INDEX` over 283 tables** (608 statements in 37 migrations) with
  index-hygiene migrations `0104`/`0106`/`0107` (drops EXPLAIN-proven redundant)/
  `0108` (EXPLAIN-proven gap fill)/`0117`
- **EXPLAIN regression tests:** 10 hot query shapes assert index scan and no `TableScan`
  (`tests/integration/phoenix-storage-surrealdb/explain_plans.rs`), plus FTS plan
  (`search_features.rs`) and KNN plan ordering (`vector_quality.rs`)
- 9 HNSW indexes (dim 384, cosine) across memory/graph tables
- Query latency stats / slow-query tracking in the engine; retrieval-quality benchmark
  harness (`phoenix-memory-retrieval/src/retrieval/benchmark.rs`)

### Required
1. **Bound client request buffering:** SurrealDB Rust SDK 4.1.0 exposes
   `Connect::with_capacity` to bound its remote request channels and WebSocket response
   routing map; the default is unbounded. Add a validated setting to
   `ConnectionTuning` and verify bounded backpressure on the isolated server. A separate
   multi-connection pool is not justified: cloned SDK clients share a physical connection
   and are designed for concurrent requests. See the official
   [Rust concurrency guidance](https://surrealdb.com/docs/reference/rust/concepts/concurrency).
2. **Benchmark harness:** no criterion/divan targets exist anywhere; add storage hot-path
   benches and fill `PHOENIX_PERFORMANCE_BASELINE.md` (currently empty).
3. HNSW tuning: all indexes use defaults (no M/EFC/ef); benchmark recall vs latency per
   workload before changing.
4. **Batch goal-plan writes (implemented; isolated integration verified):**
   `SurrealCoreStore::apply_goal_task_plan` and
   `apply_goal_task_plan_and_approve_swarm_revision` now batch task, route, and
   dependency-edge writes and reconciliation deletes with bounded arrays and server-side
   `FOR` loops. The relation endpoints are first bound to local variables so SurrealQL
   parses them as record references. `task_dispatch` passed 10/10, including approval
   replacement and rollback/retry paths, against the isolated external store. Exact
   command and exit evidence are in `PHOENIX_PERFORMANCE_BASELINE.md`.
5. **EXPLAIN coverage extended:** thread and message summary plans are asserted against
   the intended composite indexes, and the no-TableScan assertion remains active. The
   isolated `explain_plans` target passed 1/1.
6. **Batch session summaries (implemented):** search and browse aggregate message counts
   and latest timestamps by `thread_id`, then fetch owner-scoped thread rows in bounded
   batches. The intended thread and message indexes are explicit query hints. The
   `session_search_batches_summaries_for_each_mode` coverage passed inside the memory
   records library run; two separate recall tests in that run failed and remain open.
7. **Bound scroll reads (implemented):** scroll mode fetches an owner-scoped anchor and
   only bounded before/after windows through `message_thread_owner_created`, retaining
   anchor inclusion and ordering. The same session-search test exercises read and scroll
   modes.
8. **Usage dashboard N+1 removed:** nested owner-scoped projections load preview messages
   and run usage totals for the selected thread page. The isolated facade test covers
   sessions without usage and asserts exactly 3 SELECT statements per dashboard call.

---

## 5. Correctness track (context the optimization must not regress)

Status per `PHOENIX_BUG_TRACKER.md` at this revision:

| Status | Items |
|---|---|
| VERIFIED | F18 |
| FIXED_PENDING_VERIFICATION | F04, F05, F06, F07, F08, F09, F10, F11, F13, F15, F16, F17, F19, F20, N-01, N-02, N-03 |
| IMPLEMENTING | F03, F12, F14 |
| ANALYZING / NOT_STARTED | F02, F01 (inventory done; 12 real-bug candidates unfixed) |

Open work: serve.rs handoffs unverified (F10 fleet batch, F02 recovery sweep, F04b memory
catch-up); clippy baseline red in untouched crates (work-repos 19, facade 11); inventory
defects D-01, D-03, D-08; 61 sweep findings (bot/project/UX) partially fixed by recent
commits; release verdict remains NOT READY (no runtime receipts, no populated
upgrade/restore drill, packaging unverified).

---

## 6. Priority order

1. **Measure a baseline** (build, one agent turn, API p99, memory, DB latency). Nothing is
   provably an optimization without it; the repo's own rule is profile-first.
2. **Verify the P0 fixes** - integrated workspace gates + live gateway scenarios. This is
   the actual release blocker.
3. **Finish PA-10 multimodal/computer gating** - the only path to a genuinely lean binary.
4. **Low-risk wins:** backend query batching, bounded SDK request buffering, and measured
   HNSW tuning. Keep frontend changes out of this backend/storage work.
5. **Re-measure and ratchet:** record results in `PHOENIX_PERFORMANCE_BASELINE.md` and fail
   CI on >10% p99 regression.

---

## 7. Measurement commands (to fill, not claims)

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
Measure-Command { cargo build --release --locked -p phoenix-cli --bin phoenix -j 1 }
Get-Item C:\phx-t\release\phoenix.exe | Select-Object Length
cargo check -p phoenix-cli --no-default-features -j 1
```

Record: date, revision (+ local diff digest), command, exit code, wall time, peak RAM,
binary bytes. Frontend: `bun run build` time and dist size; Lighthouse on the built app.
Database: `EXPLAIN` rows from the regression tests plus a load test against the isolated
store (`powershell/tests/Run-IsolatedDbTests.ps1`).

---

## 8. Disk footprint and safe build-cache handling - MEASURED 2026-12-18

### Snapshot

Measured read-only on branch `main`, HEAD `47a781dff9d43a9c632ea4d0aac6d6d27e55e258`.
The measurement run counted 155 changed/untracked paths. A later session check on the same
revision counted 166; the ownership of the additional paths was not established. Preserve all
working-tree changes and stage only files authored by the optimization work.

| Location | Size | Evidence |
|---|---:|---|
| C: used / free | 404.2 / 69.6 GiB | `Get-PSDrive C` |
| `C:\phx-t` | 93.78 GiB | 146,648 files |
| `C:\phx-t\debug` | 92.79 GiB | 138,022 files |
| `C:\phx-t\debug\deps` | 90.51 GiB | 48,876 files |
| Linux target output | 0.94 GiB | `C:\phx-t\x86_64-unknown-linux-gnu` |
| Cargo registry + Git checkouts | 3.99 GiB | `%USERPROFILE%\.cargo` |
| Rust toolchains | 5.54 GiB | `%USERPROFILE%\.rustup` |
| Frontend `node_modules` | 0.16 GiB | `frontend\node_modules` |

The 90.51 GiB `debug\deps` contains 41.75 GiB of `.rlib`, 30.32 GiB of `.rmeta`,
9.98 GiB of `.pdb`, and 8.09 GiB of `.exe` artifacts. The root workspace has 168
packages (`cargo metadata --no-deps`). There is no repository-local `target` folder.
The `debug\incremental` directory had no files at measurement time, so it did not
explain the existing footprint snapshot. The later local `.cargo/config.toml`
override applies only to this checkout; other checkouts sharing `C:\phx-t` still
use the tracked manifest's `incremental = true`, and a rustc command from one of
them included `-C incremental=C:\phx-t\debug\incremental`. Put the disk policy in
the tracked manifest and verify compiler flags in a subsequent build. This is
preventive and does not explain or reclaim the existing 93 GiB by itself. The
Phoenix sccache wrapper remains the measured repeat-build reuse path.

Current `debug\deps` files grouped by last-write date: Dec 18 = 46.43 GiB / 23,498
files; Dec 17 = 14.37 GiB / 5,763; Dec 16 = 24.57 GiB / 13,132; Dec 15 = 5.18
GiB / 6,523. This is the size of files currently carrying each timestamp, not the
net disk growth for that day: overwritten files, removals, and older snapshots are
not represented. Still, the volume and repeated test executable/PDB variants point
to substantial compile-output churn.

The user-wide Cargo config directs builds to `C:\phx-t`; the checkout also contains
separate Rust workspaces (`rust-frontend`, `rust-ui-showcase`, and `frontend\src-tauri`).
Any workspace without a nearer Cargo config may contribute artifacts there. Artifact
ownership by workspace/profile/feature set has not yet been mapped, so do not change
the target routing based on the size snapshot alone.

The local SurrealDB process uses a persistent SurrealKV store, but its resolved store
directory is below 0.01 GiB in this snapshot. No database query or write was made.
`C:\sccache` is empty at the time of inspection; verify the actual build-session
wrapper/cache before counting on its recorded warm-build benefit. One snapshot does
not establish the daily growth rate; collect repeat measurements before claiming a
rate or attributing it to one build command.

### Diagnosis and safe actions

1. **Main disk consumer confirmed:** Cargo's `debug` artifacts, especially `.rlib`
   and `.rmeta` variants. Feature removal is unnecessary to reclaim generated files.
2. **Build cache is live:** repeated process checks found 13-14 cargo.exe
   processes (8-9 test, 4-6 check) and one rustc.exe; the observed rustc was
   writing phoenix_storage_misc_repos under C:\phx-t\debug\deps. Some Cargo
   processes may be queued. Serialize builds as required by AGENTS.md; do not
   clean or relocate this target while any Cargo/rustc process is active.
3. **Immediate reclaim after builds finish:** first run
   `cargo clean --profile dev --dry-run` from the Phoenix root and review its scope.
   If the listed debug artifacts are disposable, run the same command without
   `--dry-run`. It removes compiled dev/test outputs, not source features, and will
   require a cold rebuild. Because the target directory is user-wide and shared,
   this can also remove debug artifacts produced by other workspaces. The default
   `cargo clean` removes the entire target directory; see the
   [Cargo clean reference](https://doc.rust-lang.org/cargo/commands/cargo-clean.html).
4. **Prevent unmeasured churn:** put the desired `debug = 0` and
   `incremental = false` settings in the tracked root manifest so every worktree
   uses them, remove the redundant local profile tables, verify the resulting
   rustc flags, and compare a cold check plus a repeat check. Turning incremental
   off reduces that cache layer but can increase recompilation after edits when
   sccache is unavailable. Use focused crate checks during iteration and the
   required full feature matrix at integration gates. Track `C:\phx-t` size daily
   for at least three days, including profile,
   command, target, exit code, and before/after size. Then separate independently
   cleaned workspace targets only if measurements show cross-workspace artifact
   buildup outweighs the duplicated dependency cache.
5. **Safe cleanup entry point added:** `powershell/build/clean-dev-artifacts.ps1`
   resolves the effective target with Cargo metadata, previews `cargo clean`
   for `dev` (default) or `fast`, checks for active Cargo/rustc and executables
   in the selected profile, and requires `-Apply` plus acknowledgement for an
   external/shared target. A `dev` cleanup attempt stopped before Cargo cleanup
   because Phoenix PID 19412 was running from `C:\phx-t\debug`.
6. **Fast-profile disk reclaim (2026-12-19):** the guarded cleanup preview
   reported 7,574 files / 4.32 GiB in `C:\phx-t\fast`. Applying the same
   profile cleanup removed those generated fast-profile artifacts (exit code 0).
   The drive reported 46.44 GiB free before cleanup and 50.34 GiB afterward.
   The Phoenix debug server was left running. At the pre-cleanup snapshot,
   `C:\phx-t\debug` held 109.02 GiB / 155,840 files; it remains untouched pending
   the debug executable exiting naturally. These are point-in-time observations,
   not a daily growth series.

Only generated fast-profile build artifacts were removed. No source files,
features, database data, or toolchains were deleted. Storage query and build
verification results are recorded in `PHOENIX_PERFORMANCE_BASELINE.md`. The
workspace and CLI no-default `cargo check` gates passed on 2026-12-19. Strict
Clippy still stops at existing public facade argument-count findings; the
strict rustdoc rerun was interrupted before completion. Exact commands and
results are recorded in `PHOENIX_PERFORMANCE_BASELINE.md`.
