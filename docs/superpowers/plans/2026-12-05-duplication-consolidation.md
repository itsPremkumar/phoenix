# Phoenix Duplication Consolidation Implementation Plan

> **Point-in-time document (2026-12-05).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove the four verified duplications (AI provider stack, task/card execution paths, scheduling logic, model-config validation) by converging each on one canonical implementation with adapters, so every existing feature and plugin surface stays reachable.

**Architecture:** Strangle-fig per area. First pin current behavior with golden/parity fixtures, then introduce the canonical contract, then migrate call sites behind compatibility adapters, then delete only provably empty shells. A phase ships only when a capability-retention check proves every route, tool and plugin id present before the phase is still present after it. Nothing is deleted to make a gate pass.

**Tech Stack:** Rust 1.99.1 / Cargo workspace (167 packages), Axum, SurrealDB 4.0.1 client over WebSocket (external server only), TypeScript/React frontend (Bun tooling), Node `node:test` suites, PowerShell deployment scripts on Windows.

**Spec:** `PHOENIX_BOTTLENECKS.md` (bottlenecks, remediation phases) and the verified duplication audit in this document's Phase 0 evidence table.

## Verified evidence (what this plan removes)

| # | Duplication | Verified evidence (2026-12-05) | Risk |
|---|---|---|---|
| 1 | AI provider implementations/types | `phoenix-ai-providers` and `phoenix-model-providers` both exist; `phoenix-models` imports `phoenix_agent_ai` in `registry.rs:6` (canonical_cost), `model_catalog/fetch.rs:70` (tls http client), `model_catalog/pinning.rs:106` (zero_model_cost), `model_catalog/transports.rs:238-240` (models_generated) | High |
| 2 | Task/card storage and execution | Kanban exposes `list/get/create/move/update/delete/sync_cards`; company-workspace exposes `create_card/move_card/assign_card/link_cards/cards_for_bot/sync_card_row`; orchestrator carries both `execute_verified_claim_inner` (canonical) and `execute_claimed_task` (legacy direct), selected by `ExecutionHooks::default()` vs `legacy_direct()` | High |
| 3 | Scheduling logic | `CronSchedule` shared by 7 call sites, but independent parsers remain in `phoenix-scheduler/src/schedule.rs:303` and `phoenix-agent-terminal-ui/.../heartbeats_picker/schedule.rs:9`; tick/dispatch loops spread over orchestrator (15 interval sites), superagent, scheduler, control-plane, proactive | High |
| 4 | Model-config validation | Rust `phoenix-model-config/src/validate.rs` + `rules_generated.rs` and JS `scripts/check-model-config.mjs` enforce the same rule family independently; rules generated from `config/spec/model-config-invariants.json` by `scripts/generate-model-rules.mjs` | High |

## Global Constraints

- **No feature deletion.** Every route, CLI command, tool, plugin id and user-visible behavior present before a phase must be present after it. Consolidation moves implementations; it never removes a capability.
- **Everything stays a plugin.** Canonical implementations must remain reachable through the existing plugin composition (`phoenix-plugins` manifests, `PluginApiRoutes`, host plugins). Do not collapse plugin boundaries into the CLI.
- **External SurrealDB only.** All storage work targets the WebSocket client; never add `kv-mem`, `kv-surrealkv`, `embedded-db` or `mem://` anywhere, including tests.
- **Migrations are append-only.** Never edit `schema_version` rows by hand and never modify an applied migration file. New behavior goes into a new migration file.
- **Operator configuration is read-only to tooling.** `phoenix.toml`, `.env` and `operator.toml` are never edited by this plan; propose patches separately.
- **Never weaken or delete a test.** If a test premise is stale, update it to the canonical behavior and say so in the commit message.
- **Build memory.** This host has ~6 GB RAM: build with `-j 1` and `CARGO_TARGET_DIR=C:\phx-t`. Do not run check, clippy and tests concurrently against separate target dirs.
- **One supervisor per machine.** Deployment work assumes a single `com.phoenix.agent` owner.

## Review Focus

Failure modes this plan's tests must pin, most likely first:

