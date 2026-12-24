# Board-Aware Proactive Features Implementation Plan (Advanced)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Phoenix proactive *from the Kanban board itself*: react to real board events, triage new cards, deduplicate and groom work, harden the agent-assignment loop, produce flow-aware board digests, and expose board-scoped suggestions in the UI.

**Architecture:** Everything lives in plugin crates. `phoenix-proactive` owns the board event vocabulary, pure detectors, the digest renderer and the engine loop; `phoenix-kanban` supplies `BoardEvent`s through its existing broadcast channel and `KanbanService`; `phoenix-ticket-worker` owns the adapters (`BoardEventSource`, worker retry/WIP logic); the host only wires them. This plan is the board-layer sibling of `2026-12-23-project-proactive.md` and reuses its `BoardSource`/`BoardCard`/`board_signals` foundation.

**Tech Stack:** Rust workspace crates (`phoenix-proactive`, `phoenix-kanban`, `phoenix-ticket-worker`, `phoenix-api-cognitive`, storage repos), Tokio broadcast channels, SurrealDB (external server only), React/TypeScript + Bun tests.

**Spec:** `PROACTIVE_FEATURES_ANALYSIS.md` (PF-A board catalog, B3/B4/B6 loop breaks) and the sibling plan `docs/superpowers/plans/2026-12-23-project-proactive.md`.

**Prerequisite:** the project plan's Tasks 1-13 landed (BoardSource + Kanban adapter, board signal kinds, stale/review/blocked/deadline/WIP detectors, resolution-aware expiry, project briefs). If it has not, run it first - this plan extends the same `board_signals` registry, `brief_project.rs` modes and candidate contract.

**Starting revision:** re-check `git status --short` and `git rev-parse HEAD`; renumber schema migrations against the current head (the project plan already consumed numbers past 0124).

**Non-goals:** PR/commit linkage (PF-A6) needs a card-linkage contract shared with the SCM integration and belongs to the superagent/integrations plan; meeting→cards (A8) and customer-feedback intake (A9) are intake pipelines, not board features. Triage stays suggestion-only (no auto-apply), and duplicate *merge* stays a suggestion (no board mutation) until a `BoardWriter` contract exists.

---

## Global Constraints

- External SurrealDB server only. Never add or enable `kv-mem`, `kv-surrealkv`, `embedded-db` or a `mem://` endpoint. DB-backed tests run through `powershell/tests/Run-IsolatedDbTests.ps1`, never against the operator store.
- No `#[allow]`/`#[expect]`, no lowering lint levels, no `unsafe`, no `unwrap()`/`expect()`/`panic!`/`todo!` in production paths. Typed errors with actionable context; no swallowed fallible results (`let _ =`).
- Plugin-only backend architecture: feature behavior in plugin crates; the host only composes. No parallel registries; use the canonical plugin SDK/contracts.
- One source of truth for settings; typed configuration; no unexplained hardcoding.
- `phoenix.toml`, `operator.toml`, `.env` are read-only. `phoenix.toml.example` may be edited.
- Rust gates, one Cargo command at a time, `CARGO_TARGET_DIR=C:\phx-t` on this host, `-j 1`, `CARGO_BUILD_WARNINGS=deny` for the workspace gate; `cargo clippy -- -D warnings`; `RUSTDOCFLAGS=-D warnings cargo doc`; CLI no-default check.
- Frontend gates: `bun run typecheck` and `bun test tests/unit/<file>` from `frontend/`. No `@ts-ignore`, `as any`, non-null `!` or `eslint-disable`.
- Test counts are asserted. A filter matching nothing is a failure, not a pass.
- No commits are authorized by this plan. Commit steps run only if the operator authorizes local commits at execution time; never push.
- Do not regress the project plan's detectors or tests: extend `board_signals/mod.rs`, never fork its registry.

## Review Focus

1. **Reconnect replay storm** - after a board stream reconnect, the broadcast backlog must not emit a storm: events older than `board_event_max_age_seconds` are dropped and events for the same card/status coalesce into one signal.
2. **Self-trigger loop** - board events caused by the proactive agent or ticket worker (`actor` = `phoenix.proactive` / the worker bot) must never produce new proactive signals or cards (the P12 loop).
3. **False reopen** - completion hygiene may only reopen a card when it names a specific missing criterion (acceptance, evidence, open dependency); never on a heuristic.
4. **Dedup identity** - duplicate groups use sorted card ids so the signature is stable across ticks and restarts; when a group splits, the old candidate expires instead of lingering.
5. **WIP-aware claiming** - the worker must never claim past a column's WIP limit, and a full column must leave the card Ready (not Blocked) for a later tick.

Each line is pinned by a test in the owning task (noted as `[Review Focus N]`).

---

## File Structure

**Created**

| File | Responsibility |
|---|---|
| `crates/plugins/proactive/phoenix-proactive/src/board_events.rs` | `BoardEventView`, `BoardEventSource` trait, event→signal translation and coalescing |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/triage.rs` | Triage suggestions for new cards |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/duplicates.rs` | Duplicate-group detection |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/hygiene.rs` | Completion hygiene checks |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/grooming.rs` | Backlog grooming signals |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/dependency_ready.rs` | Dependency-ready / missing-dependency signals |
| `crates/plugins/proactive/phoenix-proactive/src/board_flow.rs` | Flow summary (throughput, cycle time, aging) from metrics history + cards |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_event_source.rs` | `KanbanEventSource` over the board broadcast channel |
| `frontend/src/components/kanban/BoardSuggestionsPanel.tsx` | Board-scoped proactive suggestions + flow chart |
| `frontend/tests/unit/board-proactive-suggestions.test.mjs` | Frontend contract test |

