# Remaining Consolidation and Cleanup Master Plan

> **Point-in-time document (2026-12-05).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish every open item from this session - deploy the runnable Phoenix, complete the model-configuration consolidation, collapse the remaining provider/scheduling/task duplication, and clean the workspace - with no feature deleted and every step gated by evidence.

**Architecture:** This is an umbrella plan. Two areas already have step-level plans that stay authoritative for their details:
- `docs/superpowers/plans/2026-12-05-model-config-consolidation.md`
- `docs/superpowers/plans/2026-12-05-duplication-consolidation.md`

Each item below names the outcome, the exact evidence that closes it, and where the step-level detail lives. Order is dependency order: nothing in R1+ can be verified until R0 gives a runnable binary and a ready server.

**Tech Stack:** Rust 1.99.1, Cargo (`C:\phx-t`, `-j 1`), Axum, SurrealDB 4.0.1 client over WebSocket (external server only), Node 24 `node:test`, Bun for the frontend, PowerShell on Windows.

**Spec:** `PHOENIX_BOTTLENECKS.md`, `docs/consolidation/model-config-baseline.md`, `docs/consolidation/legacy-model-loader-callers.md`.

## Global constraints

- No feature deletion: every model, provider, alias, profile, route, tool and plugin id survives.
- Operator config (`phoenix.toml`, `.env`, `operator.toml`) is read-only to tooling; changes are proposed as patches.
- External SurrealDB only; migrations append-only; never edit the migration ledger.
- Never weaken or delete a test to obtain green.
- One cargo command at a time, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1` for builds.
- One supervisor and one service registration per machine.

---

## Phase R0: Ship the runnable binary and prove the agent works

- [ ] **R0.1 Finish the build.** `cargo build -p phoenix-cli -j 1` (running). Gate: `C:\phx-t\debug\phoenix.exe` exists and is newer than every edited source file; otherwise rebuild.
- [ ] **R0.2 Install one artifact everywhere.** Copy the new binary over `C:\ProgramData\phoenix\bin\phoenix.exe` and `%APPDATA%\phoenix\bin\phoenix.exe` (keep one `.previous` rollback). Gate: all installed copies share one SHA-256.
- [ ] **R0.3 Start exactly one service.** `schtasks /Run /TN com.phoenix.agent` with the store task running. Gate: exactly one supervisor PID and one server PID.
- [ ] **R0.4 Readiness.** Gate: `/api/live` answers during startup, `/api/ready` returns 200, `/api/health` returns ok. If the supervisor restarts before ready, record the measured startup time (R0 evidence) and see R1.1.
- [ ] **R0.5 Real agent turn.** `phoenix exec "Reply with exactly: phoenix-ok"` (or the equivalent CLI/API prompt). Gate: a model-backed answer, and the run is persisted (visible in the DB/session history).
- [ ] **R0.6 UI assets.** Fetch `/`, the hashed JS and CSS. Gate: HTTP 200 with correct content types.

## Phase R1: Complete the model-configuration consolidation

Step-level detail: `docs/superpowers/plans/2026-12-05-model-config-consolidation.md`. Rust-side tasks, in order:

- [ ] **R1.1 Fix `config models doctor`.** `ModelFact.capabilities` in `crates/hosts/phoenix-cli/src/commands/config/models.rs` is `Vec<BTreeMap<String,String>>`; the authority has one `[models.capabilities]` table per model (8,874 tables, zero array-of-tables). Change the field to `BTreeMap<String,String>`, simplify `authority_configs`, add a deserialization test. Gate: `phoenix config models doctor` exits 0.
- [ ] **R1.2 Reconcile error codes.** Declare `E_LIMIT_INVALID` in the spec (or map it to a declared code) and make both engines agree. Gate: no emitted code is undeclared.
- [ ] **R1.3 Parity corpus, Rust half.** Fixtures under `config/spec/fixtures/model-config-parity/`, one per dual-engine code plus boundaries; JS writes `expected.json`, Rust asserts it. Gate: both suites green on the same corpus.
- [ ] **R1.4 Catalogue data clean.** Fix zero limits, secret-looking ids (narrow the pattern + accepted fixture when the id is a real public model), capability aliases, and the stale `providers.toml` count comment (232 is correct). Gate: `cargo test -p phoenix-model-config` and the JS gate both clean.
- [ ] **R1.5 Cache the authority snapshot.** `model_config::load()` re-parses 4.3 MB per `Config::load`; key a cache on `locator::SourceStamp` (`len`, `mtime_ms`) and return the cheap `ModelConfig` clone. Measure startup before/after. Gate: measured improvement with identical resolution.
- [ ] **R1.6 Retire the legacy loader.** Move the re-export consumers to `model_config`, delete the `PHOENIX_MODEL_CONFIG_V2=off` branches one per commit, then delete `catalog_loader.rs` and the packaged blobs. Gate: `rg "catalog_loader|PHOENIX_MODEL_CONFIG_V2" crates` finds nothing; loader parity test passed first.
- [ ] **R1.7 Resolve legacy pointers once.** Cache the repair in `model_authority.rs`; add the alias/default resolution test. Gate: one warning per pointer per process.
- [ ] **R1.8 Operator cutover proposal.** `docs/consolidation/operator-config-patch.md` with the exact `phoenix.toml` diff (remove inline `[[models]]`/`[[providers]]` and eval/judge pointers). Not applied by tooling.

## Phase R2: Provider stack consolidation

Detail: `docs/superpowers/plans/2026-12-05-duplication-consolidation.md` Phase 4.

- [ ] **R2.1 Fixture-pin both stacks** (requests per provider/operation) before moving anything.
- [ ] **R2.2 Move cost math** to `phoenix-provider-contracts::cost` with a re-export from the old path; switch `phoenix-models/src/registry.rs`.
- [ ] **R2.3 Move the TLS client builder** to `phoenix-utils`; point `model_catalog/fetch.rs` at it.
- [ ] **R2.4 One generated catalogue** served by the model-providers loader; `phoenix-models` stops importing `phoenix_agent_ai::models_generated`.
- [ ] **R2.5 Retire shims** one re-export per commit only while `cargo tree -i` shows zero dependents.

## Phase R3: Scheduling consolidation

Detail: `docs/superpowers/plans/2026-12-05-duplication-consolidation.md` Phase 2.

- [ ] **R3.1 Pin `CronSchedule` next-fire golden cases** (UTC, Asia/Kolkata, New York DST, Feb 29, day-of-week 7).
- [ ] **R3.2 Legacy `phoenix-scheduler` parser delegates** to `CronSchedule` behind the unchanged `Schedule` API.
- [ ] **R3.3 Heartbeat picker parser** delegates to `CronSchedule`.
- [ ] **R3.4 One dispatch policy** (`decide()`) used by every tick loop; catch-up/grace semantics pinned by tests.

## Phase R4: Task/card execution consolidation

Detail: `docs/superpowers/plans/2026-12-05-duplication-consolidation.md` Phase 3.

- [ ] **R4.1 One card write boundary** through the kanban repository (company-workspace keeps its public API).
- [ ] **R4.2 One `ClaimedTaskExecution` contract** with `Canonical` and `LegacyDirect` adapters; no raw branch on the legacy function remains.
- [ ] **R4.3 Lease/cancel/retry transition table** tested for both adapters against a fake ledger.

## Phase R5: Workspace and data cleanup

- [ ] **R5.1 Price-key collisions** (`moark/deepseek-v4-flash` vs `DeepSeek-V4-Flash`, `nano-gpt/.../kimi-k2-instruct` pair). Requires operator sign-off: case-insensitive pricing keys make different-priced models ambiguous. Propose the resolution in the report; do not change prices unilaterally.
- [ ] **R5.2 Stale artifacts after deploy.** Remove `%APPDATA%\phoenix\bin\phoenix.previous.exe` only after R0.2 verified, and keep the ProgramData `.previous` as rollback until the acceptance run passes.
- [ ] **R5.3 Bogus nested data dir.** `Users\PREM KUMAR\Videos\phoenix\phoenix.surrealdb` (stale LOCK, created by a Windows path parsed as relative). Archive to `%APPDATA%\phoenix\backups\` then remove; never touch `%APPDATA%\phoenix\surreal-data`.
- [ ] **R5.4 Stale worktree.** `wt/clippy-full` is clean (branch `chore/clippy-full`). `git worktree remove wt/clippy-full` only with operator confirmation; the branch survives.
- [ ] **R5.5 Object stores.** Delete `.npm-cache`/`.pnpm-store` leftovers (already done) and `frontend/node_modules` only after `bun install` regenerates it.
- [ ] **R5.6 Docs.** Update `docs/STATUS.md` (regenerate), `docs/ARCHITECTURE.md` toolchain lines, and link these plans from `PHOENIX_BOTTLENECKS.md`.

## Phase R6: Final gates

- [ ] **R6.1** `cargo check --workspace -j 1` (warm `C:\phx-t`).
- [ ] **R6.2** Targeted Rust tests: `cargo test -p phoenix-model-config -p phoenix-config -p phoenix-supervisor -p phoenix-scheduler -p phoenix-scheduler-cron -p phoenix-orchestrator -j 1`.
- [ ] **R6.3** Full workspace test if memory allows; otherwise record exactly which crates were not run.
- [ ] **R6.4** Frontend: `bun --cwd frontend run verify` (or the direct `node --test` suites if the bun shim misbehaves).
- [ ] **R6.5** Model gates: `node scripts/model-config.mjs check` + `node scripts/check-model-config.mjs`.
- [ ] **R6.6** Capability retention: regenerate `docs/STATUS.md`; plugin/endpoint counts must not decrease.
- [ ] **R6.7** Acceptance: R0.4-R0.6 repeated once after all changes, plus one service restart.

## Evidence rules for this plan

Every checkbox is closed only by its gate's real output in this session. A step that cannot run on this host (memory, missing tool, external credential) is recorded as `blocked: <reason>`, never checked. A red gate is a finding, never a reason to delete the test.
