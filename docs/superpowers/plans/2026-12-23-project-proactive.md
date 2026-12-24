# Project-Aware Proactive Features Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Phoenix proactive about *projects*: it watches project Kanban boards, turns card conditions into durable project-scoped suggestions, closes the suggestion → card → execution → feedback loop, and produces project briefs (standup, status, risk, planning, retro, release) from real board data.

**Architecture:** All logic lives in plugin crates. `phoenix-proactive` owns the signal vocabulary, the pure board detectors, the brief renderers and the engine loop; `phoenix-ticket-worker` owns the Kanban adapters (`BoardSource` implementation, deterministic card dispatch) and the worker feedback; `phoenix-kanban` supplies board data through its existing `KanbanService`; the host only wires the adapters together. The candidate repository gains a project scope so suggestions, briefs and the UI can filter by project.

**Tech Stack:** Rust (workspace `phoenix-*` crates), Tokio, async-trait, Serde, SurrealDB (external server only), axum host API, React/TypeScript frontend with Bun tests.

**Spec:** `PROACTIVE_FEATURES_ANALYSIS.md` (Part I catalog PF-A/B/C, Part III loop breaks B1-B8 and roadmap) and `PHOENIX_PRODUCTION_MASTER_PLAN.md` §18.2 (P01-P12 proactive trials).

**Starting revision:** `bb759184` on `main` before these worktree changes; schema migration head is `0123`. Re-check both before starting and renumber new migrations if the head moved.

**Non-goals:** company-level features (PF-C: OKR health, portfolio analyst, leadership digest) belong to the company plan; board-level extras without a project angle (triage intelligence, duplicate merge, meeting→card intake) are follow-ups. This plan covers the project layer end to end: PF-B1 through PF-B8.

---

## Global Constraints

- External SurrealDB server only. Never add or enable `kv-mem`, `kv-surrealkv`, `embedded-db` or a `mem://` endpoint. DB-backed tests run through `powershell/tests/Run-IsolatedDbTests.ps1`, never against the operator store.
- No `#[allow]`/`#[expect]`, no lowering lint levels, no `unsafe`, no `unwrap()`/`expect()`/`panic!`/`todo!` in production paths. Typed errors with actionable context; no swallowed fallible results (`let _ =`).
- Plugin-only backend architecture: feature behavior goes in plugin crates; the host only composes. Extend the canonical plugin SDK/contracts instead of adding parallel registries.
- One source of truth for settings; environment-specific values go in typed configuration, never hardcoded in source, scripts and manifests at once.
- `phoenix.toml`, `operator.toml` and `.env` are read-only. `phoenix.toml.example` may be edited.
- Rust gates, one Cargo command at a time, `CARGO_TARGET_DIR=C:\phx-t` on this host, `-j 1`:
  `cargo check --workspace --all-targets --locked -j 1`, `cargo clippy --workspace --all-targets -j 1 -- -D warnings`, `cargo doc --workspace --no-deps --locked -j 1` with `RUSTDOCFLAGS=-D warnings`, `cargo check -p phoenix-cli --no-default-features --locked -j 1`, with `CARGO_BUILD_WARNINGS=deny`.