**Modified**

| File | Change |
|---|---|
| `crates/plugins/proactive/phoenix-proactive/src/engine.rs` | Drain board events, grooming/triage/hygiene/dependency snapshot passes, flow summary in briefs |
| `crates/plugins/proactive/phoenix-proactive/src/policy.rs` | Event, triage, grooming, hygiene, digest settings |
| `crates/plugins/proactive/phoenix-proactive/src/board_signals/mod.rs` | Register the new detectors |
| `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs` | `BoardDigest` mode and sections |
| `crates/plugins/proactive/phoenix-proactive/src/plugin.rs` | `with_board_event_source`, trigger registration, settings |
| `crates/plugins/proactive/phoenix-proactive/src/lib.rs` | Re-exports |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/worker_loop.rs` | Retry budget, WIP-aware claim, priority ordering |
| `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/mod.rs` | Module wiring |
| `crates/hosts/phoenix-cli/src/server/serve.rs` | Wire `KanbanEventSource` |
| `crates/platform/storage/phoenix-storage-contracts/src/contracts/proactive_candidates.rs` | Per-kind metrics map |
| `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs` | Per-kind metrics aggregation |
| `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs` | Metrics JSON additions |
| `frontend/src/components/sections/KanbanSection.tsx` | Mount the suggestions panel and flow chart |
| `frontend/src/lib/kanban.ts`, `frontend/src/lib/proactive.ts` | Client calls |
| `phoenix.toml.example`, `docs/architecture/PROACTIVE_ENGINE.md`, `docs/FEATURE_MATRIX.md` | Settings, corrections, feature status |
| `PROACTIVE_FEATURES_ANALYSIS.md` | Board trials P21-P28 and verification notes |

---

## Task 1: Event-driven board triggers

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_events.rs`
- Create: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_event_source.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/{engine.rs,policy.rs,plugin.rs,lib.rs}`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/board.rs` (extend `BoardCard` with `acceptance` and `estimate_hours`)
- Modify: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/kanban_board_source.rs` (map the two new fields)
- Modify: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/mod.rs`
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs` (next to `with_board_source`)
- Test: `board_events.rs`, `engine.rs`, `kanban_event_source.rs`, `kanban_board_source.rs`

**Interfaces:**
- Consumes: `KanbanService::subscribe()` returning `broadcast::Receiver<BoardEvent>` (`kanban_service.rs:210`), `BoardEvent` fields (`domain/events.rs:5-22`), `Signal::new` (`signal.rs:203`), `ProactiveConfig` (`policy.rs:103`), `TriggerRegistration`/`TriggerFamily::StateTransition` (`trigger.rs:167,52`).
- Produces:
  - `BoardEventView { id: String, board_id: String, event_type: String, card_id: Option<String>, from_status: Option<String>, to_status: Option<String>, actor: String, payload: serde_json::Value, timestamp: DateTime<Utc> }`
  - `#[async_trait] pub trait BoardEventSource: Send + Sync { async fn next_event(&self) -> Result<Option<BoardEventView>, String>; }`
  - `pub fn translate(event: &BoardEventView, config: &ProactiveConfig) -> Option<Signal>` - only when a `card_moved` event, or a `card_updated` event whose `from_status`/`to_status` differ, moves a card *into* `review` (`ReviewAging`), `approval` (`ApprovalWaiting`) or `blocked` (`BlockedSla`); signature `board:{scope}:{card_id}:transition:{to_status}`; events from `phoenix.proactive` or the worker bot actor are dropped.
  - `ProactiveConfig` fields: `board_events_enabled: bool` (true), `board_event_batch_limit: usize` (50), `board_event_max_age_seconds: u64` (300), `board_event_debounce_seconds: u64` (30).
  - `ProactiveEngine::ingest_board_events(&self, events: Vec<BoardEventView>) -> usize` (coalesces by `(board_id, card_id, to_status)`, keeps the newest, drops events older than the max age).
  - `ProactivePlugin::with_board_event_source(self, source: Arc<dyn BoardEventSource>) -> Self`.
  - `KanbanEventSource::new(kanban: Arc<KanbanService>)`.
  - `BoardCard` gains `acceptance: Option<String>` and `estimate_hours: Option<f64>` (serde default), mapped from `KanbanCard` in `KanbanBoardSource`, so the hygiene and grooming detectors can consume them. Update every `BoardCard` literal in the crate and assert both fields in the adapter mapping test.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_card_move_translates_to_one_transition_signal() {
    let signal = translate(&moved("card-1", "ready", "review", "alice"), &ProactiveConfig::default())
        .expect("review transition is a signal");
    assert_eq!(signal.kind, SignalKind::ReviewAging);
    assert_eq!(signal.signature, "board:default:card-1:transition:review");
    assert_eq!(signal.context["from_status"], "ready");
    assert_eq!(signal.context["card_id"], "card-1");
}

