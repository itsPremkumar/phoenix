# Deep Startup Speed Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cut warm Phoenix startup from a 7.3 s median (and ~9.8 s cold) to <= 5 s, and cut UI load from the 18.6 MB / 132-fetch baseline, without changing behavior.

**Architecture:** Measure each phase with the existing bench harness, attack the biggest cost first (the synchronous 3.4 s model-catalog load before the listener binds), then the supervisor's duplicate store open, then plugin/router composition. The frontend pass traces the eager module graph and the initial fetch volume, demotes what is not needed for first paint, and verifies with the existing suites.

**Tech Stack:** Rust (phoenix-cli, phoenix-supervisor, phoenix-config, phoenix-plugins, phoenix-surreal-engine), PowerShell bench tooling, React/Vite frontend, external SurrealDB 4.1.0.

**Spec:** docs/superpowers/specs/2026-12-21-startup-performance-design.md

## Global Constraints

- External SurrealDB only; never embedded storage.
- Strict Rust gates with `CARGO_TARGET_DIR=C:\phx-t`, one Cargo command at a time, `-j 1`; no new `#[allow]`/`#[expect]`, no `unsafe`, no weakened tests.
- `phoenix.toml`, `.env`, `operator.toml` are operator-owned.
- No commits (AGENTS.md); changes stay in the worktree.
- DB-backed tests through `powershell/tests/Run-IsolatedDbTests.ps1`; the production store is never a test host.
- Every optimization needs before/after numbers from the same harness and profile; no change is kept on intuition alone.
- Behavior-preserving: no startup feature may be removed to gain time without an explicit ruling.

## Review Focus

- Bench or test pointing at the production store (guarded in the harness; re-check every new script).
- Overlapping the catalog load must not change ordering: the runtime provider overlay must be registered before anything that reads it.
- Lazy supervisor store open must not lose crash-loop/escalation recovery behavior.
- Parallel plugin activation must not change observable plugin ordering or dependency assumptions.
- Frontend lazy-loading must not break deep links, auth gating, or the e2e flows.

---

## Part 1 - Backend startup

### Task B1: Attribute the model-catalog load

**Files:**
- Modify: `crates/kernel/phoenix-config/src/model_config/loader.rs` (`load_from` ~281-345)

**Interfaces:**
- Produces: `tracing::debug!` timings `read_ms`, `parse_ms`, `validate_ms`, `resolve_ms` inside `load_from`; they are read from the bench log, not asserted in tests.

- [ ] **Step 1: Add the timings** around the read, the three `toml::from_str` calls, `validate_all`, and `ResolvedCatalog::try_from` (one `Instant` each, emit one debug event with all fields).
- [ ] **Step 2: Build the debug binary** (`cargo build -p phoenix-cli --bin phoenix -j 1`) and run the bench once: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/perf/startup-bench.ps1 -Runs 1`.
- [ ] **Step 3: Record the split** in `.tmp/catalog-profile.json` (`{ read_ms, parse_ms, validate_ms, resolve_ms }`) and pick the next step: parse -> Task B2, validate/resolve -> Task B3, all small -> Task B4 only.

### Task B2: Speed up the catalog parse (only if B1 says parse dominates)

**Files:**
- Modify: `crates/kernel/phoenix-config/src/model_config/loader.rs`
- Test: existing loader tests

**Interfaces:**
- Consumes: B1's split.
- Produces: same `ModelConfig` API, faster internals.

- [ ] **Step 1: Write a benchmark test** (`#[test]` with `Instant`, or an existing bench harness if one exists) that loads the real `config/models.toml` bytes from the repo and prints the parse time; assert only that it parses (no flaky timing assertion).
- [ ] **Step 2: Try the measured options in order**: (a) parse `models.toml` on a dedicated thread while providers/operator parse; (b) if the `toml` crate is the cost, compare against an equivalent `serde` + `toml_edit`-free reader or a pre-sized representation before adding any dependency - a new dependency needs a written justification.
- [ ] **Step 3: Keep only what the numbers prove**: re-run the bench 3x and keep the change only if the median drops by >= 300 ms.

### Task B3: Speed up validate/resolve (only if B1 says they dominate)

**Files:**
- Modify: `crates/kernel/phoenix-config/src/model_config/` (the validator and resolver owning the hot loop)
- Test: existing unit tests in those modules