- Frontend gates: `bun run typecheck` (or the package's `tsc` script) and `bun test tests/unit/<file>` from `frontend/`. No `@ts-ignore`, `as any`, non-null `!`, or `eslint-disable`.
- Test counts are asserted. A filter matching nothing is a failure, not a pass.
- Commit steps are local only and require the operator's authorization at execution time. Never push. Do not include unrelated working-tree changes.
- Every task ends with its own verification command; the final task runs the full strict matrix.

## Review Focus

1. **Failed board read** - a board snapshot error must be *inconclusive*: no new signals and no resolution/expiry of pending candidates. A failure must never look like an empty board.
2. **Threshold boundary** - a card exactly at the stale/review/SLA/deadline threshold must produce one signal and must not flap between ticks.
3. **Restart between dispatch and marker write** - a crash after creating the Kanban card but before recording `dispatched_card_id` must not create a second card (deterministic card id + idempotent dispatch).
4. **Quiet hours, timezones and DST** - project brief due times are operator-local; midnight wrap and DST must not skip or double-deliver a brief.
5. **Cross-project scope leak** - a card moved between projects must not keep the old project's candidate alive, deliver to the wrong project filter, or share dedup space with the new project.

Each line is pinned by a test in the task that owns the code (noted there as `[Review Focus N]`).

---

## File Structure

**Created**

| File | Responsibility |
|---|---|
| `crates/platform/storage/phoenix-storage-schema/migrations/0110_proactive_project_scope.surql` | `project_id` column + index on `proactive_candidate` |
| `crates/platform/storage/phoenix-storage-schema/migrations/0111_proactive_dispatch_marker.surql` | `dispatched_card_id` column on `proactive_candidate` |
| `crates/plugins/proactive/phoenix-proactive/src/board.rs` | `BoardCard`, `BoardSnapshot`, `ColumnWip`, `BoardSource` trait, `FakeBoardSource` (test) |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs` | `board_scope`, `board_signature`, `detect_all`, `BoardDetection` |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/stale.rs` | Stale-card detector |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/review.rs` | Review-aging detector |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/blocked.rs` | Blocked-SLA detector |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/deadline.rs` | Deadline-window detector |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/wip.rs` | WIP-breach detector |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/dependencies.rs` | Dependency graph analysis (chains, cycles, orphans) |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/risk.rs` | `ProjectRisk` assessment |
| `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs` | Project brief inputs, modes and rendering |
| `crates/plugins/proactive/phoenix-proactive/src/spec_draft.rs` | Deterministic project spec skeleton from open cards |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_board_source.rs` | `KanbanBoardSource` adapter over `KanbanService` |
| `frontend/tests/unit/proactive-project-scope.test.mjs` | Frontend project filter + status contract test |

**Modified**

| File | Change |
|---|---|
| `crates/platform/storage/phoenix-storage-contracts/src/contracts/proactive_candidates.rs` | `project_id`, `dispatched_card_id`, `list` project filter, `expire_candidate`, `record_dispatch` |
| `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs` | Persist/filter the new columns, implement the two new methods |
| `crates/platform/storage/phoenix-storage-facade/src/compat/store/proactive.rs` | Forward the new methods |
| `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs` | `?project_id=` filter on candidate list |
| `crates/plugins/proactive/phoenix-proactive/src/inbox.rs` | `SuggestionCard.project_id`, `expire_signature` |
| `crates/plugins/proactive/phoenix-proactive/src/authority.rs` | `CardSnapshot.project_id` round-trip |
| `crates/plugins/proactive/phoenix-proactive/src/signal.rs` | 5 board signal kinds |
| `crates/plugins/proactive/phoenix-proactive/src/policy.rs` | Board thresholds and board ids in `ProactiveConfig` |
| `crates/plugins/proactive/phoenix-proactive/src/engine.rs` | Board snapshot pass, resolution pass, dispatch-accepted pass, project brief assembly |
| `crates/plugins/proactive/phoenix-proactive/src/brief.rs` | `BriefKind::Project` dispatch to `brief_project` |
| `crates/plugins/proactive/phoenix-proactive/src/plugin.rs` | `with_board_source`, project status route, settings |
| `crates/plugins/proactive/phoenix-proactive/src/router.rs` | `POST /project/{project_id}/status` |
| `crates/plugins/proactive/phoenix-proactive/src/lib.rs` | Re-exports |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_dispatch.rs` | Deterministic card id + idempotent create |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/worker_loop.rs` | Full feedback mapping |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/mod.rs` | Module wiring |
| `crates/hosts/phoenix-cli/src/server/serve.rs` | Wire `KanbanBoardSource` into the proactive plugin |
| `frontend/src/lib/proactive.ts` | `project_id` types, project filter param, project status call |
| `frontend/src/components/sections/ProactiveSection.tsx` | Project filter + project status action |
| `frontend/tests/unit/proactive-contract-honesty.test.mjs` | Pin the new wire shapes |
| `phoenix.toml.example` | Documented proactive plugin example |
| `docs/architecture/PROACTIVE_ENGINE.md`, `docs/FEATURE_MATRIX.md` | Correct stale claims, describe board/project features |

---

## Task 1: Project scope and candidate expiry in the storage contract

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/proactive_candidates.rs`
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0110_proactive_project_scope.surql`
- Modify: `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs`
- Modify: `crates/platform/storage/phoenix-storage-facade/src/compat/store/proactive.rs`
- Modify: `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs` (list handler)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/inbox.rs` (`SuggestionCard`)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/authority.rs` (`CardSnapshot`, `card_to_input`, `card_from_candidate`)
- Test: `tests/crates/phoenix-storage-surrealdb/proactive_repository.rs`, `crates/plugins/proactive/phoenix-proactive/src/authority.rs`

**Interfaces:**
- Consumes: existing `ProactiveCandidateRepository` (`proactive_candidates.rs:200-325`), `ProactiveScope` (`authority.rs:40`), `SuggestionCard` (`inbox.rs:33`).
- Produces:
  - `ProactiveCandidate.project_id: Option<String>` and `ProactiveCandidateInput.project_id: Option<String>` (max 128 bytes, validated by `validate_candidate_input`)
  - `SuggestionCard.project_id: Option<String>` (serde default) and `CardSnapshot.project_id: Option<String>`
  - `ProactiveCandidateRepository::list(&self, owner_id: &str, status: Option<&str>, project_id: Option<&str>, limit: usize) -> Result<Vec<ProactiveCandidate>>`
  - `ProactiveCandidateRepository::expire_candidate(&self, owner_id: &str, dedup_key: &str, reason: &str) -> Result<bool>`
  - `SuggestionInbox::expire_signature(&self, signature: &str) -> Option<SuggestionCard>`

- [ ] **Step 1: Write the failing repository test**

Add to `proactive_repository.rs`'s test module (same store fixture as `insert_ignore_idempotent_duplicate_key_within_transaction`):

```rust
#[tokio::test]
async fn candidates_are_project_filtered_and_expire_by_signature() {
    let (store, repo) = test_repository().await;
    let owner = "owner-scope";
    repo.upsert(&input(owner, "sig-a", Some("proj-a"))).await.unwrap();
    repo.upsert(&input(owner, "sig-b", Some("proj-b"))).await.unwrap();
    repo.upsert(&input(owner, "sig-c", None)).await.unwrap();

    assert_eq!(repo.list(owner, None, None, 50).await.unwrap().len(), 3);
    let project_a = repo.list(owner, None, Some("proj-a"), 50).await.unwrap();
    assert_eq!(project_a.len(), 1);
    assert_eq!(project_a[0].dedup_key, "sig-a");
    assert_eq!(project_a[0].project_id.as_deref(), Some("proj-a"));

    assert!(repo.expire_candidate(owner, "sig-a", "condition_resolved").await.unwrap());
    assert!(!repo.expire_candidate(owner, "sig-a", "condition_resolved").await.unwrap());
    let expired = repo.get(owner, &project_a[0].id).await.unwrap().unwrap();
    assert_eq!(expired.status, "expired");
    assert_eq!(expired.decision_reason.as_deref(), Some("condition_resolved"));

    // An accepted candidate is not silently expired.
    let accepted = repo.list(owner, None, Some("proj-b"), 50).await.unwrap().remove(0);
    repo.decide(owner, &accepted.id, ProactiveCandidateDecision::Accept, None, None).await.unwrap();
    assert!(!repo.expire_candidate(owner, "sig-b", "condition_resolved").await.unwrap());
    drop(store);
}
```

`input(owner, key, project)` is a helper building a valid `ProactiveCandidateInput` (evidence `[{"kind":"test"}]`, scores 0.5, future expiry).

- [ ] **Step 2: Run it and verify it fails to compile**

Run:
`powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-storage-surrealdb -j 1 candidates_are_project_filtered_and_expire_by_signature"`

Expected: FAIL to compile - `project_id` field and `expire_candidate` do not exist.

- [ ] **Step 3: Implement the contract and storage changes**

1. Add the two fields to both structs in `proactive_candidates.rs`; validate `project_id` with the existing `text("project_id", value, 128)` helper inside `if let Some(value) = input.project_id.as_deref()`.
2. Change `list` to take `project_id: Option<&str>` and add `expire_candidate` as a **required** trait method (no default no-op).
3. Create `0110_proactive_project_scope.surql` following the style of `0018_proactive.surql`:

```sql
DEFINE FIELD IF NOT EXISTS project_id ON TABLE proactive_candidate TYPE option<string>;
DEFINE INDEX IF NOT EXISTS proactive_candidate_owner_project
    ON TABLE proactive_candidate FIELDS owner_id, project_id, status;
```

4. In `proactive_repository.rs`: persist `project_id` in `upsert`, add the optional `project_id = $project_id` predicate to `list`, and implement `expire_candidate` as one owner-scoped transaction that only matches `status = 'proposed'`, sets `status = 'expired'`, `decision_reason = $reason`, `updated_at = time::now()`, appends a `proactive_candidate_event` with `event_type = 'expired'`, and returns whether a row changed.
5. Forward both methods in the facade `Store` impl.
6. Add `project_id` to `SuggestionCard` and `CardSnapshot`; map it in `card_to_input` and `card_from_candidate`.
7. Add `project_id` query extraction to the API list handler.

- [ ] **Step 4: Run the tests to verify they pass**

Run the command from Step 2, then `cargo test -p phoenix-proactive authority -j 1`.
Expected: PASS, 1 test in the first, and the existing authority tests plus a new round-trip test (`card_project_id_survives_the_durable_round_trip`) pass.

- [ ] **Step 5: Run the workspace check**

Run: `$env:CARGO_BUILD_WARNINGS="deny"; cargo check --workspace --all-targets --locked -j 1` with `CARGO_TARGET_DIR=C:\phx-t`.
Expected: exit 0. Fix every call site the compiler reports (the changed `list` signature).

- [ ] **Step 6: Commit** (only when local commits are authorized)

```bash
git add crates/platform/storage crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs crates/plugins/proactive/phoenix-proactive/src tests/crates/phoenix-storage-surrealdb/proactive_repository.rs
git commit -m "feat(proactive): project scope and signature expiry for candidates"
```

---

## Task 2: Dispatch accepted candidates exactly once

Closes loop break B1. An accepted durable candidate must reach the project board, survive a restart without duplicating, and record where it went.

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/proactive_candidates.rs`
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0111_proactive_dispatch_marker.surql`
- Modify: `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs`
- Modify: `crates/platform/storage/phoenix-storage-facade/src/compat/store/proactive.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/engine.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/plugin.rs` (tick loop)
- Modify: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_dispatch.rs`
- Test: `crates/plugins/proactive/phoenix-proactive/tests/durable_authority.rs`, `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/mod.rs`

**Interfaces:**
- Consumes: `CardDispatcher` (`dispatch.rs:38`), `card_from_candidate` (`authority.rs:327`), `KanbanService::create_card_scoped` / `get_card` (`kanban_service.rs:313`, `:274`), `CardDraft`.
- Produces:
  - `ProactiveCandidate.dispatched_card_id: Option<String>`
  - `ProactiveCandidateRepository::record_dispatch(&self, owner_id: &str, candidate_id: &str, board_card_id: &str) -> Result<Option<ProactiveCandidateEvent>>`
  - `ProactiveEngine::dispatch_accepted(&self, limit: usize) -> DispatchReport` with `DispatchReport { dispatched: usize, failed: usize, skipped: usize }`
  - `pub fn deterministic_card_id(signature: &str) -> String` in `kanban_dispatch.rs` (`pcard_` + 16 hex chars of FNV-1a)

- [ ] **Step 1: Write the failing tests**

Ticket-worker unit test (in-memory KanbanService used by the existing dispatcher test):

```rust
#[tokio::test]
async fn dispatching_the_same_signature_twice_creates_one_card() {
    let kanban = test_kanban().await;
    let dispatcher = KanbanCardDispatcher::new(kanban.clone(), "default", "phoenix.proactive");
    let card = sample_card("run-failed:42");
    let ctx = DispatchContext::new("run-failed:42", "run_failed", "suggest", 70.0, 1, false);

    dispatcher.dispatch(&card, &ctx).await.unwrap();
    dispatcher.dispatch(&card, &ctx).await.unwrap();

    let cards = kanban.list_cards("default", None, None).await.unwrap();
    assert_eq!(cards.len(), 1, "one logical suggestion = one board card");
    assert_eq!(cards[0].id, deterministic_card_id("run-failed:42"));
}
```

Durable integration test in `durable_authority.rs` (same isolated-store fixture as the existing test):

```rust
#[tokio::test]
async fn an_accepted_candidate_is_dispatched_once_and_marked() {
    // ... build engine with repository + RecordingDispatcher, owner scope ...
    let candidate = /* upsert + decide(Accept) */;
    let report = engine.dispatch_accepted(20).await;
    assert_eq!(report.dispatched, 1);
    assert_eq!(dispatcher.len().await, 1);
    let stored = repository.get(owner, &candidate.id).await.unwrap().unwrap();
    assert!(stored.dispatched_card_id.is_some());

    let second = engine.dispatch_accepted(20).await;
    assert_eq!(second.dispatched, 0);
    assert_eq!(dispatcher.len().await, 1);
}
```

- [ ] **Step 2: Run and verify failure**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-proactive --test durable_authority -j 1 an_accepted_candidate_is_dispatched_once_and_marked"` and `cargo test -p phoenix-ticket-worker -j 1 dispatching_the_same_signature_twice_creates_one_card`.
Expected: compile failure (`dispatch_accepted`, `deterministic_card_id`, `dispatched_card_id` missing).

- [ ] **Step 3: Implement**

1. Contract: `dispatched_card_id` field, migration `0111` (`DEFINE FIELD IF NOT EXISTS dispatched_card_id ON TABLE proactive_candidate TYPE option<string>;`), `record_dispatch` (owner-scoped append of a `dispatched` candidate event with `details = { board_card_id }` plus the column update in one transaction).
2. `KanbanCardDispatcher::dispatch`: build a `CardDraft` with `id = Some(deterministic_card_id(&ctx.signature))`, call `create_card_scoped`; on error call `get_card(&id)` and return `Ok(())` only if the existing card's evidence contains the signature, otherwise return the error. Replace the discarded evidence-update error with a propagated one.
3. Engine: `dispatch_accepted` lists `accepted` candidates with `dispatched_card_id == None` (bounded by `limit`), skips `shadow` cards, rebuilds the card with `card_from_candidate`, dispatches with a `DispatchContext` whose verdict is `"suggest"` (Ready - the worker only claims Ready today; see B2) and whose priority/policy version come from the card, then calls `record_dispatch`. Failures are counted, never fatal.
4. Plugin tick loop (`plugin.rs:342-383`): call `engine.dispatch_accepted(20).await` after `process_pending_signals` and log the report at debug level.

- [ ] **Step 4: Verify**

Run both commands from Step 2 plus `cargo test -p phoenix-proactive -j 1`.
Expected: PASS; the existing durable authority test still passes (one suggestion per signal across restart).

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): dispatch accepted candidates to the board exactly once"
```

---

## Task 3: Complete the ticket-worker feedback loop

Closes loop break B4.

**Files:**
- Modify: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/worker_loop.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/engine.rs` (feedback counter)
- Test: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/mod.rs`

**Interfaces:**
- Consumes: `ProactiveEngine::record_feedback` (`engine.rs:418-468`), `FeedbackDecision` (`feedback.rs:9`), `WorkerOutcome` (`worker_loop.rs:33`).
- Produces: `pub fn feedback_for_outcome(outcome: WorkerOutcome) -> Option<FeedbackDecision>` (Ready → Accept, Dropped → Ignore, Blocked → Snooze, Failed → Reject) and `ProactiveEngine::feedback_recorded_count(&self) -> u64`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn every_terminal_worker_outcome_maps_to_a_feedback_decision() {
    assert_eq!(feedback_for_outcome(WorkerOutcome::Ready), Some(FeedbackDecision::Accept));
    assert_eq!(feedback_for_outcome(WorkerOutcome::Dropped), Some(FeedbackDecision::Ignore));
    assert_eq!(feedback_for_outcome(WorkerOutcome::Blocked), Some(FeedbackDecision::Snooze));
    assert_eq!(feedback_for_outcome(WorkerOutcome::Failed), Some(FeedbackDecision::Reject));
}
```