1. **Cost math divergence** (`phoenix_agent_ai::canonical_cost` vs `phoenix-provider-contracts::cost`): a rounding or cache-rate difference silently changes billing. Pin with golden rate vectors before moving any call site.
2. **Provider wire behavior**: the same canonical model id resolving to a different transport, auth header or streaming event shape after the move. Pin with recorded request/response fixtures.
3. **Task lease/cancel divergence**: legacy and canonical execution disagreeing on lease expiry, cancellation or retry accounting. Pin with a fake capability ledger and an explicit state-transition table.
4. **Cron timezone/DST/catch-up divergence**: two parsers disagreeing on the next fire instant, or a unified dispatcher changing catch-up/retry behavior. Pin with DST-boundary and missed-window cases.
5. **Model-config rule divergence**: an entry the Rust validator accepts and the JS gate rejects (or the reverse). Pin with a shared fixture corpus run through both.

---

## Phase 0: Baseline, fixtures and guardrails

### Task 0.1: Record the capability inventory

**Files:**
- Create: `docs/consolidation/capability-baseline.md`
- Test: `scripts/qa-plugin-reachability.ps1` (existing gate, run only)

**Interfaces:**
- Produces: the before/after checklist every phase's final step cites.

- [ ] **Step 1: Capture the baseline**
Run:
```powershell
node scripts/production-inventory.mjs
cargo metadata --no-deps --format-version 1 > .tmp/metadata-before.json
```
Expected: `docs/STATUS.md` regenerates; `endpoint_count`, `plugin_definitions`, `reachable_plugins` are recorded verbatim in `docs/consolidation/capability-baseline.md`.
- [ ] **Step 2: Capture the plugin/route list**
Run:
```powershell
& C:\ProgramData\phoenix\bin\phoenix.exe models list > .tmp/models-before.txt
```
Expected: file saved; do not commit `.tmp`.
- [ ] **Step 3: Commit**
```bash
git add docs/consolidation/capability-baseline.md
git commit -m "docs(consolidation): record the capability baseline"
```

### Task 0.2: Add the parity harness skeleton

**Files:**
- Create: `tests/parity/mod.rs` (workspace integration test crate if one exists, else `tests/parity.rs` at the repo root)
- Create: `tests/parity/fixtures/README.md`