#[test]
fn moves_to_approval_and_blocked_map_to_their_kinds() {
    let config = ProactiveConfig::default();
    assert_eq!(translate(&moved("c", "review", "approval", "a"), &config).unwrap().kind, SignalKind::ApprovalWaiting);
    assert_eq!(translate(&moved("c", "in_progress", "blocked", "a"), &config).unwrap().kind, SignalKind::BlockedSla);
}

#[test]
fn agent_actor_events_are_never_signals() {
    let config = ProactiveConfig::default();
    assert!(translate(&moved("card-1", "ready", "review", "phoenix.proactive"), &config).is_none());
    assert!(translate(&moved("card-1", "ready", "review", "phoenix.bot.worker"), &config).is_none());
}

#[test]
fn stale_replayed_events_are_dropped_and_duplicates_coalesce() {
    let now = Utc::now();
    let old = moved_at("card-1", "ready", "review", "alice", now - chrono::Duration::seconds(301));
    let fresh = moved_at("card-1", "ready", "review", "alice", now);
    let engine = test_engine();
    assert_eq!(engine.ingest_board_events(vec![old, fresh.clone(), fresh]), 1);
}
```

`moved`/`moved_at` build a `BoardEventView` with `event_type: "card_moved"` (use the exact string the Kanban service publishes - read `kanban_service.rs`, do not invent it).

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive board_event -j 1` with `CARGO_TARGET_DIR=C:\phx-t`.
Expected: compile failure (`BoardEventView`, `translate`, `ingest_board_events` missing).

- [ ] **Step 3: Implement**

- `board_events.rs`: the types above; `translate` maps only the three transitions, sets `Severity` from the target kind, attaches owner-independent context, and drops agent actors (compare against the actor constants used by `serve.rs` for the dispatcher and worker - read them, do not hardcode a second spelling).
- Coalescing: a `BTreeMap<(String, String, String), BoardEventView>` keyed by board/card/to_status, newest wins; events older than the max age are dropped and counted in a `tracing::debug!`.
- Engine: optional `board_event_source`; in `tick_full`, drain up to `board_event_batch_limit` events (non-blocking `next_event`), translate, and extend the tick signals before the gate. A source error is buffered/logged like a board read error - never fatal.
- `KanbanEventSource` holds the receiver in a `tokio::sync::Mutex` and maps `RecvError::Lagged(n)` to `Ok(None)` after a `tracing::warn!` (the snapshot pass remains authoritative), `Closed` to `Ok(None)`, and `BoardEvent` to `BoardEventView`.
- Plugin start registers `TriggerRegistration::new("kanban-board-events", TriggerFamily::StateTransition, "kanban card transitions", &[ProposalKind::OpenThread, ProposalKind::ShowBrief], true)` in the engine's existing trigger registry (`ProactiveEngine::register_trigger`; the plugin has no registry of its own - do not create one).
- `serve.rs` wires `KanbanEventSource::new(kanban_service.clone())` next to `with_board_source`.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1` and `cargo test -p phoenix-ticket-worker -j 1`, then `cargo check -p phoenix-cli -j 1`.
Expected: PASS; the existing suite counts do not shrink.

- [ ] **Step 5: Commit** (only when local commits are authorized)

```bash
git commit -am "feat(proactive): event-driven kanban board triggers"
```

---

## Task 2: Triage intelligence for new cards

Suggestion-only (no auto-apply in this plan): the recommendation card carries the evidence and the human or worker applies it.

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/triage.rs`
- Modify: `board_signals/mod.rs`, `policy.rs` (`triage_window_minutes: u32` = 60), `engine.rs` (triage snapshot pass)
- Test: `triage.rs`, `engine.rs`

**Interfaces:**
- Consumes: `BoardCard`, `BoardSnapshot`, `board_signature`, `SignalKind::TriageNeeded` (from the project plan's Task 5).
- Produces:
  - `TriageContext { roster: Vec<String>, project_ids: Vec<String>, recent_cards: Vec<BoardCard> }`
  - `TriageSuggestion { assignee: Option<String>, priority: Option<String>, project_id: Option<String>, duplicates: Vec<String>, confidence: f64 }`
  - `triage::suggest(card: &BoardCard, context: &TriageContext) -> TriageSuggestion`
  - `triage::detect(cards: &[BoardCard], context: &TriageContext, config: &ProactiveConfig, now) -> Vec<Signal>`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_new_unassigned_card_gets_the_owner_of_its_closest_recent_card() {
    let new_card = card("new", "todo", Utc::now());
    let context = TriageContext {
        roster: vec!["alice".into(), "bob".into()],
        project_ids: vec!["p1".into()],
        recent_cards: vec![
            assigned_card("old-1", "alice", "checkout", &["src/checkout.rs"]),
            assigned_card("old-2", "bob", "billing", &["src/billing.rs"]),
        ],
    };
    let suggestion = suggest(&new_card_with_title("checkout retry"), &context);
    assert_eq!(suggestion.assignee.as_deref(), Some("alice"));
    assert!(suggestion.confidence > 0.5);
}

#[test]
fn only_cards_inside_the_triage_window_signal_once() {
    let now = Utc::now();
    let config = ProactiveConfig::default();
    let fresh = card_created("c1", now - chrono::Duration::minutes(10));
    let old = card_created("c2", now - chrono::Duration::hours(3));
    let signals = detect(&[fresh, old], &TriageContext::default(), &config, now);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].signature, "board:default:c1:triage");
    assert_eq!(signals[0].kind, SignalKind::TriageNeeded);
}