Extend the existing worker test so a `Blocked` report increments `engine.feedback_recorded_count()` (and a `Failed` report increments it again).

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-ticket-worker -j 1 feedback`.
Expected: compile failure.

- [ ] **Step 3: Implement**

- Add the mapping function and use it in `apply_report` for all four outcomes (keep the existing Review/Done moves).
- Add an `AtomicU64` counter to `ProactiveEngine`, increment it in `record_feedback`, expose `feedback_recorded_count`.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-ticket-worker -j 1` and `cargo test -p phoenix-proactive -j 1`.
Expected: PASS, all existing tests plus the new ones.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): feed every worker outcome back to the engine"
```

---

## Task 4: `BoardSource` contract and Kanban adapter

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/lib.rs`
- Create: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_board_source.rs`
- Modify: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/mod.rs`
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs` (around the existing `KanbanCardDispatcher` wiring at `1136-1141`)
- Test: `board.rs` (fake), `kanban_board_source.rs`

**Interfaces:**
- Consumes: `KanbanService::list_cards` (`:231`), `get_board` (`:223`), `KanbanCard` fields (`card.rs:165-203`), `KanbanBoard` columns with WIP.
- Produces (in `phoenix-proactive/src/board.rs`):

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct BoardCard {
    pub id: String,
    pub board_id: String,
    pub title: String,
    pub status: String,          // CardStatus::as_str
    pub assignee: Option<String>,
    pub priority: String,
    pub project_id: Option<String>,
    pub company_id: Option<String>,
    pub dependencies: Vec<String>,
    pub deadline: Option<String>,
    pub blocked_reason: Option<String>,
    pub evidence: Option<String>,
    pub progress: Option<f64>,
    pub created_at: String,      // RFC3339
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoardSnapshot {
    pub board_id: String,
    pub cards: Vec<BoardCard>,
    pub wip: Vec<ColumnWip>,      // ColumnWip { column_id: String, limit: Option<u32> }
}

#[async_trait::async_trait]
pub trait BoardSource: Send + Sync {
    async fn snapshot(&self, board_id: &str) -> Result<BoardSnapshot, String>;
    fn board_for_project(&self, project_id: &str) -> String {
        format!("project:{project_id}")
    }
}
```

- [ ] **Step 1: Write the failing tests**

In `board.rs`:

```rust
#[tokio::test]
async fn fake_source_returns_the_snapshot_it_was_given() {
    let card = sample_board_card("card-1", "in_progress");
    let source = FakeBoardSource::new(vec![card.clone()]);
    let snapshot = source.snapshot("project:p1").await.unwrap();
    assert_eq!(snapshot.board_id, "project:p1");
    assert_eq!(snapshot.cards, vec![card]);
    assert_eq!(source.board_for_project("p1"), "project:p1");
}

#[tokio::test]
async fn fake_source_can_report_a_read_failure() {
    let source = FakeBoardSource::failing("store offline");
    assert_eq!(source.snapshot("default").await.unwrap_err(), "store offline");
}
```