**Interfaces:**
- Produces: `fn assert_same_outcome<T: PartialEq + std::fmt::Debug>(left: T, right: T, context: &str)` used by every later parity task.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_parity_harness_reports_a_difference() {
    let outcome = std::panic::catch_unwind(|| {
        assert_same_outcome("rust", "js", "model-config rule 1");
    });
    assert!(outcome.is_err());
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p <parity-crate> -j 1` (name the crate where the test lands).
Expected: FAIL - `assert_same_outcome` is not defined.
- [ ] **Step 3: Implement**
```rust
pub fn assert_same_outcome<T: PartialEq + std::fmt::Debug>(left: T, right: T, context: &str) {
    assert_eq!(left, right, "parity mismatch: {context}");
}
```
- [ ] **Step 4: Run it to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add tests/parity
git commit -m "test(parity): add a shared parity harness"
```

---

## Phase 1: Model-config validation (deterministic, lowest runtime risk)

### Task 1.1: Make the invariant spec the only rule source

**Files:**
- Modify: `config/spec/model-config-invariants.json` (add any rule the JS checker enforces that is not yet represented)
- Modify: `scripts/generate-model-rules.mjs`
- Test: `scripts/generate-model-rules.test.mjs` (create if absent)

**Interfaces:**
- Consumes: the JSON spec's existing rule tokens (`ENV_NAME_PATTERN`, `PROVIDER_ID_PATTERN`, `CAPABILITY_STATES`, `SECRET_PREFIXES`, ...).
- Produces: `rules_generated.rs` and a new `scripts/lib/model-rules.generated.mjs` exporting the same token names, both regenerated from one spec hash.

- [ ] **Step 1: Write the failing test**
```js
// the JS and Rust rule modules carry the same spec hash and token values
test("generated rules agree with the spec", () => {
  const rust = read("crates/contracts/phoenix-model-config/src/rules_generated.rs");
  const js = read("scripts/lib/model-rules.generated.mjs");
  const specHash = sha256Hex(read("config/spec/model-config-invariants.json"));
  assert.match(rust, new RegExp(specHash));
  assert.match(js, new RegExp(specHash));
});
```
- [ ] **Step 2: Run it to verify it fails**
Run: `bun run --cwd frontend test` is not the gate here; use `node --test scripts/generate-model-rules.test.mjs`.
Expected: FAIL - `scripts/lib/model-rules.generated.mjs` does not exist.
- [ ] **Step 3: Implement**
Extend `generate-model-rules.mjs` to emit both files from one parse, with the spec SHA-256 in each header. Update the Rust generator output path text so the header names both consumers.
- [ ] **Step 4: Run it to verify it passes**
Run: `node scripts/generate-model-rules.mjs --check && node --test scripts/generate-model-rules.test.mjs`.
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add config/spec/model-config-invariants.json scripts/generate-model-rules.mjs scripts/lib/model-rules.generated.mjs crates/contracts/phoenix-model-config/src/rules_generated.rs
git commit -m "refactor(model-config): generate Rust and JS rules from one spec"
```

### Task 1.2: Port the JS checker onto the generated rules

**Files:**
- Modify: `scripts/check-model-config.mjs`
- Test: `scripts/check-model-config.test.mjs`

**Interfaces:**
- Consumes: `scripts/lib/model-rules.generated.mjs` from Task 1.1.
- Produces: `checkModelConfig(root)` unchanged in shape `{ passed, failed, issues, warnings }`.

- [ ] **Step 1: Write the failing test**
```js
test("the JS checker no longer hardcodes a rule the spec owns", () => {
  const source = read("scripts/check-model-config.mjs");
  assert.doesNotMatch(source, /const LEAKED =/);
  assert.match(source, /SECRET_PREFIXES/);
});
```
- [ ] **Step 2: Run it to verify it fails**
Run: `node --test scripts/check-model-config.test.mjs`
Expected: FAIL - `LEAKED` is still hardcoded.
- [ ] **Step 3: Implement**
Replace every hardcoded pattern the spec owns with the generated token. Keep genuinely JS-only checks (TOML parse quirks, file discovery, operator file cross-checks) and list each one in a `// JS-only:` comment block so the split is auditable.
- [ ] **Step 4: Run it to verify it passes**
Run: `node --test scripts/check-model-config.test.mjs && node scripts/check-model-config.mjs`.
Expected: PASS with the same issue count as the baseline (recorded in Phase 0).
- [ ] **Step 5: Commit**
```bash
git add scripts/check-model-config.mjs scripts/check-model-config.test.mjs
git commit -m "refactor(model-config): drive the JS gate from the shared rule spec"
```

### Task 1.3: Parity corpus for the Rust and JS validators

**Files:**
- Create: `config/spec/fixtures/model-config-parity/` (one TOML snippet per case: accepted, rejected per code, boundary)
- Modify: `crates/contracts/phoenix-model-config/src/validate.rs` (test module only)
- Modify: `scripts/check-model-config.test.mjs`

**Interfaces:**
- Consumes: `ConfigIssue { code, path, message }` (Rust) and `issues[].code` (JS).
- Produces: `fn parity_issues() -> Vec<(String, &'static str)>` in the Rust test module, sorted `(path, code)`, matching the JS output for every fixture.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn every_fixture_gets_the_same_verdict_from_rust_and_js() {
    for case in load_fixtures() {
        let rust: Vec<_> = validate_case(&case).into_iter().map(|i| (i.path, i.code)).collect();
        let js: Vec<_> = read_expected(&case); // generated by the JS test into .tmp
        assert_same_outcome(rust, js, &case.name);
    }
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1`.
Expected: FAIL - fixtures do not exist.
- [ ] **Step 3: Implement**
Add fixtures covering at least: zero `context_window`, zero `max_output_tokens`, secret-looking `canonical_id`, secret-looking `upstream_name`, invalid capability alias state, duplicate alias, operator cap above canonical, foreign provider reference. The JS test writes its verdicts to `.tmp/model-config-parity.json`; the Rust test reads that file when present and skips with an explicit message when absent (CI runs JS first).
- [ ] **Step 4: Run both to verify they agree**
Run: `node --test scripts/check-model-config.test.mjs; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1`.
Expected: PASS; every fixture's `(path, code)` pairs are identical.
- [ ] **Step 5: Commit**
```bash
git add config/spec/fixtures/model-config-parity crates/contracts/phoenix-model-config scripts/check-model-config.test.mjs
git commit -m "test(model-config): pin Rust/JS validator parity on a shared corpus"
```

### Task 1.4: Correct the model catalogue data the validators flag

**Files:**
- Modify: `config/models.toml`
- Modify: `config/providers.toml`
- Test: Task 1.3 corpus

- [ ] **Step 1: Write the failing test**
The parity corpus case `zero-limits` must be rejected with `E_LIMIT_INVALID` (it already is); add a test asserting the *shipped* catalogue has zero issues:
```rust
#[test]
fn the_shipped_catalogue_validates_clean() {
    let issues = validate_all(&shipped_config()).unwrap_or_default();
    assert!(issues.is_empty(), "{issues:#?}");
}
```
- [ ] **Step 2: Run it and record every issue**
Run: `cargo test -p phoenix-model-config -j 1` (with the warm target dir).
Expected: FAIL listing the offending model indices.
- [ ] **Step 3: Implement**
Fix the real defects (missing limits, malformed aliases). Where a provider legitimately has no limit, give it the documented conservative fallback instead of zero. Do not silence a rule; do not edit `phoenix.toml`/`operator.toml`.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS, and `phoenix models list` still resolves `default-chat`.
- [ ] **Step 5: Commit**
```bash
git add config/models.toml config/providers.tomlf
git commit -m "fix(model-config): make the shipped catalogue pass both validators"
```

---

## Phase 2: Scheduling

### Task 2.1: Choose and pin the canonical cron engine

**Files:**
- Create: `docs/consolidation/scheduling-decision.md`
- Test: `crates/plugins/scheduling/phoenix-scheduler-cron/src/cron/mod.rs` (test module)

**Interfaces:**
- Produces: `CronSchedule` (in `phoenix-scheduler-cron`) as the only public cron type. It already supports time zones through `chrono_tz::Tz` and has a 5-year lookahead bound.

- [ ] **Step 1: Write the failing test**
Table-driven next-fire cases (UTC, Asia/Kolkata, America/New_York across a DST boundary, Feb 29, day-of-week 7) asserting exact instants from `CronSchedule::parse(...).next_after(...)`.
- [ ] **Step 2: Run it to verify the current behavior is captured**
Run: `cargo test -p phoenix-scheduler-cron -j 1`.
Expected: PASS (this pins today's behavior before any migration).
- [ ] **Step 3: Write the decision doc**
One page: canonical engine, time-zone source, catch-up policy owner, retry policy owner.
- [ ] **Step 4: Commit**
```bash
git add docs/consolidation/scheduling-decision.md crates/plugins/scheduling/phoenix-scheduler-cron
git commit -m "docs(scheduling): pin the canonical cron engine"
```

### Task 2.2: Migrate `phoenix-scheduler`'s parser behind a compatibility shim

**Files:**
- Modify: `crates/plugins/scheduling/phoenix-scheduler/src/schedule.rs` (keep `Schedule::{Every,Cron,Once}` and `next_after`; delegate cron to `CronSchedule`)
- Test: `crates/plugins/scheduling/phoenix-scheduler/src/schedule.rs` (test module)

**Interfaces:**
- Consumes: `phoenix_scheduler_cron::CronSchedule`.
- Produces: unchanged `Schedule` API and semantics for `Every`/`Once`.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_legacy_parser_agrees_with_the_canonical_engine() {
    for expr in ["*/5 * * * *", "0 9 * * 1-5", "30 2 * * 0"] {
        let legacy = CronExpr::parse(expr).unwrap();
        let canonical = CronSchedule::parse(expr, "UTC").unwrap();
        for anchor in anchors() {
            assert_same_outcome(legacy.next_after(anchor), canonical.next_after(anchor), expr);
        }
    }
}
```
- [ ] **Step 2: Run it to verify it fails or passes**
Run: `cargo test -p phoenix-scheduler -j 1`.
Expected: either FAIL (semantics differ - record every difference in the decision doc) or PASS (safe to delegate).
- [ ] **Step 3: Implement**
Replace `CronExpr`'s body with a wrapper around `CronSchedule`; keep the type name and `Schedule` enum so callers do not change. Remove `parse_cron_field` from this file only after the wrapper is green.
- [ ] **Step 4: Run to verify**
Run: `cargo test -p phoenix-scheduler -j 1`.
Expected: PASS, same next-fire instants as Step 1.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/scheduling/phoenix-scheduler
git commit -m "refactor(scheduler): delegate cron parsing to the canonical engine"
```

### Task 2.3: Migrate the terminal heartbeat picker

**Files:**
- Modify: `crates/plugins/desktop/phoenix-agent-terminal-ui/src/heartbeats_picker/schedule.rs`
- Test: same file

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_picker_uses_the_canonical_schedule() {
    assert_eq!(picker_next("*/15 * * * *", anchor()), CronSchedule::parse("*/15 * * * *", "UTC").unwrap().next_after(anchor()));
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `cargo test -p phoenix-agent-terminal-ui -j 1`.
Expected: FAIL - `picker_next` does not exist.
- [ ] **Step 3: Implement**
Delete the local `parse_cron_field`; build on `CronSchedule`. Keep the UI's field-editing helpers if they are presentation-only.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/desktop/phoenix-agent-terminal-ui
git commit -m "refactor(tui): use the canonical cron engine in the heartbeat picker"
```

### Task 2.4: One dispatch policy for every tick loop

**Files:**
- Create: `crates/plugins/scheduling/phoenix-scheduler/src/dispatch_policy.rs`
- Modify: `crates/plugins/learning/../phoenix-superagent/src/engine/cron_source.rs`, `crates/plugins/delegation/phoenix-orchestrator/src/scheduler.rs`, `crates/hosts/phoenix-api-integrations/src/cron.rs`, `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- Test: `crates/plugins/scheduling/phoenix-scheduler/src/dispatch_policy.rs`

**Interfaces:**
- Produces:
```rust
pub struct DispatchDecision { pub due: bool, pub catch_up: bool, pub reason: &'static str }
pub fn decide(last_run: Option<DateTime<Utc>>, now: DateTime<Utc>, next_due: DateTime<Utc>, catch_up_allowed: bool, grace: Duration) -> DispatchDecision;
```
- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_missed_one_shot_inside_the_grace_runs_late_and_outside_it_is_skipped() {
    let next = utc(2026, 12, 5, 9, 0, 0);
    assert!(decide(None, next + Duration::seconds(30), next, false, Duration::seconds(120)).due);
    assert!(!decide(None, next + Duration::seconds(3600), next, false, Duration::seconds(120)).due);
    assert!(decide(None, next + Duration::seconds(3600), next, true, Duration::seconds(120)).catch_up);
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `cargo test -p phoenix-scheduler -j 1`.
Expected: FAIL - `decide` not found.
- [ ] **Step 3: Implement**
Pure function, no IO. Then replace each tick loop's ad-hoc due/catch-up condition with a call to it, one call site per commit, keeping each loop's existing interval and error handling.
- [ ] **Step 4: Run to verify**
Run: `cargo test -p phoenix-scheduler -p phoenix-superagent -p phoenix-orchestrator -j 1`.
Expected: PASS for every migrated call site.
- [ ] **Step 5: Commit (one per call site)**
```bash
git add crates/plugins/scheduling/phoenix-scheduler/src/dispatch_policy.rs
git commit -m "refactor(scheduling): centralize dispatch decisions"
```

---

## Phase 3: Task/card storage and execution

### Task 3.1: One card service boundary

**Files:**
- Modify: `crates/plugins/work/phoenix-company-workspace/src/lib.rs` (card functions at ~542, 1406, 1532, 1657, 3437, 3505)
- Modify: `crates/plugins/work/phoenix-kanban/src/handlers.rs` (list at 142, get at 207, create at 221, move at 255, update at 284, delete at 304, sync at 333)
- Test: `crates/plugins/work/phoenix-company-workspace/src/lib.rs` (test module)

**Interfaces:**
- Consumes: `phoenix_kanban::storage::surrealdb::company_board(company_id)` (already the canonical write path from company-workspace).
- Produces: `CompanyBoardService::{create, move_card, assign_card, link_cards, cards_for_bot, sync_card_row}` implemented only by delegating to the kanban repository; no second SQL write path.

- [ ] **Step 1: Write the failing test**
```rust
#[tokio::test]
async fn the_workspace_card_writes_only_through_the_kanban_repository() {
    let store = test_store().await;
    workspace(&store).create_card(input()).await.unwrap();
    let rows: Vec<CardRow> = store.query("SELECT * FROM kanban_card;").await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(board_rows(&store, "company:acme").await.len(), 1);
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `cargo test -p phoenix-company-workspace -j 1` (against an isolated namespace on the external SurrealDB; never an embedded engine).
Expected: FAIL if a second write path exists; PASS means this task only needs the boundary extraction below.
- [ ] **Step 3: Implement**
Move the in-memory board mutation behind `KanbanService`, keep `sync_card_row` as the only write, and delete any direct table writes in company-workspace. Preserve the public API of the workspace so its routes do not change.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS; `/api/company/.../cards` behavior unchanged.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/work/phoenix-company-workspace crates/plugins/work/phoenix-kanban
git commit -m "refactor(kanban): route every card write through one repository"
```

### Task 3.2: One execution contract for the orchestrator

**Files:**
- Create: `crates/plugins/delegation/phoenix-orchestrator/src/execution_contract.rs`
- Modify: `crates/plugins/delegation/phoenix-orchestrator/src/{lib.rs,execution_hooks.rs,claim_service.rs,acceptance.rs}`
- Test: `crates/plugins/delegation/phoenix-orchestrator/src/execution_contract.rs` (test module)

**Interfaces:**
- Consumes: the two existing semantics, documented in `execution_hooks.rs`: `execute_verified_claim_inner` (canonical `TaskExecutor` path) and `execute_claimed_task` (legacy direct `AgentRunner` path).
- Produces:
```rust
#[async_trait]
pub trait ClaimedTaskExecution: Send + Sync {
    async fn execute(&self, claim: ClaimedTask, hooks: &ExecutionHooks) -> Result<TaskOutcome, OrchestratorError>;
    fn semantics(&self) -> ExecutionSemantics; // Canonical | LegacyDirect
}
pub struct ExecutionSemantics { pub lease_loss_is_terminal: bool, pub verifies_acceptance: bool, pub retries: RetryPolicy }
```

- [ ] **Step 1: Write the failing characterization test**
```rust
#[tokio::test]
async fn both_semantics_agree_on_cancel_and_lease_expiry_transitions() {
    for semantics in [ExecutionSemantics::canonical(), ExecutionSemantics::legacy_direct()] {
        let ledger = FakeLedger::new().with_lease_expired();
        let outcome = run_with(semantics, ledger).await;
        assert_eq!(outcome.transitions(), expected_transitions(semantics));
    }
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `cargo test -p phoenix-orchestrator -j 1`.
Expected: FAIL - the trait does not exist.
- [ ] **Step 3: Implement**
Define the trait and make both existing functions adapters (`CanonicalExecution`, `LegacyDirectExecution`). Call sites select an adapter from config as today; no call site keeps a raw branch on the legacy function. `execution_hooks.rs` stays as the characterization of both semantics.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS for both adapters; the transition table is explicit for lease expiry, cancel, retry and acceptance.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/delegation/phoenix-orchestrator
git commit -m "refactor(orchestrator): one execution contract with two adapters"
```

---

## Phase 4: AI providers

### Task 4.1: Pin the shared surfaces with fixtures

**Files:**
- Create: `crates/plugins/models/phoenix-models/tests/provider_parity.rs`
- Create: `.tmp`-excluded fixtures: `crates/plugins/models/phoenix-models/tests/fixtures/<provider>/<operation>.json`

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_old_and_new_provider_stacks_produce_the_same_request() {
    for fixture in fixtures() {
        assert_same_outcome(old_stack::request(&fixture), new_stack::request(&fixture), &fixture.name);
    }
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `cargo test -p phoenix-models -j 1`.
Expected: FAIL - `old_stack`/`new_stack` helpers do not exist.
- [ ] **Step 3: Implement the helpers only**
Thin wrappers over the current call sites (`phoenix_agent_ai::...` and `phoenix_model_providers::...`) so both are invoked through one test surface.
- [ ] **Step 4: Run to record today's differences**
Expected: PASS or a complete list of differences saved to `docs/consolidation/provider-parity.md` (never delete a fixture to make it pass).
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/models/phoenix-models/tests
git commit -m "test(providers): pin the old and new stacks against shared fixtures"
```

### Task 4.2: Move cost math onto the canonical contract

**Files:**
- Modify: `crates/plugins/models/phoenix-models/src/registry.rs:6`
- Modify: `crates/contracts/phoenix-provider-contracts/src/cost.rs`
- Test: `crates/contracts/phoenix-provider-contracts/src/cost.rs` (test module)

**Interfaces:**
- Consumes: `phoenix_agent_ai::canonical_cost::{CostInput, CostMath, CostRates, TokenCounts}` (today).
- Produces: `phoenix_provider_contracts::cost::{CostInput, CostMath, CostRates, TokenCounts}` with identical public names.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_canonical_cost_math_matches_the_golden_vectors() {
    for vector in golden_vectors() {
        assert_same_outcome(
            phoenix_provider_contracts::cost::CostMath::compute(&vector.input),
            vector.expected,
            &vector.name,
        );
    }
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `cargo test -p phoenix-provider-contracts -j 1`.
Expected: FAIL - `CostMath` not found in this crate.
- [ ] **Step 3: Implement**
Move the implementation (not a copy) into `phoenix-provider-contracts::cost`, re-export from `phoenix_agent_ai::canonical_cost` for one release, and switch `registry.rs` to the new path. Include cache-read/write rates and rounding in the golden vectors.
- [ ] **Step 4: Run to verify it passes**
Run: `cargo test -p phoenix-provider-contracts -p phoenix-models -j 1`.
Expected: PASS; the re-export keeps old callers compiling.
- [ ] **Step 5: Commit**
```bash
git add crates/contracts/phoenix-provider-contracts crates/plugins/models/phoenix-models/src/registry.rs
git commit -m "refactor(providers): move cost math to the canonical contract"
```

### Task 4.3: Move the TLS client builder and generated catalogue

**Files:**
- Modify: `crates/plugins/models/phoenix-models/src/model_catalog/fetch.rs:70`
- Modify: `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:238-240`
- Modify: `crates/plugins/models/phoenix-models/src/model_catalog/pinning.rs:106`

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_model_catalog_does_not_import_the_old_agent_ai_stack() {
    let source = std::fs::read_to_string("src/model_catalog/fetch.rs").unwrap();
    assert!(!source.contains("phoenix_agent_ai"));
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL on all three files.
- [ ] **Step 3: Implement**
`http_client_builder` moves to `phoenix_utils` (re-export kept). The generated catalogue is served by `phoenix-model-providers`' loader (single data source); `zero_model_cost` uses the canonical `cost` types from Task 4.2.
- [ ] **Step 4: Run to verify it passes**
Run: `cargo test -p phoenix-models -j 1`.
Expected: PASS; provider parity fixtures unchanged.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/models/phoenix-models
git commit -m "refactor(providers): drop old-stack imports from the model catalog"
```

### Task 4.4: Retire the shims only after zero dependents

**Files:**
- Modify: `crates/plugins/agents/phoenix-agent-ai/src/lib.rs` (re-export block)
- Modify: `crates/plugins/agents/phoenix-ai-providers/src/lib.rs`

- [ ] **Step 1: Verify no dependent remains**
Run: `cargo tree -i phoenix-ai-providers -j 1` and `cargo tree -i phoenix-agent-ai -j 1`.
Expected: the only entries are the crates themselves and one temporary re-export shim. If anything else appears, stop and keep the shim.
- [ ] **Step 2: Remove one re-export at a time, rebuilding each time**
Run: `cargo check -p phoenix-cli -j 1` after each removal.
Expected: PASS after each removal; revert the single removal on failure.
- [ ] **Step 3: Commit**
```bash
git add crates/plugins/agents
git commit -m "refactor(providers): retire the empty compatibility shims"
```

---

## Phase 5: Final verification

### Task 5.1: Capability retention and full gates

- [ ] **Step 1: Compare against the baseline**
Run: `node scripts/production-inventory.mjs` and diff `docs/STATUS.md` against `docs/consolidation/capability-baseline.md`.
Expected: `plugin_definitions`, `reachable_plugins` and `endpoint_count` are equal or greater; `unreachable_plugins` is 0. Any decrease is a failed phase, not an accepted cleanup.
- [ ] **Step 2: Rust gates (serialized, warm target)**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check --workspace -j 1`, then `cargo test --workspace -j 1` (memory permitting; otherwise per-crate in the order touched).
- [ ] **Step 3: Frontend gates**
Run: `bun --cwd frontend run verify`.
- [ ] **Step 4: Data/DB gates**
Run against an isolated namespace on the external SurrealDB only: `cargo test -p phoenix-storage-schema -p phoenix-surreal-engine -j 1`.
- [ ] **Step 5: Commit the final inventory**
```bash
git add docs/STATUS.md docs/consolidation
git commit -m "docs(consolidation): record the final capability comparison"
```

---

## Execution notes

- Each phase is independently shippable and reversible. Do not start Phase N+1 until Phase N's retention check passes.
- Every task ends with a commit; a failing parity test is a finding to record, never a reason to delete the fixture.
- When a parity difference is a real semantic divergence, decide it in the decision doc (which semantics is canonical) and adapt the other side - never remove the capability from the product.
- Build and test serially on this host (`-j 1`, one cargo at a time, `C:\phx-t`); a parallel cargo run is how the machine runs out of memory.