#[test]
fn an_assigned_card_needs_no_triage() {
    let now = Utc::now();
    let mut assigned = card_created("c9", now - chrono::Duration::minutes(5));
    assigned.assignee = Some("alice".into());
    assert!(detect(&[assigned], &TriageContext::default(), &ProactiveConfig::default(), now).is_empty());
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive triage -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement**

- Assignee: token overlap between the new card's title/description and recent cards; the roster member who owns the most similar cards wins; no roster match → None.
- Priority: the mode (most common) priority among similar cards; project: the board scope's project when the board id is `project:<id>`, else the most common project among similar cards.
- Duplicates: recent open cards with title-token Jaccard ≥ 0.6 (max 3).
- Confidence: `0.4 + 0.1 * overlapping_terms` clamped to 1.0, `0.0` when nothing matched.
- `detect`: only unassigned cards created within `triage_window_minutes`, signature `...:triage`, evidence names the suggested assignee and duplicate ids.
- Engine: run `detect` over each board snapshot after the main `detect_all` pass (needs roster + recent cards; the roster comes from `BoardCard.assignee` values already on the board, so no new cross-plugin dependency).
- Frontend `PROACTIVE_SIGNAL_KINDS` already contains `triage_needed` from the project plan.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): triage suggestions for new kanban cards"
```

---

## Task 3: Duplicate detection across open cards

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/duplicates.rs`
- Modify: `board_signals/mod.rs`, `engine.rs`
- Test: `duplicates.rs`

**Interfaces:**
- Consumes: `BoardCard` (title, description, project_id, status, dependencies), `board_signature`.
- Produces:
  - `DuplicateGroup { card_ids: Vec<String>, similarity: f64, shared_terms: Vec<String> }`
  - `duplicates::find(cards: &[BoardCard]) -> Vec<DuplicateGroup>` (only open cards, same project, token Jaccard on title+description ≥ 0.55, transitive grouping, max 10 groups)
  - `duplicates::detect(cards, config, now) -> Vec<Signal>` with signature `board:{scope}:dup:{sorted_ids joined by +}`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn near_identical_open_cards_group_with_a_stable_signature() {
    let cards = vec![
        open_card("a", "Login fails on Safari"),
        open_card("b", "Safari login failure"),
        open_card("c", "Invoice export is slow"),
    ];
    let groups = find(&cards);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].card_ids, vec!["a", "b"]);
    let first = detect(&cards, &ProactiveConfig::default(), Utc::now());
    let second = detect(&cards, &ProactiveConfig::default(), Utc::now());
    assert_eq!(first[0].signature, second[0].signature); // sorted ids, not order of appearance
    assert!(first[0].signature.contains("dup:a+b"));
}

#[test]
fn done_cards_and_cross_project_pairs_never_group() {
    let mut done = open_card("d", "Login fails on Safari");
    done.status = "done".into();
    assert!(find(&[open_card("a", "Login fails on Safari"), done]).is_empty());

    let mut other = open_card("b", "Login fails on Safari");
    other.project_id = Some("p2".into());
    let mut first = open_card("a", "Login fails on Safari");
    first.project_id = Some("p1".into());
    assert!(find(&[first, other]).is_empty());
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive duplicate -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement** - lowercase alphanumeric tokens (drop stop words), Jaccard, union-find grouping, sorted ids inside each group and groups sorted by their first id. Signature condition `dup:a+b`. Severity Info. Evidence lists each card id and the shared terms. Resolution: when the group splits, the old signature disappears and the project plan's resolution pass expires it (no new code needed - assert it in a test).

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): duplicate detection across open kanban cards"
```

---

## Task 4: Completion hygiene on done cards

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/hygiene.rs`
- Modify: `board_signals/mod.rs`, `policy.rs` (`hygiene_window_minutes: u32` = 60), `engine.rs`
- Test: `hygiene.rs`

**Interfaces:**
- Consumes: `BoardCard` (`status`, `acceptance`, `evidence`, `dependencies`, `updated_at`), `board_signature`.
- Produces:
  - `HygieneIssue { kind: HygieneKind, detail: String }` with `HygieneKind { MissingAcceptance, MissingEvidence, OpenDependency }`
  - `hygiene::check(card: &BoardCard, cards: &[BoardCard]) -> Vec<HygieneIssue>`
  - `hygiene::detect(cards, config, now) -> Vec<Signal>` - only cards in `done` whose `updated_at` is inside `hygiene_window_minutes`, signature `board:{scope}:{card}:hygiene:{kind}`, `SignalKind::Custom` with `context.condition = "hygiene"` and the issue named in the summary.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_done_card_without_evidence_names_the_missing_criterion() {
    let done = done_card("d1", /* acceptance */ Some("works"), /* evidence */ None);
    let issues = check(&done, &[done.clone()]);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].kind, HygieneKind::MissingEvidence);
    let signals = detect(&[done], &ProactiveConfig::default(), Utc::now());
    assert_eq!(signals.len(), 1);
    assert!(signals[0].summary.contains("evidence"));
}