In `kanban_board_source.rs`:

```rust
#[tokio::test]
async fn maps_kanban_cards_and_column_wip_into_a_board_snapshot() {
    let kanban = test_kanban().await;  // same helper as the dispatcher tests
    let card = KanbanCard::new("card-1", "A card", CardStatus::Doing)
        .with_assignee("bot-a");
    kanban.repository().save_card("project:p1", &card).await.unwrap();
    let source = KanbanBoardSource::new(kanban.clone());
    let snapshot = source.snapshot("project:p1").await.unwrap();
    assert_eq!(snapshot.board_id, "project:p1");
    assert_eq!(snapshot.cards.len(), 1);
    assert_eq!(snapshot.cards[0].status, "in_progress");
    assert_eq!(snapshot.cards[0].assignee.as_deref(), Some("bot-a"));
}
```

(If `KanbanService` has no `repository()` accessor, use its public `create_card`/`move_card` methods exactly as the existing dispatcher tests do.)

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive board:: -j 1` and `cargo test -p phoenix-ticket-worker -j 1 kanban_board_source`.
Expected: compile failure.

- [ ] **Step 3: Implement**

- `board.rs` with the types above plus `FakeBoardSource`: `#[derive(Clone)]`, inner `Arc<tokio::sync::Mutex<Vec<BoardCard>>>`, constructors `new(cards)`, `failing(reason)`, mutator `set_cards(cards)`, and `snapshot(board_id)` returning `BoardSnapshot { board_id: board_id.into(), cards, wip: Vec::new() }` or the configured error. Keep it available to crate tests (`#[cfg(test)] pub(crate)` with a `pub(crate) use` in `lib.rs` under `cfg(test)`).
- `KanbanBoardSource::new(kanban: Arc<KanbanService>)`: `snapshot` calls `get_board` for WIP limits (`None` when the board errors - record that as a snapshot error instead) and `list_cards(board_id, None, None)` for cards; map every field; timestamps via `to_rfc3339`.
- `ProactivePlugin::with_board_source(self, source: Arc<dyn BoardSource>) -> Self` and the field in the plugin struct; wire `KanbanBoardSource::new(kanban_service.clone())` in `serve.rs`.
- Design note in `board.rs`: snapshot polling is the durable primitive; `KanbanService::subscribe` (SSE) can later short-circuit the poll, but the snapshot stays authoritative.

- [ ] **Step 4: Verify**

Run both commands from Step 2 plus `cargo check -p phoenix-cli -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): board source contract and kanban adapter"
```

---

## Task 5: Board signal kinds, identity, and stale-card detection

**Files:**
- Modify: `crates/plugins/proactive/phoenix-proactive/src/signal.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/policy.rs`
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs`
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/stale.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/engine.rs` (tick_full board pass)
- Modify: `frontend/src/lib/proactive.ts` (`PROACTIVE_SIGNAL_KINDS`)
- Test: `signal.rs`, `policy.rs`, `board_signals/stale.rs`, `engine.rs`

**Interfaces:**
- Consumes: `BoardSource`, `BoardSnapshot`, `BoardCard` (Task 4), `Signal::new` (`signal.rs:203`), `ProactiveConfig` (`policy.rs:103`), `ProactiveEngine::tick_full` (`engine.rs:483`).
- Produces:
  - `SignalKind::{CardStale, ReviewAging, BlockedSla, WipBreach, TriageNeeded}` (`card_stale`, `review_aging`, `blocked_sla`, `wip_breach`, `triage_needed`)
  - `ProactiveConfig` fields with serde defaults: `board_ids: Vec<String>` ([]), `board_stale_hours: u32` (72), `board_review_hours: u32` (24), `board_blocked_sla_hours: u32` (8), `board_deadline_hours: u32` (48), `board_wip_breach_enabled: bool` (true)
  - `board_signals::board_scope(card: &BoardCard) -> String` (project id when present, else board id)
  - `board_signals::board_signature(card: &BoardCard, condition: &str) -> String` → `format!("board:{}:{}:{}", board_scope(card), card.id, condition)`
  - `board_signals::detect_all(cards: &[BoardCard], config: &ProactiveConfig, now: DateTime<Utc>) -> Vec<Signal>`
  - `board_signals::stale::detect(cards, config, now) -> Vec<Signal>`

- [ ] **Step 1: Write the failing tests**

`signal.rs`:

```rust
#[test]
fn board_signal_kinds_round_trip_and_are_never_autonomous() {
    for (kind, name) in [
        (SignalKind::CardStale, "card_stale"),
        (SignalKind::ReviewAging, "review_aging"),
        (SignalKind::BlockedSla, "blocked_sla"),
        (SignalKind::WipBreach, "wip_breach"),
        (SignalKind::TriageNeeded, "triage_needed"),
    ] {
        assert_eq!(kind.as_str(), name);
        assert_eq!(SignalKind::parse(name), Some(kind));
        assert!(!kind.autonomous_eligible());
    }
}
```

`board_signals/stale.rs` (with a `card(...)` helper):

```rust
#[test]
fn a_card_in_progress_past_the_threshold_yields_one_stable_signal() {
    let now = Utc::now();
    let old = card("card-1", "in_progress", now - chrono::Duration::hours(73));
    let config = ProactiveConfig::default();
    let signals = detect(&[old.clone()], &config, now);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].kind, SignalKind::CardStale);
    assert_eq!(signals[0].signature, "board:default:card-1:stale");
    // Same input, same signature: dedup is by signature, not by time.
    assert_eq!(detect(&[old], &config, now)[0].signature, signals[0].signature);
}

#[test]
fn a_card_exactly_at_the_threshold_and_a_fresh_card_are_quiet() {
    let now = Utc::now();
    let config = ProactiveConfig::default();
    let boundary = card("card-2", "in_progress", now - chrono::Duration::hours(72));
    assert!(detect(&[boundary], &config, now).is_empty());
    let fresh = card("card-3", "in_progress", now - chrono::Duration::hours(1));
    assert!(detect(&[fresh], &config, now).is_empty());
}

#[test]
fn done_and_blocked_cards_are_not_stale_signals() { /* done → none; blocked is owned by blocked.rs */ }
```

Engine test (observing through `RecordingDispatcher`, whose `entries()` API already exists in `dispatch.rs:68`):

```rust
#[tokio::test]
async fn a_stale_board_card_becomes_one_card_across_two_ticks() {
    let dispatcher = Arc::new(RecordingDispatcher::new());
    let source = FakeBoardSource::new(vec![stale_card("card-1", "proj-a", 100)]);
    let engine = test_engine_with_source_and_dispatcher(source, dispatcher.clone());
    engine.tick_full(TickInput::default()).await;
    engine.tick_full(TickInput::default()).await;
    let entries = dispatcher.entries().await;
    assert_eq!(entries.len(), 1, "one logical suggestion across ticks");
    assert_eq!(entries[0].1.signature, "board:proj-a:card-1:stale");
    assert_eq!(entries[0].0.project_id.as_deref(), Some("proj-a"));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive board_signal -j 1` and `cargo test -p phoenix-proactive stale -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement**

1. Add the five kinds to `SignalKind` with `as_str`, `parse`, `default_severity` (CardStale Notable, ReviewAging Notable, BlockedSla Notable, WipBreach Info, TriageNeeded Info) and `autonomous_eligible` false (add them to the negative test list).
2. Update `PROACTIVE_SIGNAL_KINDS` in `frontend/src/lib/proactive.ts` with the five names (the contract honesty test reads `signal.rs`).
3. Add the config fields with defaults and extend the policy serde-default test.
4. `board_signals/mod.rs` with `BoardDetection` helpers, `board_scope`, `board_signature`, `detect_all` (chains the detector modules; returns an empty vec for now beyond stale).
5. `stale.rs`: parse `updated_at`; skip `done`/`blocked`; signal when `now - updated_at > board_stale_hours` (strictly greater, so the boundary is quiet); summary names the card and its age; evidence is one `EvidenceItem::new("kanban", card.id, "in <status> since <updated_at>", 0.8)`; context carries `{ "project_id": …, "board_id": …, "card_id": …, "condition": "stale" }`.
6. Engine `tick_full`: for each `board_id` in `config.board_ids`, call `board_source.snapshot(board_id)`; on `Err`, push a buffered entry `(board_unreadable, board_id, error)` and **do not** treat the board as empty; on `Ok`, run `detect_all(&snapshot.cards, &config, now)` and extend the tick signals, then store the snapshot in `board_snapshot`. Signals get `.with_owner(owner)`.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1` and `bun test tests/unit/proactive-contract-honesty.test.mjs` from `frontend/`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): board signal kinds and stale-card detection"
```

---

## Task 6: Review-aging detector

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/review.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs`
- Test: `board_signals/review.rs`

