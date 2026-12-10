# Pending Duplication Removal Implementation Plan

> **Point-in-time document (2026-12-05).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove every remaining confirmed duplication by merging it into one canonical, reusable, plugin-format implementation, without deleting any feature, route, tool, model, provider, alias, profile or plugin capability.

**Architecture:** Four serially coordinated lanes work from one inventory (`docs/consolidation/DUPLICATION-REGISTER.md`): (1) the shared Cargo lane (`C:\phx-t`, `-j 1`, one command at a time), (2) the Node/script lane, (3) the frontend lane, and (4) the docs/audit lane. Every item follows the same merge unit: characterize with a fixture/test, introduce or reuse the canonical home, migrate callers behind a thin adapter, prove parity, then delete the old copy in its own commit. Nothing is deleted on filename similarity alone.

**Tech Stack:** Rust 1.99.1 workspace, Axum, SurrealDB 4.0.1 client over WebSocket (external server only), TypeScript/React frontend with Bun tooling, Node 24 `node:test`, PowerShell deployment scripts, GitHub Actions.

**Spec:**
- `docs/consolidation/DUPLICATION-REGISTER.md` (master inventory, DUP-01…DUP-41)
- `docs/consolidation/SAFEST-FULL-CLEANUP-PLAN.md` (safety rules and target architecture)
- `docs/consolidation/audits/{api-plugins,storage,frontend,build-config}-duplication.md`
- `docs/consolidation/{model-config-baseline,provider-parity,provider-shim-retirement,legacy-model-loader-callers,pricing-collision-proposal,operator-config-patch}.md`
- `docs/superpowers/plans/2026-12-05-observability-hardening.md`

## Global Constraints

- No feature deletion. Plugin IDs, route paths/methods, tool names, model/provider IDs,
  aliases, profile names and error codes stay stable or keep a tested compatibility alias.
- Everything remains reachable in plugin format: canonical behavior is registered through
  plugin manifests/services/tools/route namespaces, never bypassed by CLI/API wiring.
- Adapters before deletion; parity fixtures before movement; zero-dependents proof
  (`rg` + `cargo tree -i`) before any file/crate deletion.
- Operator config (`phoenix.toml`, `.env`, `%APPDATA%\phoenix\operator.toml`) is never
  edited by tooling; apply the cutover only from the reviewed patch proposal.
- Migrations are append-only. Project/table consolidation uses new migrations or the
  already staged 0026-0029 opt-in path; never edit applied files or `schema_version`.
- External SurrealDB only, isolated namespace/database for integration tests.
- One cargo command at a time: `CARGO_TARGET_DIR=C:\phx-t`, `CARGO_INCREMENTAL=0`, `-j 1`.
- Never weaken/delete a test to get green; record a ruling when evidence contradicts a premise.
- Keep the previous binary and a verified DB backup until final acceptance passes.

## Review Focus

1. **Billing drift** from cost/TLS/catalog changes: golden vectors must stay exact within 1e-9.
2. **Cross-owner leakage** from `scoped_to` clone-not-scope fields (storage S-03) during facade collapse.
3. **Split-brain project data** (legacy `project*` vs `phoenix_project*`) if readers are migrated asymmetrically.
4. **Startup crashes** from duplicate plugin registration (F09) or a removed alias route clients still call.
5. **Silent capability loss** in frontend views/DTOs if registries are merged without an inventory diff.

## Already completed — do not redo

- Baseline, generated JS+RS rules from one spec, unified model artifact command, deterministic artifacts.
- `E_LIMIT_INVALID` declared JS-only; zero = unknown-limit sentinel (commit `82acd894`).
- Provider parity inventory + fixtures (`383982e2`); shim Step 1 unused dep removed (`f772f27d`).
- Frontend debug log + opt-in panel (`f86eeec7`); API failure summaries (`a4b4d1db`).
- Dead frontend react-query layer removed (`f43101e0`); duplicate Dockerfile removed (`39405c86`).
- Observability schema/level docs (`5cbbe4c3`); pricing-collision and operator-patch proposals written.
- Runtime acceptance once: `/api/ready` 200, UI assets 200, agent prompt answered `phoenix-ok`.

## Wave 0 — Reconcile in-flight work before new deletions

### Task 0.1: Land or park every in-flight lane

**Files:**
- Existing uncommitted: `phoenix-cli/src/commands/config/models.rs` (R1.1 doctor fix + test)
- Existing uncommitted: consolidation executor files (config loader/model_authority, scheduler crates, terminal-ui schedule, provider parity test, registry)
- Existing uncommitted: `phoenix-observability/src/capture.rs` + `lib.rs`

