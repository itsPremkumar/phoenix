# HANDOFF PROMPT — paste this whole file into the next AI agent

You are taking over an in-progress implementation in a Rust workspace. Read this entire prompt before acting. Everything below is verified fact, not guesswork.

## MISSION

Continue building the "Phoenix Super-agent" feature set: wiring DeepSeek's `dsh-superagent` patterns onto the existing Phoenix crates. The authoritative plan is already written — read it first:

- Plan: `wt/proactive-advanced/docs/SUPERAGENT_FEATURE_PLAN.md` (phases, gap matrix, design decisions)
- Design doc for the proactive engine: `wt/proactive-advanced/docs/PROACTIVE_AGENT.md`
- Research (context only, do NOT redo): `.research/deepseek-superagents-report.md`, `.research/proactive-ai-agent-research.md`
- Reference implementation (cloned, read-only): `external/dsh-superagent-prototype/` (DeepSeek's MIT prototype; excluded from Phoenix git via `.git/info/exclude`)

## ENVIRONMENT FACTS (verified — trust these)

- Workspace root: `C:\Users\PREM KUMAR\Videos\phoenix` (a Rust workspace, ~130 crates). Shell is PowerShell 5.1 on Windows.
- The active worktree is INSIDE the workspace: `wt/proactive-advanced`, on branch `feature/proactive-advanced`, last commit `bb694cc`. Work ONLY in that worktree. `wt/` and `external/` are git-excluded on purpose.
- Builds MUST reuse the shared target dir or they take 30+ min: set `$env:CARGO_TARGET_DIR='C:\Users\PREM KUMAR\Videos\phoenix\target'` before every cargo command, and `Set-Location 'C:\Users\PREM KUMAR\Videos\phoenix\wt\proactive-advanced'` first.
- cargo writes progress to stderr → PowerShell prints harmless `NativeCommandError` noise. Ignore it; judge by `error[E...]` lines and exit codes.
- Verification commands: `cargo build -p phoenix-proactive`, `cargo test -p phoenix-proactive`, `cargo test -p phoenix-bot`, `cargo clippy -p phoenix-proactive --all-targets` (and same for bot).
- Baseline before the in-flight edits: 121/121 tests pass, clippy 0 warnings in phoenix-proactive, `phoenix-cli` builds. Do not regress these.
- chrono in this workspace is OLD: `with_ymd_and_local` does NOT exist. Use `TimeZone::with_ymd_and_hms(...)` (returns LocalResult → `.single().unwrap()`), and `use chrono::TimeZone;` is required for it to resolve.
- tokio has `macros` + `rt-multi-thread` → `#[tokio::test]` works.
- Backward-compat rule: every NEW field on serde types MUST have `#[serde(default)]` (or a default fn) so old configs/cards still parse. Existing fields never get defaults added by you.
- PowerShell single-vs-double quotes matter for paths with spaces (`PREM KUMAR`): always single-quote absolute paths.

## NON-NEGOTIABLE RULES (operator instruction)

1. **Do not delete or rewrite anything.** All changes are additive: new files, new modules, new serde-defaulted fields, new trait impls. Existing public APIs and behaviors stay byte-for-byte.
2. Read any file before editing it; after a failed edit, re-read before retrying (edits are atomic — a failed batch wrote nothing).
3. Do not touch other branches/worktrees (`phoenix-port`, `phoenix-swarms`, `phoenix-browser-wt`, `main`).
4. Never weaken tests to make them pass; fix the code or the test's premise and say which.
5. Report honestly what you ran and what failed.

## CURRENT STATE (exact)

Committed (`bb694cc`): the full proactive engine upgrade — 11 new modules (attention, arbitration, anomaly, evidence, evals, goals, insight, predict, routine, trigger, trust), engine pipeline, plugin lifecycle + 3 tools, HTTP API v2, `docs/PROACTIVE_AGENT.md`, 121 tests green.

Uncommitted in the worktree (the in-flight Phase 0+1 work, HALF-DONE — the crate currently does NOT compile):
- `crates/plugins/proactive/phoenix-proactive/src/dispatch.rs` — NEW file, COMPLETE (trait `CardDispatcher`, `DispatchContext`, `RecordingDispatcher`, tests). Nothing references it yet.
- `crates/plugins/proactive/phoenix-proactive/src/signal.rs` — DONE: added `Strength` enum (`Explicit`/`Inferred`, wire names via as_str/parse), `Signal.source_id: Option<String>` + `Signal.strength` (serde default `explicit`), builders `with_source_id` / `with_strength` (strength can be LOWERED to Inferred but never raised — enforced in builder), tests.
- `crates/plugins/proactive/phoenix-proactive/src/inbox.rs` — DONE: `SuggestionCard` gained `#[serde(default)] shadow: bool` and `#[serde(default)] policy_version: u64`.
- `crates/plugins/proactive/phoenix-proactive/src/mandate.rs` — DONE: `OperatorMandate` gained `#[serde(default)] policy_version: u64` and `revalidate(&self, current_policy_version: u64) -> Result<(), String>` (checks active/expiry via authorizes("resume", L1Inform), then version equality).
- The first thing you should do: run `cargo build -p phoenix-proactive` and see the missing-field errors in `engine.rs` — that anchors Step 1.

## YOUR TASK — execute in order

### Step 1 — make `phoenix-proactive` compile: finish the engine hook
In `crates/plugins/proactive/phoenix-proactive/src/engine.rs`:
1. `card_from_candidate(...)` constructs `SuggestionCard` — it now misses `shadow` and `policy_version`. Add a `shadow: bool` parameter to it (or set the fields on the returned `mut card` at the call site) and set `policy_version: cfg.policy_version` (field added in Step 2). `digest_card(...)` sets `shadow: false`.
2. Add engine fields: `dispatcher: RwLock<Option<Arc<dyn crate::dispatch::CardDispatcher>>>` (init `RwLock::new(None)`), plus `pub async fn set_dispatcher(&self, dispatcher: Option<Arc<dyn CardDispatcher>>)` (mirror `attach_model_call`).
3. In `tick_full`, in the emitted-cards loop (`for (candidate, scored) in &output.emitted`): compute `let shadow = matches!(cfg.autonomous_mode, AutonomousMode::Observe) && candidate.signal.strength == Strength::Inferred;` → set `card.shadow = shadow` → after `inbox.push`, if `!shadow` and a dispatcher is set, build `DispatchContext::new(candidate.signal.signature.clone(), candidate.signal.kind.as_str(), candidate.judgment.verdict.as_str(), scored.priority, cfg.policy_version, false)` and call `dispatch(...)`; on Err log `tracing::warn!` and increment a new `EngineStatus` counter. Shadow cards increment `shadow_cards` instead. Add three `#[serde(default)]` counters to `EngineStatus`: `dispatched: u64`, `dispatch_failures: u64`, `shadow_cards: u64` (increment them; status updates live in the `status.write()` block at the end of tick_full).
4. Semantics (locked decisions — do not redesign): dispatcher is called ONLY for non-shadow emitted cards (never digest, never shadow, never batched/deferred); a dispatch failure is logged+counted and is never fatal to the tick; the inbox remains the record of truth.
5. Add engine tests (in the existing `mod tests`): a `RecordingDispatcher` (from `crate::dispatch`) set via `set_dispatcher` receives exactly one entry after `engine.tick(vec![failed_run("run-failed:d1")])` with correct signature/kind/verdict and `policy_version == 1`; with config `autonomous_mode: Observe` and a signal built `.with_strength(Strength::Inferred)` the card gets `shadow == true` and the recorder stays empty; a failing dispatcher (RecordingDispatcher with `fail_with`) does not fail the tick and increments `dispatch_failures`.

### Step 2 — policy.rs: Observe mode, policy version, admission tables
In `crates/plugins/proactive/phoenix-proactive/src/policy.rs` (read the file first — it already has `AutonomousMode {Off, ReversibleOnly, Full}`, `ProactiveConfig` with serde-defaulted advanced fields, `GatePolicy::decide`, `DropReason`/`DeferralReason`, and tests):
1. Add `AutonomousMode::Observe` to the enum + `as_str`/`parse` ("observe") + `permits()` returns false for Observe. Update the existing `autonomous_mode_parses_round_trip` test. In `engine.rs`'s `autonomy_ceiling()` (bottom of file), `Observe` maps to `AutonomyLevel::L2Recommend` like `Off`.
2. `ProactiveConfig`: add `#[serde(default = "default_policy_version")] pub policy_version: u64` (fn returns 1) and `#[serde(default)] pub admission: Vec<AdmissionRule>`.
3. New types in policy.rs:
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell { Admit, Defer, Drop }

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdmissionRule {
    pub id: String,              // rule id
    pub source_id: String,       // matches Signal.source_id
    #[serde(default)]
    pub scope: Option<String>,   // optional refinement; not matched in v0
    #[serde(default = "cell_admit")]
    pub explicit_cell: Cell,     // applied to Strength::Explicit signals
    #[serde(default = "cell_defer")]
    pub inferred_cell: Cell,     // applied to Strength::Inferred signals
}
```
4. `GatePolicy::decide`: after the `muted` check and BEFORE the dedup check, find the first rule with `rule.source_id == signal.source_id` (skip when `signal.source_id` is None). If matched: pick `explicit_cell`/`inferred_cell` by `signal.strength`; `Drop` → return `GateDecision::drop(DropReason::AdmissionDenied)`; `Defer` → return `GateDecision::defer(DeferralReason::Admission)`; `Admit` → continue. Add `AdmissionDenied` to `DropReason` and `Admission` to `DeferralReason` with notes ("admission table denies this source/strength; recorded" / "admission table defers this source/strength; kept for the brief") — match the existing `GateDecision::drop/defer` note style. Empty admission list = behavior unchanged (all existing tests must still pass untouched).
5. Tests: no-rule signal unchanged; rule with explicit Admit + inferred Drop → Explicit signal admitted, Inferred signal dropped with `AdmissionDenied`; rule Defer defers; serde defaults (`AdmissionRule` parses from `{"id":"a","source_id":"github"}` with cell defaults); config legacy JSON still parses (extend the existing `advanced_config_fields_have_serde_defaults` test).

### Step 3 — lib.rs exports
In `crates/plugins/proactive/phoenix-proactive/src/lib.rs`: add `pub mod dispatch;` and re-export `dispatch::{CardDispatcher, DispatchContext, RecordingDispatcher}`, `policy::{AdmissionRule, Cell}`, `signal::Strength` (follow the existing export style).

### Step 4 — phoenix-bot: the Kanban dispatcher + ticket worker loop
1. `crates/plugins/work/phoenix-bot/Cargo.toml`: add `phoenix-kanban.workspace = true` and `phoenix-proactive.workspace = true` (both exist in workspace deps; no dependency cycles).
2. New module `crates/plugins/work/phoenix-bot/src/superagent/` (mod.rs + two files), exported from lib.rs as `pub mod superagent;`:
   - `kanban_dispatch.rs`: `pub struct KanbanCardDispatcher { kanban: Arc<KanbanService>, board_id: String, actor: String }` + `new(...)`; `#[async_trait] impl phoenix_proactive::dispatch::CardDispatcher` whose `dispatch` maps: priority from `ctx.priority` (≥75 Urgent, ≥55 High, ≥35 Medium, else Low); status from `ctx.verdict` ("ask"→`CardStatus::Approval`, "suggest"→`CardStatus::Ready`, "act"→`CardStatus::InProgress`, anything else→`CardStatus::Backlog`); description = card description + a `[proactive] card=<id> signature=<sig> kind=<kind> verdict=<v> policy_version=<n>` metadata line + up to ~10 evidence items; then `self.kanban.create_card(&self.board_id, title(≤120 chars), Some(description), Some(status), None, Some(priority), &self.actor).await.map(|_| ()).map_err(|e| e.to_string())`. Refuse shadow cards with `Err("shadow card must not be dispatched")` as a belt-and-braces guard. `name()` → "kanban".
   - `worker_loop.rs`: 
     - `pub struct TicketWorkerConfig { pub board_id: String, pub bot_name: String, pub poll_seconds: u64, pub claim_unassigned: bool }`
     - `pub enum WorkerOutcome { Ready, Blocked, Failed, Dropped }` (serde snake_case) + `pub struct WorkerReport { pub outcome: WorkerOutcome, pub summary: String, pub evidence: Option<String>, pub progress: Option<f64> }` + `pub struct WorkerTicket { pub card_id: String, pub board_id: String, pub title: String, pub description: Option<String>, pub evidence: Option<String> }`
     - `#[async_trait] pub trait TicketExecutor: Send + Sync { async fn execute(&self, ticket: &WorkerTicket) -> WorkerReport; }`
     - `pub struct TicketWorker { kanban: Arc<KanbanService>, config: TicketWorkerConfig, executor: Arc<dyn TicketExecutor>, proactive: Option<Arc<phoenix_proactive::ProactiveEngine>> }`
     - Methods: `claim_next() -> Result<Option<KanbanCard>, String>` — `list_cards(board, Some("ready"), None)`, pick the first card whose assignee == Some(bot_name) (or unassigned when `claim_unassigned`), then `move_card(board, id, CardStatus::InProgress, Some(format!("claimed by {bot_name}")), &bot_name)`; `work_next() -> Result<bool, String>` — claim → build WorkerTicket → `executor.execute` → `apply_report` → Ok(true); none claimable → Ok(false); `apply_report(card, report)` — Ready → `move_card(..., Review, Some(summary))` + `update_card(CardPatch{evidence, progress,..})` + proactive feedback Accept; Dropped → `move_card(..., Done, Some("dropped: <summary>"))` + feedback Ignore; Blocked → `move_card(..., Blocked, Some(summary))`; Failed → `move_card(..., Blocked, Some(format!("failed: {summary}")))`; feedback uses `proactive.as_ref().record_feedback(SignalKind::parse(kind_from_evidence).unwrap_or(Custom), ...)` where kind is parsed from the dispatcher's metadata JSON in the card's `evidence` field if present. `run_until_stopped(&self, stopped: Arc<AtomicBool>)` loops `work_next` + sleep(poll_seconds).
   - Tests: write a small in-memory `KanbanRepository` test double (implement the trait from `crates/plugins/work/phoenix-kanban/src/storage/repository.rs` with a `std::sync::Mutex<HashMap<(String,String), KanbanCard>>` — note key is (board_id, card_id), plus `save_card` upserts, `get_board` returns a `KanbanBoard` — check `KanbanBoard::new`/`default_columns` in `crates/plugins/work/phoenix-kanban/src/domain/board.rs` for the constructor). Tests: dispatcher maps verdict→status and priority tiers; shadow refused; worker claims a Ready card assigned to the bot, moves InProgress→Review with the executor's evidence, records Accept feedback in the engine's sensitivity model (`engine.sensitivity_handle()` → `accept_probability > 0.5` after a few); `claim_unassigned: false` skips unassigned cards; Failed outcome lands in Blocked with "failed:" note.
3. Read `crates/plugins/work/phoenix-bot/src/lib.rs` and `services/bot_service.rs` before editing; keep the existing plugin untouched, just add the module + re-exports.

### Step 5 — CLI wiring (host passes the dispatcher)
In `crates/hosts/phoenix-cli/src/server/serve.rs`: `store` exists at line ~37 (`repositories.store_for_owner("local")`); the proactive plugin is pushed at line ~161 (`host_plugins.push(Arc::new(phoenix_proactive::ProactivePlugin::new()));`); a kanban service is already built later at ~1085 (`SurrealKanbanStore::new(store.clone())`).
1. In `phoenix-proactive/src/plugin.rs`: add `pub fn with_dispatcher(mut self, dispatcher: Arc<dyn CardDispatcher>) -> Self` storing `Option<Arc<dyn CardDispatcher>>` on the struct; in `activate`, pass it to the built engine via `engine.set_dispatcher(...)`.
2. In serve.rs, before the plugin push: build the kanban repo+service early the same way line 1085 does (`phoenix_kanban::SurrealKanbanStore::new(<store>)` → `KanbanService::new(...)`) and push `ProactivePlugin::new().with_dispatcher(Arc::new(phoenix_bot::superagent::KanbanCardDispatcher::new(service, "main", "phoenix.proactive")))`. Check what board id the CLI's kanban ops actually use (`crates/hosts/phoenix-cli/src/ops/kanban.rs`) and match it. Verify phoenix-cli's Cargo.toml already has phoenix-bot (add `phoenix-bot.workspace = true` if missing). Then `cargo build -p phoenix-cli`.
3. Do NOT spawn the worker loop in the CLI yet — the real `TicketExecutor` (binding a bot to an actual agent-runtime session) is the next work item; leave a `tracing::info!` TODO where the spawn would go.

### Step 6 — verify everything
`cargo test -p phoenix-proactive && cargo test -p phoenix-bot && cargo build -p phoenix-cli` all green; `cargo clippy -p phoenix-proactive --all-targets` and `-p phoenix-bot` at 0 new warnings. Then commit in `wt/proactive-advanced` with a message describing Phase 0+1 (`git add -A; git commit`), and note the test counts in the message.

### Step 7 — what comes after (from the plan, NOT this session)
Phase 2 subscriptions/fan-out, Phase 3 GitHub adapter + outbox ordering, Phase 4 API/panel resources, Phase 5 ops automation, real `TicketExecutor` binding. Re-read `docs/SUPERAGENT_FEATURE_PLAN.md` Part D before starting any of these.

## KNOWN GOTCHAS (learned the hard way — do not relearn them)

- The edit tool's batches are atomic and require exact unique matches; avoid apostrophes/unicode in anchor text, and never reuse a near-identical snippet for two hunks without unique context lines.
- `with_ymd_and_local` → does not exist in this chrono; use `with_ymd_and_hms(...).single().unwrap()` + `use chrono::TimeZone;`.
- `Signal` field additions must keep `Signal::new(...)` defaults so 120 existing tests stay green (strength defaults Explicit; gate behavior with empty admission list is unchanged).
- `SuggestionCard` is constructed in: engine.rs (`card_from_candidate`, `digest_card`), dispatch.rs test, plugin.rs tests — all must compile after field additions (serde defaults keep old JSON parsing).
- `phoenix-orchestrator` is NOT an orchestrator — it is durable task-claim/lease + collaboration primitives; the "router" role is the proactive engine. Do not try to use it as a router.
- The `RunOutcome`/`WaitingApproval` re-exports come from `phoenix_storage_surrealdb::proactive` (via a `pub use contracts::*` chain) — both `::proactive::` and `::records::proactive::` paths work.
- If a tool edit fails with match errors, re-read the file; if a background cargo process must die, `taskkill /T /F /PID <pid>`.

## DEFINITION OF DONE

`feature/proactive-advanced` has one new commit where: phoenix-proactive compiles with the dispatcher hook + Observe mode + policy version + admission tables (all serde-backward-compatible), phoenix-bot has the superagent module (Kanban dispatcher + worker loop) fully tested, phoenix-cli compiles with the dispatcher wired, all tests green (previous 121 + new ones), clippy clean, and the commit message maps each change to SUPERAGENT_FEATURE_PLAN.md Part C/D rows. Nothing was deleted; every pre-existing test still passes unchanged.