**Interfaces:**
- Consumes: `BoardCard`, `ProactiveConfig.board_review_hours`, `board_signature`.
- Produces: `board_signals::review::detect(cards: &[BoardCard], config: &ProactiveConfig, now: DateTime<Utc>) -> Vec<Signal>`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_card_stuck_in_review_past_the_threshold_signals_once_with_the_reviewer() {
    let now = Utc::now();
    let mut card = card("card-9", "review", now - chrono::Duration::hours(25));
    card.assignee = Some("reviewer-a".into());
    let signals = detect(&[card], &ProactiveConfig::default(), now);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].kind, SignalKind::ReviewAging);
    assert_eq!(signals[0].signature, "board:default:card-9:review");
    assert!(signals[0].summary.contains("reviewer-a"));
}

#[test]
fn review_boundary_and_other_columns_are_quiet() {
    let now = Utc::now();
    let config = ProactiveConfig::default();
    assert!(detect(&[card("c1", "review", now - chrono::Duration::hours(24))], &config, now).is_empty());
    assert!(detect(&[card("c2", "in_progress", now - chrono::Duration::hours(100))], &config, now).is_empty());
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive review -j 1`.
Expected: FAIL, `detect` not found.

- [ ] **Step 3: Implement** - same shape as stale: status `review`, strictly older than `board_review_hours`, signature condition `review`, evidence includes assignee, severity Notable.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): review-aging board signal"
```

---

## Task 7: Blocked-SLA detector with resolution-aware expiry

Closes PF-A2 partially and pins the P08 resolution behavior. **[Review Focus 1] [Review Focus 5]**

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/blocked.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/engine.rs` (resolution pass)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/inbox.rs` (`expire_signature`)
- Test: `board_signals/blocked.rs`, `engine.rs`, `durable_authority.rs`

**Interfaces:**
- Consumes: `ProactiveConfig.board_blocked_sla_hours`, `ProactiveCandidateRepository::expire_candidate` (Task 1), `SuggestionInbox::pending_signatures` (`inbox.rs:266`), `RecordingDispatcher` (`dispatch.rs:47`).
- Produces: `board_signals::blocked::detect(cards, config, now) -> Vec<Signal>`; engine field `board_active_signatures: RwLock<BTreeSet<String>>`; `ProactiveEngine::resolve_board_signals(&self) -> usize`; `ProactiveEngine::resolved_board_signals(&self) -> usize`; `ProactiveEngine::inbox(&self) -> Arc<SuggestionInbox>` (add only if no accessor exists today).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_blocked_card_past_sla_names_the_blocker_and_owner() {
    let now = Utc::now();
    let mut card = card("card-7", "blocked", now - chrono::Duration::hours(9));
    card.blocked_reason = Some("waiting on database migration".into());
    card.assignee = Some("dev-a".into());
    let signals = detect(&[card], &ProactiveConfig::default(), now);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].kind, SignalKind::BlockedSla);
    assert!(signals[0].summary.contains("database migration"));
    assert_eq!(signals[0].signature, "board:default:card-7:blocked");
}
```

Engine test:

```rust
#[tokio::test]
async fn unblocking_a_card_expires_its_pending_candidate() {
    let dispatcher = Arc::new(RecordingDispatcher::new());
    let source = FakeBoardSource::new(vec![blocked_card("card-7")]);
    let engine = test_engine_with_source_and_dispatcher(source.clone(), dispatcher.clone());

    engine.tick_full(TickInput::default()).await;
    assert_eq!(dispatcher.entries().await.len(), 1);

    source.set_cards(vec![done_card("card-7")]);
    engine.tick_full(TickInput::default()).await;

    assert!(!engine
        .inbox()
        .pending_signatures()
        .await
        .contains(&"board:default:card-7:blocked".to_string()));
    assert_eq!(engine.resolved_board_signals(), 1);
    assert_eq!(dispatcher.entries().await.len(), 1, "no second card");
}
```

Durable variant in `durable_authority.rs`: after the second tick the stored candidate has `status == "expired"` and `decision_reason == "condition_resolved"`.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive blocked -j 1` and `cargo test -p phoenix-proactive unblocking -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement**

- `blocked.rs`: status `blocked`, strictly older than `board_blocked_sla_hours` (from `updated_at`), summary includes the reason and assignee, signature condition `blocked`.
- `SuggestionInbox::expire_signature`: remove and return a pending card by `source_event_id` (keep the durable record untouched - the repository owns it).
- Engine resolution pass at the end of `tick_full`: for every pending signature starting with `board:` that is not in `board_active_signatures`, call `expire_candidate(owner, sig, "condition_resolved")` when a repository is attached (count successes), and always `expire_signature(sig)`. Skip when the board pass had any read error (inconclusive: never expire on a failed read).
- Expose `resolved_board_signals()` (counter).

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`, then the isolated durable test:
`powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-proactive --test durable_authority -j 1"`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): blocked-sla signal and resolution-aware expiry"
```

---

## Task 8: Deadline-window detector

Reuses the existing `SignalKind::DeadlineApproaching`.

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/deadline.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs`
- Test: `board_signals/deadline.rs`

**Interfaces:**
- Consumes: `BoardCard.deadline: Option<String>`, `ProactiveConfig.board_deadline_hours`.
- Produces: `board_signals::deadline::detect(cards, config, now) -> Vec<Signal>`; signature `board:{scope}:{card_id}:deadline:{deadline_value}` so a moved deadline is a new incident (mirrors P05).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_card_due_within_the_window_signals_with_its_deadline() {
    let now = Utc::now();
    let mut card = card("card-3", "in_progress", now);
    card.deadline = Some((now + chrono::Duration::hours(24)).to_rfc3339());
    let signals = detect(&[card], &ProactiveConfig::default(), now);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].kind, SignalKind::DeadlineApproaching);
    assert!(signals[0].signature.starts_with("board:default:card-3:deadline:"));
}

#[test]
fn date_only_deadlines_parse_at_end_of_day_and_done_cards_are_quiet() {
    let now = Utc::now();
    let mut card = card("card-4", "in_progress", now);
    card.deadline = Some((now + chrono::Duration::days(1)).format("%Y-%m-%d").to_string());
    assert_eq!(detect(&[card.clone()], &ProactiveConfig::default(), now).len(), 1);
    card.status = "done".to_string();
    assert!(detect(&[card], &ProactiveConfig::default(), now).is_empty());
}