#[test]
fn a_done_card_with_an_open_dependency_is_flagged() {
    let mut done = done_card("d2", Some("works"), Some("tests pass"));
    done.dependencies = vec!["blocker".into()];
    let blocker = card("blocker", "in_progress", Utc::now());
    assert!(check(&done, &[done.clone(), blocker]).iter().any(|i| i.kind == HygieneKind::OpenDependency));
}

#[test]
fn a_clean_done_card_and_an_old_done_card_are_quiet() {
    let now = Utc::now();
    let clean = done_card("d3", Some("works"), Some("tests pass"));
    assert!(check(&clean, &[clean.clone()]).is_empty());
    assert!(detect(&[clean], &ProactiveConfig::default(), now).is_empty());

    let mut old = done_card("d4", Some("works"), None);
    old.updated_at = (now - chrono::Duration::hours(3)).to_rfc3339();
    assert!(detect(&[old], &ProactiveConfig::default(), now).is_empty());
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive hygiene -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement** - `check` returns one issue per missing criterion (acceptance text empty, evidence empty, any dependency not in `done`). `detect` emits one signal per (card, issue kind); the summary states exactly what is missing (`"Done card 'X' has no evidence recorded"`), and never reopens or mutates the card itself.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): completion hygiene signals for done cards"
```

---

## Task 5: Agent-assignment loop hardening

**Files:**
- Modify: `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/worker_loop.rs`
- Modify: `crates/plugins/proactive/phoenix-proactive/src/board_events.rs` (agent-actor exclusion constants, if not already shared)
- Test: `worker_loop.rs` tests

**Interfaces:**
- Consumes: `KanbanService::wip_limits` (`kanban_service.rs:774`), `KanbanCard.evidence`, `WorkerOutcome`, `apply_report` (`worker_loop.rs:185-315`).
- Produces:
  - `TicketWorkerConfig` field `max_attempts: u32` (3).
  - `pub fn claim_priority(card: &KanbanCard) -> (u8, Option<String>, String)` - priority rank (urgent first), deadline, card id - used to order Ready cards.
  - `TicketWorker::claim_next` refuses a column whose WIP limit is reached (returns `Ok(None)` and logs once at debug level).
  - Failed reports record `attempt: N` in card evidence and requeue to `ready` while `N < max_attempts`, then park in `blocked` with `"failed after 3 attempts: …"`.

- [ ] **Step 1: Write the failing tests**

```rust
#[tokio::test]
async fn a_failed_ticket_is_retried_then_parked_after_the_budget() {
    // executor always Failed, board ready card
    for attempt in 1..=3 {
        worker.work_next().await.unwrap();
        let card = kanban.get_card("c1").await.unwrap();
        if attempt < 3 {
            assert_eq!(card.status, CardStatus::Ready);
            assert!(card.evidence.as_deref().unwrap().contains(&format!("attempt: {attempt}")));
        } else {
            assert_eq!(card.status, CardStatus::Blocked);
            assert!(card.blocked_reason.as_deref().unwrap().contains("failed after 3 attempts"));
        }
    }
}

#[tokio::test]
async fn a_full_column_is_not_claimed() {
    // in_progress wip limit 1, one card already in_progress, one ready
    assert!(worker.claim_next().await.unwrap().is_none());
    let ready = kanban.list_cards("default", Some("ready"), None).await.unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].status, CardStatus::Ready, "a full column must not block the card");
}