- [ ] **Step 1: Profile** with the timing split narrowed to the hot loop (count iterations per second in a test) and name the actual cost (repeated lookups, allocations, O(n^2)).
- [ ] **Step 2: Fix the algorithm** at its cause (pre-sized maps, fewer allocations, single pass), never by dropping validation.
- [ ] **Step 3: Re-run** the loader tests and the bench 3x; keep only if the median drops by >= 300 ms.

### Task B4: Overlap the catalog load with repository boot

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs` (load at ~568-580, join at ~596-627)
- Test: existing serve startup tests (`startup phase logs can be asserted on without a subscriber dependency`, serve.rs ~5169)

**Interfaces:**
- Consumes: `setup::model_config_plugin::load_handle` and `set_runtime_overlay_source`.
- Produces: the model handle awaited inside the existing `tokio::join!` (or a 3-way join with the runtime config task) instead of before it; the overlay source registered before the first consumer that reads it (audit every consumer between the old and new positions and list them in the report).

- [ ] **Step 1: Audit the consumers** of the model handle between line 568 and the join: name each in the report and prove none reads it before the new registration point.
- [ ] **Step 2: Move the await** into the join; keep the same error propagation (a failed handle load keeps its current behavior).
- [ ] **Step 3: Add/extend a startup phase test** only if one can assert ordering without a subscriber dependency (the existing test helper decides).
- [ ] **Step 4: Verify**: `cargo test -p phoenix-cli startup -j 1` then the bench 3x; expected `process_to_config_ms` to drop by ~2-3 s and ready to be <= 5 s median.

### Task B5: Stop opening the full store in the supervisor before spawning the server

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/service.rs:133-177` (`supervisor_config`, the `open_store` call)
- Modify: `crates/hosts/phoenix-supervisor/src/supervisor.rs` (where `config.store` is consumed: ~310, 330, 353-362, 952, 1019, 1074, 1154) and `recovery.rs` (~125, 159, 211-290)

**Interfaces:**
- Consumes: `SupervisorConfig.store: Option<Arc<Store>>`.
- Produces: either a lazily-opened store (opened on the first recovery/escalation use) or a documented decision that the open is required; the `None` path must keep every recovery action's current fallback behavior.

- [ ] **Step 1: Measure** the open in the supervisor: time `phoenix service run` from process start to "the supervisor is running" with the store up (add a debug timing if none exists). Record it.
- [ ] **Step 2: Write a test** for the chosen design: e.g. a unit test that a `SupervisorConfig` with no store still constructs and that the recovery helper reports the documented "store unavailable" path instead of skipping silently.
- [ ] **Step 3: Implement** the lazy open (a factory or `OnceCell`-style field) or record the ruling that it must stay eager, with the measured cost.
- [ ] **Step 4: Verify**: `cargo test -p phoenix-supervisor -p phoenix-cli -j 1` and re-measure the supervisor start.

### Task B6: Profile plugin activation and router composition

**Files:**
- Modify: `crates/kernel/phoenix-plugins/src/lib.rs` (activation loop ~581-642) only if the profile proves it
- Modify: `crates/hosts/phoenix-api/src/lib.rs` (router phases ~374-927) only if the profile proves it

- [ ] **Step 1: Instrument** per-plugin activation duration (debug event) and read the bench log; list the top 5 plugins by activation time.
- [ ] **Step 2: Decide per plugin**: if the plugin contract declares no ordering dependency on its predecessors, move independent activations into a bounded parallel set; otherwise leave it serial and say why. Never reorder a plugin whose activation reads another's service.
- [ ] **Step 3: Verify** the plugin reachability/parity gates plus `cargo test -p phoenix-plugins -j 1`, and the bench 3x; keep only if the median drops by >= 300 ms.

### Task B7: Re-measure, gate and deploy the backend pass

- [ ] **Step 1: Bench 5 runs** and record the phase table (before: 7.3 s C2 median / 9.8 s cold).
- [ ] **Step 2: Run the strict gates** exactly as in Plan 1 Task 6 and report each exit code; pre-existing failures are reported with their evidence.
- [ ] **Step 3: C2 five restarts** through `phoenix service restart`; target median <= 5 s.
- [ ] **Step 4: Deploy** the gated release binary with backup and live health check (the Plan 1 procedure), and record the numbers in `PHOENIX_LIVE_TEST_RESULTS.md`.