#[test]
fn distant_and_unparseable_deadlines_are_quiet() {
    let now = Utc::now();
    let mut card = card("card-5", "in_progress", now);
    card.deadline = Some((now + chrono::Duration::days(10)).to_rfc3339());
    assert!(detect(&[card.clone()], &ProactiveConfig::default(), now).is_empty());
    card.deadline = Some("next sprint".into());
    assert!(detect(&[card], &ProactiveConfig::default(), now).is_empty());
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive deadline -j 1`.
Expected: FAIL, `detect` not found.

- [ ] **Step 3: Implement** - accept RFC3339 or `%Y-%m-%d` (treated as 23:59:59 UTC of that day); signal when `deadline - now <= board_deadline_hours` and the card is not `done`; overdue cards get `Severity::Urgent` via `with_severity`; unparseable deadlines are skipped silently (they are user text, not an error) but counted in a `tracing::debug!`.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): deadline-window board signal"
```

---

## Task 9: WIP-breach detector

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/wip.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs`
- Test: `board_signals/wip.rs`

**Interfaces:**
- Consumes: `BoardSnapshot.wip: Vec<ColumnWip>`, `ProactiveConfig.board_wip_breach_enabled`.
- Produces: `board_signals::wip::detect(snapshot: &BoardSnapshot, config: &ProactiveConfig) -> Vec<Signal>`; signature `board:{scope}:column:{column_id}:wip` (one signal per column, not per card).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_column_over_its_limit_signals_once() {
    let snapshot = snapshot_with(
        vec![card_in("in_progress", "c1"), card_in("in_progress", "c2"), card_in("in_progress", "c3")],
        vec![ColumnWip { column_id: "in_progress".into(), limit: Some(2) }],
    );
    let signals = detect(&snapshot, &ProactiveConfig::default());
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].kind, SignalKind::WipBreach);
    assert!(signals[0].summary.contains("3/2"));
}

#[test]
fn columns_without_limits_and_exact_fill_are_quiet() {
    // in_progress limit None with 5 cards → none
    // review limit Some(2) with 2 cards → none
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive wip -j 1`.
Expected: FAIL, `detect` not found.

- [ ] **Step 3: Implement** - count cards by `status` per column; only when `limit` is `Some` and `count > limit`; skip `done`; summary `"in_progress is over its WIP limit (3/2)"`; severity Info; evidence lists the card ids; one signal per breaching column.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): wip-breach board signal"
```

---

## Task 10: Project standup brief

**Files:**
- Modify: `crates/plugins/proactive/phoenix-proactive/src/brief.rs`
- Create: `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/policy.rs` (`project_standup_enabled: bool` = false, `project_standup_time: String` = `"09:00"`, `project_standup_timezone: String` = `"UTC"`)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/engine.rs` (`due_brief_kind`, `assemble_brief_inputs`)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/lib.rs`
- Test: `brief_project.rs`, `engine.rs`

**Interfaces:**
- Consumes: `brief::render` (`brief.rs:57`), `BriefInputs` (`brief.rs:36`), `BriefKind` (`brief.rs:7`), engine board snapshots (Task 5), `due_brief_kind` (`engine.rs:1237`), `assemble_brief_inputs` (`engine.rs:1269`).
- Produces:
  - `BriefKind::Project` (`"project"`)
  - `ProjectBriefMode { Standup, Status, Risk, Planning, Retro, Release }` with `as_str`/`parse`
  - `ProjectBriefInputs { mode, project_id, project_name, cards: Vec<BoardCard>, risks: Vec<ProjectRisk>, now: DateTime<Utc> }`
  - `brief_project::render(inputs: &ProjectBriefInputs) -> Brief`
  - `brief_project::project_standup_due(now: DateTime<Utc>, time: &str, timezone: &str, last_delivered_local_date: Option<&str>) -> bool`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn standup_lists_moved_stuck_and_due_cards_per_project() {
    let inputs = ProjectBriefInputs {
        mode: ProjectBriefMode::Standup,
        project_id: "p1".into(),
        project_name: "Checkout".into(),
        cards: vec![
            card_in("review", "c1"),
            stale_card("c2", 100),
            due_soon_card("c3", 12),
        ],
        risks: Vec::new(),
        now: Utc::now(),
    };
    let brief = render(&inputs);
    assert_eq!(brief.kind, BriefKind::Project);
    assert!(brief.text.contains("## Project standup - Checkout"));
    assert!(brief.text.contains("Stuck in review"));
    assert!(brief.text.contains("c3"));
}

#[test]
fn an_empty_project_standup_says_so_instead_of_inventing_work() {
    let brief = render(&empty_project(ProjectBriefMode::Standup));
    assert!(brief.text.contains("No open cards."));
}
```

Due-time tests (pure, timezone-aware; the helper resolves the IANA timezone with the same library call as the quiet-hours code at `policy.rs:373-390`):

```rust
#[test]
fn project_standup_is_due_once_per_local_day() {
    let at = |h: u32, m: u32| Utc.with_ymd_and_hms(2026, 12, 23, h, m, 0).unwrap();
    assert!(!project_standup_due(at(8, 59), "09:00", "UTC", None));
    assert!(project_standup_due(at(9, 0), "09:00", "UTC", None));
    assert!(!project_standup_due(at(9, 30), "09:00", "UTC", Some("2026-12-23")));
    assert!(project_standup_due(at(0, 10), "09:00", "UTC", Some("2026-12-22")));
}

#[test]
fn a_midnight_wrap_time_is_not_missed() {
    let at = |h: u32, m: u32| Utc.with_ymd_and_hms(2026, 12, 23, h, m, 0).unwrap();
    assert!(project_standup_due(at(23, 31), "23:30", "UTC", None));
    assert!(project_standup_due(at(0, 5), "23:30", "UTC", Some("2026-12-22")));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive project_standup -j 1`.
Expected: compile failure (`BriefKind::Project` missing).

- [ ] **Step 3: Implement**

- Extend `BriefKind` (`as_str`/`parse`) and route `BriefKind::Project` in `render` to `brief_project::render` via `inputs.project`.
- Add `BriefInputs.project: Option<ProjectBriefInputs>` (default None).
- `brief_project.rs`: mode header, project name; Standup sections: "In flight" (counts per column), "Stuck in review" (review cards older than the threshold), "Blocked" (with reasons), "Due soon" (deadline inside the window), "No open cards." when empty.
- `assemble_brief_inputs`: group the stored board snapshot cards by `project_id` (skip cards with none), build one `ProjectBriefInputs` per project with `mode = Standup`.
- `due_brief_kind`: mirror the existing once-per-day logic for Morning/Evening; add the project standup branch when enabled, calling `project_standup_due(now, &config.project_standup_time, &config.project_standup_timezone, last_delivered_local_date)`.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): project standup brief"
```

---

## Task 11: Project status draft (on-demand)

**Files:**
- Modify: `crates/plugins/proactive/phoenix-proactive/src/plugin.rs` (route registration, handler)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/router.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs` (Status mode)
- Test: `router.rs`, `brief_project.rs`

**Interfaces:**
- Consumes: `ProactiveReadiness` (`authority.rs:91`), `ProjectBriefInputs`, `brief_project::render`.
- Produces: `POST /plugins/phoenix.proactive.core/v1/project/{project_id}/status` → `200 Brief` JSON, `503` when the active engine or board source is unavailable, `404` when no cards exist for the project.

- [ ] **Step 1: Write the failing tests**

Router test (same harness as the existing mutation-gating tests):

```rust
#[tokio::test]
async fn project_status_requires_an_active_engine_and_returns_the_rendered_brief() {
    let router = test_router().await;                       // no active engine
    let response = router.oneshot(post("/project/p1/status")).await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

    let router = test_router_with_engine().await;           // fake board source with one p1 card
    let response = router.oneshot(post("/project/p1/status")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let brief: Brief = body_json(response).await;
    assert_eq!(brief.kind, BriefKind::Project);
    assert!(brief.text.contains("## Project status - Checkout"));
}
```