- [ ] **Step 1:** Wait for the running targeted Cargo tests to finish; record exact results in the ledger.
- [ ] **Step 2:** `git status` per lane; commit each finished lane separately (doctor fix, scheduler work, capture harness) with its test evidence.
- [ ] **Step 3:** If a lane is red, fix forward or park it with a `blocked:` ledger line. Do not start deletions on top of a red lane.
- [ ] **Step 4:** Confirm one service, one supervisor, `/api/ready` 200.
- [ ] **Commit:** per lane, messages from the originating plans.

## Wave 1 — Model configuration completion

### Task 1.1: Parity corpus, Rust half

**Files:**
- Create: `config/spec/fixtures/model-config-parity/<case>/{models,providers,operator}.toml`, `expected.json`
- Modify: `crates/contracts/phoenix-model-config/src/validate.rs` (test module only)
- Test: `scripts/model-config-parity.test.mjs` (JS verdict writer)

**Interfaces:**
- Consumes: `ConfigIssue { code, path, message }`; JS `checkModelConfig(root)` issues.
- Produces: `parity_issues(case) -> Vec<(String, &'static str)>` sorted `(path, code)` compared to `expected.json`.

- [ ] **Step 1:** Write one fixture per dual-engine code plus boundaries (zero limit allowed; negative/missing limit `E_LIMIT_INVALID` JS; secret-looking id; duplicate alias; cap > canonical; unresolved default; two-URL provider; lowercase env name).
- [ ] **Step 2:** Run JS to generate `expected.json`; run Rust test and watch mismatches fail.
- [ ] **Step 3:** Fix the weaker engine or record a spec ruling; never delete a fixture to pass.
- [ ] **Step 4:** Run `cargo test -p phoenix-model-config -j 1` and the JS parity test.
- [ ] **Step 5:** Commit `test(model-config): pin Rust/JS validator parity`.

### Task 1.2: Catalogue data clean (zero-sentinel aware)

**Files:** Modify `config/models.toml`, `config/providers.toml` (only offending blocks)

- [ ] **Step 1:** Add/keep the shipped-authorities test asserting zero validator issues (zero limits allowed as unknown; negative/non-integer/missing rejected).
- [ ] **Step 2:** Run it and record every issue verbatim.
- [ ] **Step 3:** Fix data defects; for secret-looking public ids, narrow the pattern in the spec and add an accepted fixture — do not rename public ids. Correct the providers header count (232).
- [ ] **Step 4:** Re-run Rust + JS gates and `phoenix models list`.
- [ ] **Step 5:** Commit `fix(model-config): make the shipped authorities validate clean`.

### Task 1.3: Snapshot cache and one-time pointer repair

**Files:**
- Modify: `crates/kernel/phoenix-config/src/model_config/loader.rs`
- Modify: `crates/kernel/phoenix-config/src/model_authority.rs`
- Test: both crates' test modules

**Interfaces:**
- Produces: cache keyed by `SourceStamp { len, mtime_ms }` per source path; `ModelConfig` clone stays cheap (`Arc` catalog/operator).
- Produces: `resolve_legacy_pointer` cached per process; warning emitted once per distinct pointer.

- [ ] **Step 1:** Write failing tests: unchanged files return the cached snapshot (same `generation`/Arc identity); touched mtime reloads; repeated pointer repair warns once.
- [ ] **Step 2:** Run and watch them fail (no cache exists today).
- [ ] **Step 3:** Implement the metadata-keyed cache and the pointer cache. Keep last-good semantics on load error.
- [ ] **Step 4:** Re-run tests; measure startup/model-list latency before/after in the ledger.
- [ ] **Step 5:** Commit `perf(model-config): cache the authority snapshot and pointer repairs`.

### Task 1.4: Retire the legacy loader

**Files:**
- Modify: `crates/kernel/phoenix-config/src/{lib.rs,profile.rs,catalog_loader.rs}` (delete last)
- Modify: flag readers in `phoenix-core/cost.rs`, `phoenix-provider-contracts/canonical/registry.rs`, `phoenix-models/model_catalog/{transports,chain,bundled}.rs`, `phoenix-model-providers/providers/declarative.rs`