## Part 2 - Frontend startup

### Task F1: Re-baseline C3 on the current gateway

**Files:** evidence only: `.tmp/frontend-baseline-2.json`

- [ ] **Step 1: Open `http://127.0.0.1:8181` in the in-app browser**, cold (ignore-cache reload) and warm, capturing navigation timing, FCP, resource count/bytes by initiator, JS chunks loaded and heap (the same fields as `.tmp/frontend-baseline.json`).
- [ ] **Step 2: Record both in `.tmp/frontend-baseline-2.json`.** Expected: the same shape as the first baseline; note any drift before optimizing.

### Task F2: Find why 23 chunks are eagerly preloaded

**Files:**
- Read: `frontend/dist/index.html`, the build manifest under `frontend/dist/.vite/` (or the rollup output), `frontend/src/main.tsx`, `frontend/src/App.tsx`, `frontend/src/components/BrowserSessionGate.tsx`

**Interfaces:**
- Produces: a table `chunk -> static importer chain` for each `<link rel="modulepreload">` in `index.html`.

- [ ] **Step 1: Build the table** from the manifest: for each preloaded chunk, name the static import path that pulls it into the entry graph (e.g. BrowserSessionGate -> api client -> kanban).
- [ ] **Step 2: Rank the chunks by decoded size** and pick the ones that are not needed for the sign-in/session-check first paint.

### Task F3: Demote non-critical imports to lazy

**Files:**
- Modify: `frontend/src/main.tsx` and/or `frontend/src/App.tsx` and/or `frontend/src/components/BrowserSessionGate.tsx` (whichever owns each ranked import)
- Test: existing frontend unit tests + Playwright e2e

- [ ] **Step 1: Write/extend a unit test** that the demoted view still renders behind its route (follow the existing lazy-route test pattern in the frontend tests).
- [ ] **Step 2: Convert one owner at a time** to `lazy(() => import(...))` with a Suspense fallback matching the existing `ChatShellFallback` style; keep error boundaries intact.
- [ ] **Step 3: Verify after each conversion**: `bun run verify` in `frontend/` and the affected Playwright flow.
- [ ] **Step 4: Re-measure** with F1's method; keep only conversions that reduce preloaded bytes.

### Task F4: Cut the initial API fetch volume

**Files:**
- The shell data providers: locate the eager queries fired on mount (start from the 132 network entries captured in F1 and their callers under `frontend/src/`)
- Test: existing unit tests for the affected hooks

**Interfaces:**
- Produces: a table `endpoint -> count -> bytes -> owner component/hook` for the 132 fetches.

- [ ] **Step 1: Build the table** from the browser network log, grouped by endpoint path.
- [ ] **Step 2: For the top 5 endpoints by bytes**, decide: not needed until a panel opens (defer), needed but unbounded (paginate/limit), or duplicate (dedupe).
- [ ] **Step 3: Implement one decision at a time** behind the existing query hooks, with a test that the data still arrives when the panel opens.
- [ ] **Step 4: Re-measure** the transferred bytes; target <= 50% of the 18.6 MB baseline.

### Task F5: Verify asset delivery from the gateway

**Files:**
- Locate the static/fallback serving in `crates/hosts/phoenix-api` (the frontend fallback attached at lib.rs ~850)

- [ ] **Step 1: Probe the headers** for `/assets/index-*.js` and `/index.html` (cache-control, content-encoding, etag) with `Invoke-WebRequest`.
- [ ] **Step 2: Fix only what is measurably missing** (e.g. immutable caching for hashed assets, precompressed variants if already generated), with a test.

### Task F6: Final frontend verification

- [ ] **Step 1: `bun run verify`** in `frontend/` (typecheck + unit + dist check) and report the exit code.
- [ ] **Step 2: Playwright e2e** against an isolated runtime; report the pass count.
- [ ] **Step 3: Re-measure C3** and record before/after in `.tmp/frontend-after.json` and `PHOENIX_LIVE_TEST_RESULTS.md`.

## Following work

Plan 1's Task 9 (store launcher self-repair, C1) is already in progress. The UI plan's numbers feed the performance baseline record; no plan claims a target it did not measure.