Pure render test for the Status mode: sections "Summary", "In flight", "Blocked", "Due soon", "Risks" and the counts match the fixture.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive project_status -j 1`.
Expected: FAIL, route not found.

- [ ] **Step 3: Implement**

- Register the route in `router.rs` (`:124-140`) and delegate to a `plugin.rs` handler that reads the active engine, returns `503` with a typed reason when inactive or without a board source, builds `ProjectBriefInputs { mode: Status, … }` from the stored snapshot filtered by `project_id`, and returns the rendered `Brief`.
- Status rendering: counts by column, blocked list with reasons, deadline list, and the risk section (empty until Task 12).

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): on-demand project status brief"
```

---

## Task 12: Delivery risk and dependency analysis

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/risk.rs`
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/dependencies.rs`
- Modify: `board_signals/mod.rs`, `brief_project.rs` (Risk mode + risk section in Standup/Status)
- Test: both new modules, `brief_project.rs`

**Interfaces:**
- Consumes: `BoardCard.dependencies`, `.deadline`, `.status`, `.updated_at`, `ProactiveConfig` thresholds.
- Produces:
  - `RiskKind { DeadlineMiss, Stalled, DependencyBlocked, OverCapacity }`
  - `ProjectRisk { card_id: String, kind: RiskKind, detail: String, severity: Severity }`
  - `risk::assess(cards: &[BoardCard], config: &ProactiveConfig, now) -> Vec<ProjectRisk>`
  - `DependencyAnalysis { chains: Vec<Vec<String>>, cycles: Vec<Vec<String>>, orphan_dependencies: Vec<String> }`
  - `dependencies::analyze(cards: &[BoardCard]) -> DependencyAnalysis`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn dependency_chains_cycles_and_orphans_are_reported() {
    // a <- b <- c, cycle x <-> y, d depends on "missing"
    let analysis = analyze(&cards);
    assert_eq!(analysis.chains[0], vec!["c", "b", "a"]);
    assert!(analysis.cycles.iter().any(|c| c.contains(&"x".to_string()) && c.contains(&"y".to_string())));
    assert_eq!(analysis.orphan_dependencies, vec!["missing"]);
}

#[test]
fn every_risk_kind_has_a_triggering_fixture() {
    let risks = assess(&fixture(), &ProactiveConfig::default(), Utc::now());
    for kind in [RiskKind::DeadlineMiss, RiskKind::Stalled, RiskKind::DependencyBlocked, RiskKind::OverCapacity] {
        assert!(risks.iter().any(|r| r.kind == kind), "{kind:?} not detected");
    }
}

#[test]
fn deadline_risk_reports_the_projection_against_the_deadline() {
    // 6 open cards; 2 done cards in the last 14 days (≈0.14/day) → ~42 days projected,
    // deadline in 5 days.
    let risks = assess(&fixture_with_throughput(), &ProactiveConfig::default(), Utc::now());
    assert!(risks
        .iter()
        .any(|r| r.kind == RiskKind::DeadlineMiss && r.detail.contains("projected")));
}

#[test]
fn the_risk_brief_ranks_severity_first() {
    let brief = render(&risk_inputs());
    assert!(brief.text.find("Urgent").unwrap() < brief.text.find("Notable").unwrap());
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive risk -j 1` and `cargo test -p phoenix-proactive dependencies -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement**

- `dependencies.rs`: bounded DFS over the card id → dependencies map; chains sorted longest first; cycles reported once (canonical rotation); dependencies naming a card not on the board are orphans. Cap output (32 chains, 16 cycles) to bound memory.
- `risk.rs`: DeadlineMiss (deadline inside the window or overdue, not done; detail reports the projection: `open_cards / throughput` where throughput is done cards per day over the last 14 days, floored at 0.1); Stalled (in_progress older than stale threshold); DependencyBlocked (depends on a card that is not done or is missing); OverCapacity (column over WIP - reuse the wip counts). Sort by severity then card id.
- Render the risk list in Risk mode and as a "Risks" section in Standup/Status.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): project delivery risk and dependency analysis"
```

---

## Task 13: Planning, retro and release-readiness briefs

**Files:**
- Modify: `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs`
- Test: `brief_project.rs`

**Interfaces:**
- Consumes: `BoardCard` fields (`priority`, `status`, `blocked_reason`, `history`, `acceptance`, `evidence`, `tests`), `BoardSnapshot.wip`.
- Produces: `ProjectBriefMode::{Planning, Retro, Release}` rendering; helper structs `CycleProposal`, `RetroSummary`, `ReleaseReadiness` in `brief_project.rs`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn planning_proposes_backlog_items_up_to_capacity() {
    let brief = render(&planning_inputs(/* capacity 2, backlog of 3 */));
    assert!(brief.text.contains("Proposed for the next cycle (2)"));
    assert!(brief.text.contains("Over capacity: 1"));
}

#[test]
fn retro_counts_repeated_blockers_and_names_actions() {
    let brief = render(&retro_inputs(/* two cards blocked on "db migration" */));
    assert!(brief.text.contains("db migration x2"));
    assert!(brief.text.contains("## Actions"));
}

#[test]
fn release_readiness_refuses_when_done_cards_lack_evidence() {
    let brief = render(&release_inputs(/* one done card without evidence */));
    assert!(brief.text.contains("NOT READY"));
    assert!(brief.text.contains("missing evidence"));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive planning retro release -j 1`.
Expected: FAIL on the missing modes.

- [ ] **Step 3: Implement**

- Planning: backlog cards sorted by (priority desc, deadline asc, updated_at asc), capacity = sum of finite WIP limits or `max_items_per_day`; list selected and overflow.
- Retro: window = cards updated within `14 days` (constant `RETRO_WINDOW_DAYS`); counts created/completed/blocked/open; top blocked reasons from `blocked_reason` and history entries starting with "Blocked:"; actions: "split <card> (blocked N times)", "review stale <card>".
- Release: NOT READY when any done card has no `evidence`/`acceptance`, any card is blocked, any card sits in Testing/Approval, or any card has a non-empty `tests` field that is not a pass marker. Report each list.
- All three reuse the `BriefKind::Project` mode plumbing from Task 10.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): planning, retro and release-readiness project briefs"
```

---

## Task 14: Spec draft from related cards

Covers PF-B4 without a model call: a deterministic specification skeleton assembled from the project's open cards. A model-assisted draft is a follow-up that must use the existing `ModelCall` path.

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/spec_draft.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/plugin.rs` (route handler)
- Modify: `crates/plugins/proactive/phoenix-proactive/src/router.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/lib.rs`
- Test: `spec_draft.rs`, `router.rs`

**Interfaces:**
- Consumes: `BoardCard` (Task 4), the stored board snapshot (Task 5), the active-engine route pattern from Task 11.
- Produces:
  - `SpecDraft { project_id: String, title: String, sections: Vec<SpecSection>, source_cards: Vec<String> }`
  - `SpecSection { heading: String, items: Vec<String> }`
  - `spec_draft::draft(project_id: &str, cards: &[BoardCard]) -> SpecDraft`
  - `POST /plugins/phoenix.proactive.core/v1/project/{project_id}/spec-draft` → `200 SpecDraft`, `503` when the engine or board source is inactive, `404` when the project has no open cards.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn spec_sections_come_from_open_cards_only() {
    let cards = vec![
        open_card("c1", "Checkout retries", "high", Some("waiting on payment provider")),
        open_card("c2", "Refund flow", "medium", Some("needs compliance review")),
        done_card("c3", "Old work"),
    ];
    let draft = draft("p1", &cards);
    assert_eq!(draft.title, "Checkout retries");
    assert_eq!(draft.source_cards, vec!["c1", "c2"]);
    let headings: Vec<_> = draft.sections.iter().map(|s| s.heading.as_str()).collect();
    assert_eq!(headings, vec!["Goals", "Open questions", "Acceptance criteria"]);
    assert!(draft.sections[1].items.iter().any(|i| i.contains("payment provider")));
}