- [ ] **Step 1:** Loader parity test: legacy ids/providers/limits ⊆ authority loader output (set equality per fact class).
- [ ] **Step 2:** Run it; migrate any legacy-only fact into the authorities first.
- [ ] **Step 3:** Remove `V2=off` branches one file per commit; documented rollback window = previous binary.
- [ ] **Step 4:** Delete `catalog_loader.rs` and packaged blobs.
- [ ] **Step 5:** Gate: `rg "catalog_loader|PHOENIX_MODEL_CONFIG_V2" crates` empty; `cargo check -p phoenix-cli -j 1`.
- [ ] **Step 6:** Commit `refactor(model-config): retire the legacy loader`.

## Wave 2 — Provider stack merge

### Task 2.1: Move the transportable imports

**Files:**
- Modify: `crates/plugins/models/phoenix-models/src/registry.rs:6`
- Modify: `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:238,240`
- Modify: `crates/plugins/models/phoenix-models/Cargo.toml`

- [ ] **Step 1:** Parity tests from `provider-parity.md` S1/S2/S5/S6 exist and pass on current code.
- [ ] **Step 2:** Switch cost import to `phoenix_provider_contracts::cost`; generated catalog to `phoenix_ai_types::models_generated`.
- [ ] **Step 3:** `cargo test -p phoenix-models -j 1 provider_parity` (when lock free).
- [ ] **Step 4:** Commit `refactor(providers): import cost and generated catalog from canonical homes`.

### Task 2.2: TLS semantics decision, then migrate fetch

**Files:**
- Modify: `crates/plugins/models/phoenix-models/src/model_catalog/fetch.rs:70`
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/api_client.rs` (visibility only if decided)
- Test: loopback fetch fixtures in `catalog-fetch-cases.json`

- [ ] **Step 1:** Record the decision (roots, custom CA, timeouts, redirect policy) in `provider-parity.md` D1.
- [ ] **Step 2:** Interim exact transport to `phoenix_ai_utils::utils_inner::tls` if the final builder is not ready.
- [ ] **Step 3:** Loopback tests: fresh+ETag, 304, redirect refused (request_count=1), 500, oversized.
- [ ] **Step 4:** Commit `refactor(providers): use the decided TLS builder for catalog fetch`.

### Task 2.3: Payload builders and shim retirement Steps 2-12

**Files:** follow `docs/consolidation/provider-shim-retirement.md` exactly.

- [ ] **Step 1:** Tier-2 wiremock payload parity per provider before porting builders.
- [ ] **Step 2:** Port `close_websocket_sessions` or record the formal drop decision.
- [ ] **Step 3:** Remove one shim group per commit with `cargo check -p <crate> -j 1` after each.
- [ ] **Step 4:** Delete `phoenix-agent-ai` and `phoenix-ai-providers` crates only when
  `cargo tree -i` shows no external dependents and parity tests pass.
- [ ] **Step 5:** Sweep OWNERS.toml, arch-test baselines and `Cargo.lock` in the deletion commit.

## Wave 3 — Scheduling merge

### Task 3.1: Golden cron table, then delegate both parsers

**Files:**
- Modify: `crates/plugins/scheduling/phoenix-scheduler/src/schedule.rs`
- Modify: `crates/plugins/desktop/phoenix-agent-terminal-ui/src/heartbeats_picker/schedule.rs`
- Test: `phoenix-scheduler-cron` test module + both callers' tests

- [ ] **Step 1:** Table-driven next-fire cases (UTC, Asia/Kolkata, America/New_York DST, Feb 29, DOW 0/7, invalid).
- [ ] **Step 2:** Delegate `CronExpr`/picker parsing to `CronSchedule` behind unchanged public APIs.
- [ ] **Step 3:** Delete local `parse_cron_field` copies only after equivalence is green.
- [ ] **Step 4:** Commit `refactor(scheduling): delegate all cron parsing to CronSchedule`.

### Task 3.2: One dispatch policy for every loop

**Files:**
- Create/complete: `crates/plugins/scheduling/phoenix-scheduler/src/dispatch_policy.rs`
- Modify: scheduler, superagent cron source, orchestrator scheduler/control-plane, proactive, API cron endpoints (one commit per call site)

- [ ] **Step 1:** Pure `decide(last_run, now, next_due, catch_up_allowed, grace) -> DispatchDecision` tests (inside/outside grace, catch-up, disabled).
- [ ] **Step 2:** Migrate loops one by one, preserving intervals and error handling.
- [ ] **Step 3:** Commit per call site: `refactor(scheduling): use the shared dispatch policy in <site>`.

## Wave 4 — Tasks, cards and orchestrator

### Task 4.1: One card write boundary

**Files:**
- Modify: `crates/plugins/work/phoenix-company-workspace/src/lib.rs`
- Test: workspace + kanban test modules (isolated namespace)

- [ ] **Step 1:** Test that workspace card writes land only in kanban storage (one row, one board id).
- [ ] **Step 2:** Route all workspace card mutations through `KanbanService`/repository; keep workspace public APIs.
- [ ] **Step 3:** Commit `refactor(kanban): route workspace cards through the kanban repository`.

### Task 4.2: One execution contract, two adapters

**Files:**
- Create: `crates/plugins/delegation/phoenix-orchestrator/src/execution_contract.rs`
- Modify: `lib.rs`, `execution_hooks.rs`, `claim_service.rs`, `acceptance.rs`

- [ ] **Step 1:** Characterization tests for Canonical and LegacyDirect transitions (lease expiry, cancel, retry, acceptance).
- [ ] **Step 2:** Introduce `ClaimedTaskExecution` trait + both adapters; call sites select by config as today.
- [ ] **Step 3:** Remove raw branching on the legacy function outside the adapter.
- [ ] **Step 4:** Commit `refactor(orchestrator): one execution contract with two adapters`.

## Wave 5 — Storage merge

### Task 5.1: Collapse the dual facade surface

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-facade/src/{lib.rs,runtime.rs,compat/store/*}`
- Modify: `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs`