#[tokio::test]
async fn ready_cards_are_claimed_by_priority_then_deadline() {
    // urgent card and low card → urgent claimed first
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-ticket-worker -j 1 claim` and `... failed_ticket`.
Expected: compile failure / assertion failure.

- [ ] **Step 3: Implement** - add the config field with serde default; sort Ready cards by `claim_priority`; check `wip_limits(board).get("in_progress")` against the current count of `in_progress` cards before claiming; on Failed, increment the attempt marker in evidence, move back to Ready or Blocked; keep the durable receipt verification unchanged (a missing receipt still parks without reward). Agent-actor events are already excluded in Task 1 - add a regression test that a proactive-created card's own events produce no new signals.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-ticket-worker -j 1`.
Expected: PASS, existing 25+ tests plus the new ones.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(ticket-worker): retry budget, wip-aware claiming and priority order"
```

---

## Task 6: Board digest and flow report

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_flow.rs`
- Modify: `brief_project.rs` (`ProjectBriefMode::BoardDigest`), `policy.rs` (`board_digest_enabled: bool` = false), `engine.rs` (assembly)
- Test: `board_flow.rs`, `brief_project.rs`

**Interfaces:**
- Consumes: `BoardSnapshot`, `MetricsSnapshot` history, `KanbanService::metrics_history`-shaped rows (`domain/events.rs:73-79`), `ProjectBriefInputs`.
- Produces:
  - `BoardFlow { total: usize, done: usize, throughput_7d: usize, median_cycle_hours: Option<f64>, wip_aging: Vec<(String, f64)>, blocked_aging: Vec<(String, f64)>, stale: usize }`
  - `board_flow::summarize(cards: &[BoardCard], history: &[BoardCounts], now) -> BoardFlow` where `BoardCounts { taken_at: DateTime<Utc>, counts: BTreeMap<String, usize> }`
  - `ProjectBriefInputs.flow: Option<BoardFlow>`
  - `ProjectBriefMode::BoardDigest` rendering "## Board digest - {board}" with throughput, cycle time, aging lists and stale count.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn throughput_and_cycle_time_come_from_real_history() {
    let history = vec![
        counts_at(now - chrono::Duration::days(2), &[("done", 1)]),
        counts_at(now, &[("done", 3)]),
    ];
    let flow = summarize(&cards_with_done_ages(&[48.0, 12.0, 5.0]), &history, now);
    assert_eq!(flow.throughput_7d, 3);
    assert_eq!(flow.median_cycle_hours, Some(12.0));
}

#[test]
fn empty_history_reports_none_instead_of_zero_cycle_time() {
    let flow = summarize(&[open_card("a")], &[], now);
    assert_eq!(flow.throughput_7d, 0);
    assert_eq!(flow.median_cycle_hours, None);
}

#[test]
fn the_digest_renders_aging_and_stale_sections() {
    let brief = render(&digest_inputs());
    assert!(brief.text.contains("## Board digest - Checkout"));
    assert!(brief.text.contains("Median cycle time"));
    assert!(brief.text.contains("Blocked aging"));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive board_flow -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement** - throughput = max(0, done at end - done at start) over the last 7 days of history; cycle time = median of `updated_at - created_at` for done cards (document that updated_at is a proxy for completion); wip/blocked aging = hours since `updated_at` sorted descending (max 10); stale = cards over the stale threshold. Mode rendering follows Task 10's brief plumbing in the sibling plan. Assembly reads the stored snapshot plus `metrics_history` through the BoardSource's board id (extend `BoardSource` with `async fn metrics_history(&self, board_id: &str, limit: usize) -> Result<Vec<BoardCounts>, String>` with a default `Ok(Vec::new())` in the fake, implemented by `KanbanBoardSource`).

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): board digest with flow metrics"
```

---

## Task 7: Backlog grooming signals

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/grooming.rs`
- Modify: `board_signals/mod.rs`, `policy.rs` (`groom_after_days: u32` = 30), `engine.rs`
- Test: `grooming.rs`

**Interfaces:**
- Consumes: `BoardCard` (`status`, `assignee`, `project_id`, `estimate_hours`, `created_at`, `updated_at`), `board_signature`.
- Produces: `grooming::detect(cards, config, now) -> Vec<Signal>` - one signal per board bucket, not per card: `unowned`, `unestimated`, `no_project`, `aged`. Signatures `board:{scope}:grooming:{bucket}`; summary contains the count and the first 5 card ids.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn one_signal_per_bucket_with_counts_not_one_per_card() {
    let cards = vec![
        backlog_card("a", None, None), backlog_card("b", None, Some(2.0)),
        backlog_card("c", Some("alice"), None),
    ];
    let signals = detect(&cards, &ProactiveConfig::default(), Utc::now());
    let unowned = signals.iter().find(|s| s.signature.ends_with("grooming:unowned")).unwrap();
    assert!(unowned.summary.contains("2"));
    assert_eq!(signals.iter().filter(|s| s.signature.contains("grooming:unowned")).count(), 1);
}

#[test]
fn cards_older_than_the_threshold_are_counted_once() {
    let now = Utc::now();
    let old = |id: &str| {
        let mut card = backlog_card(id, Some("alice"), Some(1.0));
        card.updated_at = (now - chrono::Duration::days(40)).to_rfc3339();
        card
    };
    let signals = detect(&[old("a"), old("b")], &ProactiveConfig::default(), now);
    let aged: Vec<_> = signals.iter().filter(|s| s.signature.ends_with("grooming:aged")).collect();
    assert_eq!(aged.len(), 1);
    assert!(aged[0].summary.contains("2"));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive grooming -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement** - only `backlog`/`todo` cards; buckets computed independently; empty buckets produce nothing; severity Info; evidence lists the first 5 card ids with "(+N more)".

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): backlog grooming signals"
```

---

## Task 8: Dependency-ready and missing-dependency signals

**Files:**
- Create: `crates/plugins/proactive/phoenix-proactive/src/board_signals/dependency_ready.rs`
- Modify: `board_signals/mod.rs`, `plugin.rs` (register a `TriggerFamily::DependencyReady` trigger), `engine.rs`
- Test: `dependency_ready.rs`

**Interfaces:**
- Consumes: `BoardCard.dependencies`, `BoardCard.status`, `board_signature`, `TriggerRegistration` (`trigger.rs:167`).
- Produces: `dependency_ready::detect(cards, config, now) -> Vec<Signal>` with signatures `board:{scope}:{card}:dep-ready:{dep_id}` (all dependencies done) and `board:{scope}:{card}:dep-missing:{dep_id}` (dependency id absent from the board).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_card_whose_dependencies_are_done_is_ready_to_pull() {
    let mut card = backlog_card_with_deps("c1", &["d1", "d2"]);
    let cards = vec![card.clone(), done_card("d1"), done_card("d2")];
    let signals = detect(&cards, &ProactiveConfig::default(), Utc::now());
    assert_eq!(signals.len(), 1);
    assert!(signals[0].signature.ends_with("dep-ready:d1+d2"));
    card.status = "done".into();
    assert!(detect(&[card, done_card("d1"), done_card("d2")], &ProactiveConfig::default(), Utc::now()).is_empty());
}

#[test]
fn a_dependency_that_is_not_on_the_board_signals_once() {
    let cards = vec![backlog_card_with_deps("c1", &["ghost"])];
    let signals = detect(&cards, &ProactiveConfig::default(), Utc::now());
    assert!(signals[0].signature.ends_with("dep-missing:ghost"));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p phoenix-proactive dependency_ready -j 1`.
Expected: compile failure.

- [ ] **Step 3: Implement** - only non-done cards; dependencies sorted for the signature; `dep-ready` requires at least one dependency and all present ones done (missing ones route to `dep-missing`); severity Info; register `TriggerRegistration::new("kanban-dependencies", TriggerFamily::DependencyReady, ..., &[ProposalKind::OpenThread, ProposalKind::ShowBrief], true)` in the plugin's trigger registry.

- [ ] **Step 4: Verify**

Run: `cargo test -p phoenix-proactive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): dependency-ready signals"
```

---

## Task 9: Per-kind proactive metrics

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/proactive_candidates.rs`
- Modify: `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs`
- Modify: `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- Test: `tests/crates/phoenix-storage-surrealdb/proactive_repository.rs`

**Interfaces:**
- Consumes: `ProactiveMetrics` (`proactive_candidates.rs:181`), `proactive_candidate_event`, `proactive_outcome` tables.
- Produces: `ProactiveMetrics.by_signal_kind: BTreeMap<String, SignalKindMetrics>` with `SignalKindMetrics { proposed: u64, accepted: u64, dismissed: u64, expired: u64, feedback_useful: u64, feedback_false_positive: u64 }`; `candidate_json` in the API includes it.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn metrics_group_by_signal_kind_from_events_not_current_status() {
    // upsert three candidates from source "proactive.card_stale",
    // decide one accept, expire one, leave one proposed
    let metrics = repo.metrics(owner).await.unwrap();
    let stale = metrics.by_signal_kind.get("card_stale").unwrap();
    assert_eq!(stale.proposed, 3);
    assert_eq!(stale.accepted, 1);
    assert_eq!(stale.expired, 1);
}
```

- [ ] **Step 2: Run and verify failure**

Run through the isolated harness: `cargo test -p phoenix-storage-surrealdb -j 1 metrics_group_by_signal_kind`.
Expected: compile failure.

- [ ] **Step 3: Implement** - aggregate from `proactive_candidate_event` (status transitions) joined to the candidate's `source`, plus outcome rows for feedback; keep the existing top-level counters unchanged. Owner-scoped query with the existing indexes. No new table.

- [ ] **Step 4: Verify**

Run the isolated harness command from Step 2 plus `cargo test -p phoenix-api-cognitive -j 1`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(proactive): per-signal-kind metrics from event history"
```

---

## Task 10: Frontend board suggestions panel and flow chart

**Files:**
- Create: `frontend/src/components/kanban/BoardSuggestionsPanel.tsx`
- Create: `frontend/tests/unit/board-proactive-suggestions.test.mjs`
- Modify: `frontend/src/components/sections/KanbanSection.tsx`
- Modify: `frontend/src/lib/kanban.ts` (flow chart data from `boardMetricsHistory`), `frontend/src/lib/proactive.ts`
- Test: the new frontend test plus the existing kanban proactive honesty tests

**Interfaces:**
- Consumes: `GET /api/proactive/candidates?status=proposed&project_id=`, decision routes, `boardMetricsHistory(boardId, limit)`.
- Produces:
  - `fetchBoardSuggestions(projectId: string | null)` in `proactive.ts`
  - `flowPoints(history: KanbanMetricsSnapshot[]): { at: string; done: number }[]` in `kanban.ts` (no invented points when history is empty)
  - `BoardSuggestionsPanel` rendered in `KanbanSection` with accept / dismiss / snooze actions and a small flow sparkline.

- [ ] **Step 1: Write the failing test**

```js
test('suggestions are filtered by the active board scope', async () => {
  const calls = [];
  globalThis.fetch = async (url) => { calls.push(String(url)); return okJson({ data: [] }); };
  await fetchBoardSuggestions('p1');
  await fetchBoardSuggestions(null);
  assert.match(calls[0], /project_id=p1/);
  assert.equal(calls[1].includes('project_id'), false);
});

test('an empty metrics history yields no flow points instead of a zero line', () => {
  assert.deepEqual(flowPoints([]), []);
});

test('a failed decision call surfaces an error and keeps the card', async () => {
  globalThis.fetch = async () => new Response('nope', { status: 500 });
  await assert.rejects(() => decideBoardSuggestion('pc1', 'accept'));
});
```

- [ ] **Step 2: Run and verify failure**

Run from `frontend/`: `bun test tests/unit/board-proactive-suggestions.test.mjs`.
Expected: FAIL, exports missing.

- [ ] **Step 3: Implement** - panel with loading/error/empty states (absent counts render `—`, never 0), project-scoped fetch from the board scope (`project:<id>` or `company:<id>`), actions calling the existing decision routes and refreshing, sparkline from `flowPoints` only. Mount it in the Kanban board header without changing drag/drop.

- [ ] **Step 4: Verify**

Run from `frontend/`: `bun test tests/unit/board-proactive-suggestions.test.mjs tests/unit/kanban-w5-board.test.mjs tests/unit/kanban-projections.test.mjs` and `bun run typecheck`.
Expected: PASS.

- [ ] **Step 5: Commit** (only when authorized)

```bash
git commit -am "feat(frontend): board suggestions panel and flow sparkline"
```

---

## Task 11: Configuration, documentation and full verification

**Files:**
- Modify: `phoenix.toml.example`, `docs/architecture/PROACTIVE_ENGINE.md`, `docs/FEATURE_MATRIX.md`, `PROACTIVE_FEATURES_ANALYSIS.md`

- [ ] **Step 1: Document the settings**

Add the new keys to the proactive plugin example (`board_events_enabled`, `board_event_batch_limit`, `board_event_max_age_seconds`, `board_event_debounce_seconds`, `triage_window_minutes`, `hygiene_window_minutes`, `groom_after_days`, `board_digest_enabled`) with one-line comments, and correct any stale claims in `PROACTIVE_ENGINE.md`/`FEATURE_MATRIX.md` this plan disproves.

- [ ] **Step 2: Define the board trials**

Append to `PROACTIVE_FEATURES_ANALYSIS.md` under "Part IV - Project proactive trials" (or a new Part V) in the P01-P12 style:

- P21 event storm: 200 replayed card moves after reconnect produce at most one signal per card/status and no cards for agent-actor events.
- P22 triage: a new unassigned card yields one suggestion with an assignee and no repeat while pending.
- P23 duplicates: near-identical cards yield one stable-signature suggestion; splitting the pair expires it.
- P24 hygiene: a done card without evidence yields one suggestion naming evidence; a fully evidenced card yields none.
- P25 retry budget: a failing ticket retries exactly 3 times then parks blocked; no fourth attempt.
- P26 WIP: a full column is not claimed and the card stays Ready.
- P27 digest: throughput and median cycle time match an independent recount of the fixture; empty history reports "unknown", never 0.
- P28 self-trigger: the agent's own board writes never generate new proactive cards (loop check over 5 ticks).

- [ ] **Step 3: Run the full strict matrix and record exact results**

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

Record in `PROACTIVE_FEATURES_ANALYSIS.md`: revision and local changes, every command, exit code and counts. Pre-existing workspace warning failures in untouched crates are reported as blockers for the workspace gate, not hidden; P21-P28 stay NOT RUN or BLOCKED unless actually executed against a running gateway.

- [ ] **Step 4: Commit** (only when authorized)

```bash
git commit -am "docs(proactive): board proactive settings, trials and verification"
```

---

## Parallel execution batches

When the operator authorizes parallel work, run the board plan in these batches (AGENTS.md parallel-work rule: case ID, base revision, exclusive write paths, acceptance checks, one integrator). Cargo is serialized across worktrees; the isolated test service runs one coordinated command at a time.

| Batch | Tasks | Write paths | Notes |
|---|---|---|---|
| 0 (serial, shared core) | Task 1 | `board_events.rs`, `engine.rs`, `policy.rs`, `plugin.rs`, ticket-worker `kanban_event_source.rs`, `serve.rs` | Must land first: every later task consumes `BoardEventView` and the config fields. |
| 1 (parallel detectors, one worktree each) | Tasks 2, 3, 4, 7, 8 | Each worker owns exactly ONE new `board_signals/<name>.rs` file | Workers must NOT edit shared files (`board_signals/mod.rs`, `engine.rs`). Each reports the exact one-line module registration and engine pass it needs; the integrator applies them after all workers report. |
| 2 (parallel, disjoint crates) | Tasks 5 and 9 | `phoenix-ticket-worker/src/ticket_worker/worker_loop.rs` vs `phoenix-storage-*` + `phoenix-api-cognitive` | No shared file. Serialize their Cargo runs on the shared target. |
| 3 (serial, integration) | Task 6 | `board_flow.rs`, `brief_project.rs`, `engine.rs` | Needs Task 1's events and Batch 1's cards for realistic fixtures. |
| 4 (frontend) | Task 10 | `frontend/**` only | Needs Tasks 2, 6 and 9 merged; run its Bun gates independently of Cargo. |
| 5 (verification) | Task 11 | Docs + full gates | Single integrator runs the strict matrix on the integrated revision. |

Integration without branch commits (the current authorization state): each worker's `git diff` is exported as a patch and applied to the integrator worktree in batch order; conflicts are resolved by the integrator only. With commit authorization, workers commit on their own branches and the integrator merges.

---

## Execution Handoff

Plan complete and saved to `docs/superpowers/plans/2026-12-23-board-proactive.md`.

Recommended execution: **Subagent-driven** after the project plan completes - the tasks depend on the project plan's `board_signals` registry and brief plumbing, and Tasks 1/5 need serialized isolated-store runs.