#[test]
fn an_empty_backlog_drafts_no_goals() {
    let draft = draft("p1", &[]);
    assert_eq!(draft.title, "Project p1 specification");
    assert!(draft.sections.iter().all(|s| s.items.is_empty()));
}
```

Router test:

```rust
#[tokio::test]
async fn spec_draft_requires_an_active_engine_and_cards() {
    let router = test_router().await;
    assert_eq!(router.oneshot(post("/project/p1/spec-draft")).await.unwrap().status(), StatusCode::SERVICE_UNAVAILABLE);

    let router = test_router_with_engine().await; // project p1 has cards
    let response = router.oneshot(post("/project/p1/spec-draft")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let draft: SpecDraft = body_json(response).await;
    assert!(!draft.source_cards.is_empty());

    let router = test_router_with_engine_and_no_cards().await;
    assert_eq!(router.oneshot(post("/project/none/spec-draft")).await.unwrap().status(), StatusCode::NOT_FOUND);
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive spec -j 1`.
Expected: compile failure (`SpecDraft` missing).

- [ ] **Step 3: Implement**

- `draft`: keep open cards (not done), sort by priority (urgent > high > medium > low) then id; title is the highest-priority card's title or `Project {project_id} specification`; sections are always the three headings in order: Goals (top 5 open titles), Open questions (blocked reasons, then cards without `acceptance`), Acceptance criteria (`acceptance` values); `source_cards` lists the open card ids in the same order.
- Route handler in `plugin.rs` mirroring Task 11's status handler, filtering the stored snapshot by `project_id`.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): project spec draft from open cards"
```

---

## Task 15: Frontend project filter and status view

**Files:**
- Modify: `frontend/src/lib/proactive.ts`
- Modify: `frontend/src/components/sections/ProactiveSection.tsx`
- Modify: `frontend/tests/unit/proactive-contract-honesty.test.mjs`
- Create: `frontend/tests/unit/proactive-project-scope.test.mjs`

**Interfaces:**
- Consumes: `/api/proactive/candidates?project_id=`, `POST /plugins/phoenix.proactive.core/v1/project/{id}/status` (Task 11), candidate `project_id` (Task 1).
- Produces:
  - `fetchCandidates(status, limit, projectId?: string)` (query param omitted when undefined)
  - `fetchProjectStatus(projectId: string): Promise<Brief>`
  - `ProactiveCandidate.project_id?: string | null` in the TS types
  - A `Project` select in the Agenda tab with `All projects` default, options from distinct candidate project ids, and a `Project status` button per selected project rendering the brief text.

- [ ] **Step 1: Write the failing test**

```js
// proactive-project-scope.test.mjs
test('the project filter is sent only when selected', async () => {
  const calls = [];
  globalThis.fetch = async (url) => { calls.push(String(url)); return okJson({ data: [] }); };
  await fetchCandidates('proposed', 50);
  await fetchCandidates('proposed', 50, 'p1');
  assert.equal(calls[0].includes('project_id'), false);
  assert.match(calls[1], /project_id=p1/);
});

test('project status failure rejects instead of rendering an empty brief', async () => {
  globalThis.fetch = async () => new Response('nope', { status: 503 });
  await assert.rejects(() => fetchProjectStatus('p1'));
});
```

Extend the contract honesty test to assert `fetchProjectStatus` posts to the exact route string from `router.rs`.

- [ ] **Step 2: Run and verify failure**

Run from `frontend/`: `bun test tests/unit/proactive-project-scope.test.mjs`.
Expected: FAIL, exports missing.

- [ ] **Step 3: Implement** - the client functions (reject on non-OK, never fabricate `Brief`), the project select and the status panel (loading / error / text states), keeping absent values `null` rather than zero.

- [ ] **Step 4: Verify**

Run from `frontend/`: `bun test tests/unit/proactive-project-scope.test.mjs tests/unit/proactive-contract-honesty.test.mjs tests/unit/proactive-status-honesty.test.mjs` and `bun run typecheck`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(frontend): project filter and project status in the proactive workspace"
```

---

## Task 16: Configuration, documentation and full verification

**Files:**
- Modify: `phoenix.toml.example`
- Modify: `docs/architecture/PROACTIVE_ENGINE.md`
- Modify: `docs/FEATURE_MATRIX.md`
- Modify: `PROACTIVE_FEATURES_ANALYSIS.md` (append verification notes and the new trial definitions)
- Test: the full gate matrix below

- [ ] **Step 1: Add the documented configuration example**

In `phoenix.toml.example`, next to the other plugin example:

```toml
# Proactive engine. watch_board_ids is the ONLY board scope: empty means no
# board is watched. Use "project_board" and "company:<id>" scoped board ids
# as the project/company views appear on the Kanban board.
[plugins."phoenix.proactive.core"]
enabled = true
order = 0
grants = []
accessible_services = []
[plugins."phoenix.proactive.core".settings]
enabled = true
tick_seconds = 20
attention_budget = 12
signal_batch_limit = 20
watch_board_ids = ["default"]
board_stale_hours = 72
board_review_hours = 24
board_blocked_sla_hours = 8
board_deadline_hours = 48
board_wip_breach_enabled = true
project_standup_enabled = false
project_standup_time = "09:00"
```

- [ ] **Step 2: Fix the documentation truth**

`PROACTIVE_ENGINE.md`: remove the in-memory-inbox claim (the repository is authoritative, memory is a cache), update the test count from the real run, describe `BoardSource`, board signals, project briefs and the resolution pass. `FEATURE_MATRIX.md`: correct the proactive row.

- [ ] **Step 3: Define the new trials**

Append to `PROACTIVE_FEATURES_ANALYSIS.md` under a new "Part IV - Project proactive trials" heading, following the P01-P12 style:

- P13 stale card: a card idle past the threshold yields one suggestion; resolving it expires the candidate.
- P14 review aging: one suggestion per card, no repeat while pending.
- P15 blocked SLA: blocked card yields a suggestion naming owner and reason; unblocking expires it; re-blocking is a new incident.
- P16 WIP breach: one signal per column, not per card; no repeat while over the limit.
- P17 project standup: delivered once per day at the configured local time across a DST change; a failed board read delivers no "all clear".
- P18 project status: on-demand route returns the same numbers as the board; a project with no cards returns 404, not an empty success.
- P19 cross-project move: a card moved from project A to B does not keep A's candidate alive and does not deliver to A's filter.
- P20 dispatch restart: kill the host between card creation and the dispatch marker; restart yields one card.

- [ ] **Step 4: Run the full strict matrix and record the exact results**

```powershell
$env:CARGO_BUILD_WARNINGS = "deny"
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
cargo test -p phoenix-proactive -j 1
cargo test -p phoenix-ticket-worker -j 1
cargo test -p phoenix-api-cognitive -j 1
```

Then the isolated DB suites:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-proactive --test durable_authority -j 1"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-storage-surrealdb -j 1 proactive"
```

And the frontend:

```powershell
cd frontend
bun run typecheck
bun test tests/unit
```

Record in `PROACTIVE_FEATURES_ANALYSIS.md`: revision + local changes, every command, exit code and test counts. Mark P13-P20 trials NOT RUN or BLOCKED (with the reason) unless actually executed against a running gateway - never count an unrun case as passed.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "docs(proactive): project proactive configuration, trials and verification"
```

---

## Execution Handoff

Plan complete and saved to `docs/superpowers/plans/2026-12-23-project-proactive.md`.

Recommended execution: **Subagent-driven** - the tasks share interfaces across crates (candidate contract → board source → detectors → briefs), so a fresh reviewer per task catches interface drift early, and Task 2/Task 7 need isolated-store runs that should be serialized.