- [ ] **Step 1:** Inventory inherent-vs-trait duplicates (445 overlapping names) and `scoped_to` clone fields.
- [ ] **Step 2:** Make compat `Repositories` an alias of `SurrealRepositories`; fix `scoped_to` to scope or explicitly document each clone.
- [ ] **Step 3:** Delete inherent duplicates caller-by-caller; reduce surrealdb crate to facade re-exports + own constants (fix stale `ENGINE_VERSION`).
- [ ] **Step 4:** Commit per surface: `refactor(storage): one facade surface over SurrealRepositories`.

### Task 5.2: Live stubs implemented or deleted; dead stubs deleted

**Files:** per `storage-duplication.md` §5 lists (S-06 live 31, S-07 dead 104, S-08 `NoDelegationRepository`)

- [ ] **Step 1:** For each live stub, add a caller-level failing test, then implement on the owning repository (new migration only if a table is truly needed).
- [ ] **Step 2:** Delete dead inherent stubs and the stub delegation impl; keep trait surfaces.
- [ ] **Step 3:** Commit per cluster: `fix(storage): implement <area> facade stubs` / `chore(storage): remove dead facade stubs`.

### Task 5.3: One writer for `task`; project split-brain resolved safely

**Files:**
- Modify: core-repos `core.rs`/`task_dispatch.rs`/`swarm_repository.rs`, work-repos `task_repository.rs`, evolution-repos `proactive_repository.rs`
- Modify only via new/staged migrations: `config/migrations/0026-0029` path + post-101 cleanup migration if needed

- [ ] **Step 1:** Tests: single-writer assertion for task transitions; project recall vs repository visibility test.
- [ ] **Step 2:** Delegate swarm/proactive/dispatch task queries to core store methods; delete copied triples.
- [ ] **Step 3:** Rehearse staged project unification on an isolated namespace with attestation flags; then production opt-in.
- [ ] **Step 4:** Delete dead typed project records in core-repos after caller scan.
- [ ] **Step 5:** Commits: `refactor(storage): one writer for the task table`, `fix(storage): unify project tables via staged migration`.

## Wave 6 — API and plugins merge

### Task 6.1: Kernel helpers and channel crypto

**Files:**
- Modify: `crates/hosts/phoenix-api/src/lib.rs` (delete local goal helpers)
- Modify: `crates/hosts/phoenix-api-execution/src/parity_compat.rs`, `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- Modify: `crates/platform/security/phoenix-security/src/credentials.rs` (encrypt beside decrypt)

- [ ] **Step 1:** Parity tests: goal plan JSON byte-equality; encrypt→decrypt round-trip incl. AAD cases.
- [ ] **Step 2:** Delegate both callers to kernel/security homes; keep re-exports.
- [ ] **Step 3:** Commit `refactor(api): use kernel goal helpers and canonical channel crypto`.

### Task 6.2: Registration guard, dead routers, ledger regeneration

**Files:**
- Modify: `crates/hosts/phoenix-host-composition/src/lib.rs` (guard all extra branches)
- Delete: dead router constructors from audit F05 after caller scans
- Regenerate: `config/qa/{endpoint-manifest,plugin-reachability,plugin-format-ledger,mirror-manifest}.json`, `docs/STATUS.md`

- [ ] **Step 1:** Test: supplying an already-builtin plugin warns instead of failing startup.
- [ ] **Step 2:** Guard branches; delete dead constructors; migrate unique `tests/cfg` tests into crates, then delete mirrors.
- [ ] **Step 3:** Regenerate ledgers from source; verify endpoint/plugin counts do not shrink unexplained.
- [ ] **Step 4:** Commits: `fix(plugins): guard duplicate registration`, `chore(api): remove dead router constructors`, `docs(qa): regenerate endpoint and plugin ledgers`.

Keep alias paths and the gateway 307 shim (F10/F11). Do not act on class-4 false positives.

## Wave 7 — Frontend merge

### Task 7.1: One view registry

**Files:**
- Modify: `frontend/src/lib/workspace-view.ts`, `frontend/src/components/NavTabs.tsx`, `frontend/src/components/ChatView.tsx`

- [ ] **Step 1:** Test: every view id appears exactly once across registry/tabs/imports/render.
- [ ] **Step 2:** Derive tabs and ChatView loaders/rendering from the single registry with metadata.
- [ ] **Step 3:** Commit `refactor(ui): derive view wiring from one registry`.

### Task 7.2: Shared helpers, DTOs, panels and hooks

**Files:**
- Modify: `frontend/src/lib/{http,api-envelope,time}.ts`; create `lib/format.ts`
- Modify: cloned helper files (`completion`, `harness-lab`, `mods`, `sentinel`, `side-effects`), popover menus, agent-ui blocks, vitals/company panels
- Test: existing unit suites per area

- [ ] **Step 1:** Add `failureText`, clamp/assert helpers, envelope readers, formatters and `useFloatingMenu`/`useAsyncData` with tests first.
- [ ] **Step 2:** Migrate callers area-by-area (helpers → menus → panels → DTO namespaces); delete locals after green suites.
- [ ] **Step 3:** Commits per area: `refactor(ui): share <helper> from lib/http`, etc.

### Task 7.3: Test-loader consolidation

**Files:**
- Modify: `frontend/tests/support/test-modules.mjs` (canonical loader)
- Modify: 133 test files that re-implement it (mechanical, in batches)

- [ ] **Step 1:** Loader equivalence test on a sample of suites.
- [ ] **Step 2:** Migrate in batches, running each batch's tests.
- [ ] **Step 3:** Commit `test(ui): use the shared module loader`.

## Wave 8 — Build/config/scripts merge

### Task 8.1: Single-source versions, endpoints and target dir

**Files:**
- Modify: `scripts/package-production.mjs`, `scripts/{deploy-production,dev-web,smoke-service,auth_smoke,verify-botmode-kanban}.ps1`, `setup.sh`, `.cargo-env.sh` (delete or align)
- Modify: `.github/workflows/*.yml` (read pins from `config/versions.json`; composite actions)
- Modify: `frontend/src-tauri/src/lib.rs` (read endpoint host), fallback literals in `ports.rs`/`endpoints.ts` (drift test all keys)

- [ ] **Step 1:** Failing drift tests: every pin copy equals `versions.json`; every endpoint fallback equals `endpoints.json`; packaging respects `CARGO_TARGET_DIR`.
- [ ] **Step 2:** Generate/consume from the single sources; extract composite actions.
- [ ] **Step 3:** Commits: `fix(build): honour the configured Cargo target dir`, `fix(ci): single-source tool versions`, `fix(tauri): read the endpoint host from config`.

### Task 8.2: Shared script libraries

**Files:**
- Modify: `scripts/lib/qa-source-scan.ps1`, `scripts/lib/fs-walk.mjs`, `scripts/lib/digest.mjs`, `scripts/config.ps1`
- Modify: QA gates, inventory generators, health-wait loops, job-count/sccache helpers, repo-slug bootstrap

- [ ] **Step 1:** Add the missing shared helpers (`Get-RelativePath` guarded, `Resolve-Artifact`, `Get-PropertyValue`, `Wait-PhoenixHealth`, one `Get-SafeJobCount`, one sccache policy, one Surreal resolver, one repo-slug helper).
- [ ] **Step 2:** Migrate callers; delete locals; retire orphan generators only after consumer scans.
- [ ] **Step 3:** Commits per library: `refactor(scripts): share <helper> from lib/`.

### Task 8.3: Cargo membership and empty crates

**Files:**
- Modify: `Cargo.toml` (members/default-members/workspace-deps comments)
- Delete after proof: `crates/plugins/tools/phoenix-python` + its dep edge and baselines
- Modify: `crates/kernel/phoenix-arch-tests/unwired-crates.toml` + generated baseline

- [ ] **Step 1:** Manifest-graph report: every crate classified member / default / transitive / excluded / unwired.
- [ ] **Step 2:** Document intent in `Cargo.toml`; complete the unwired list from the graph.
- [ ] **Step 3:** Remove `phoenix-python` in one gated commit (`cargo check -p phoenix-tools -j 1`).

## Wave 9 — Observability completion

### Task 9.1: Correlation spine and lifecycle spans

**Files:**
- Create/complete: `crates/kernel/phoenix-core/src/correlation.rs`, `phoenix-observability/src/capture.rs`
- Modify: API middleware, `serve.rs` startup phases, surreal-engine migration/DB events, supervisor decisions, model/tool/plugin spans

- [ ] **Step 1:** Capture-harness tests green (`cargo test -p phoenix-observability -j 1 capture`).
- [ ] **Step 2:** Header/span/envelope request-id equality test; startup outcome/duration fields; migration apply events; slow-query redaction test; plugin failure naming test.
- [ ] **Step 3:** Capture SurrealDB server output in the store task generator; re-register the task.
- [ ] **Step 4:** Commits per subsystem: `feat(api): propagate correlation ids`, `feat(db): log slow queries`, `feat(serve): startup phases report outcome`, etc.

### Task 9.2: Diagnose bundle, budgets and warning hygiene

**Files:**
- Create: `crates/hosts/phoenix-cli/src/ops/diagnose.rs`; modify `cli.rs`, `doctor.rs`
- Modify: embedder fallback message (state the configured local embedder once)

- [ ] **Step 1:** Bundle exclusion test (no `.env`/`phoenix.toml`/`operator.toml`/DB dump).
- [ ] **Step 2:** Log-volume budget + canary-secret tests for one startup and one model call.
- [ ] **Step 3:** Commit `feat(cli): add a redacted diagnostic bundle`.

## Wave 10 — Final cleanup and acceptance

### Task 10.1: Operator-approved leftovers

- [ ] Apply `operator-config-patch.md` only after Gates 1.1-1.4 pass and the operator approves.
- [ ] Resolve pricing collisions per `pricing-collision-proposal.md` sign-off; add exact-match tests.
- [ ] Remove rollback `.previous.exe` copies only after acceptance passes.
- [ ] Regenerate `node_modules` with Bun if stale; verify `frontend/dist` is the single deployed source (or both hashes match after atomic deploy).

### Task 10.2: Full gates

- [ ] `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check --workspace -j 1`
- [ ] Targeted Rust tests for every touched crate; full workspace test if memory allows (record exactly what ran).
- [ ] `bun --cwd frontend run verify` (or direct node suites + typecheck with results recorded)
- [ ] `node scripts/model-config.mjs check` + `node scripts/check-model-config.mjs`
- [ ] Capability retention diff against Wave 0 inventories: no unexplained shrink.
- [ ] Runtime acceptance: one cold start, one service restart; `/api/live`, `/api/ready`, `/api/health`, UI HTML/JS/CSS, one real agent prompt; logs scanned for panic/drift/bind/readiness errors.

### Task 10.3: Close the register

- [ ] Update `DUPLICATION-REGISTER.md`: every row `resolved` with commit evidence or `blocked:` with reason.
- [ ] Regenerate `docs/STATUS.md`; update `PHOENIX_BOTTLENECKS.md` with measured startup/build numbers.
- [ ] Final commit: `docs(consolidation): close the duplication register`.

## Execution lanes

| Lane | Owns | Cargo? |
|---|---|---|
| Cargo lane (serial) | Waves 1-6, 9 Rust tasks | Yes — one command at a time |
| Node/script lane | Wave 8, parity corpus JS half | No |
| Frontend lane | Wave 7 | No (node/bun only) |
| Docs lane | Inventories, register, proposals | No |

Lanes merge only through committed, green changes. A lane never edits another lane's files in the same wave.

## Definition of done

- Register has no `active`/`in progress` rows except ledgered blockers with owners.
- Every deletion commit cites parity + zero-dependents evidence.
- Capability inventories do not shrink.
- Runtime acceptance passes after the final binary is installed in both homes with one hash.
