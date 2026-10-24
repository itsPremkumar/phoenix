# Phoenix Self-Improvement Mastery Plan — exceeding Hermes at its own core

**Reference:** NousResearch/hermes-agent @ `cb757fac59` (v0.22.5+canary, cloned
to the gitignored `hermes-reference/`).
**Status:** Phase 1 (turn scorecards + self-status surface) implemented on this
branch; the remaining phases are sequenced below with their exact seams.
**Related:** [`HERMES_V022_DELTA.md`](HERMES_V022_DELTA.md) (the v0.22.5 parity
window), [`HERMES_AGENT_PARITY_PROGRAM.md`](HERMES_AGENT_PARITY_PROGRAM.md)
(the completed baseline program).

---

## 0. Where Hermes's self-improvement actually stops

A complete read of the self-improvement runtime (`agent/background_review.py`,
`agent/curator.py`, `hermes_cli/goals.py`, `agent/learning_graph.py`,
`tools/skill_usage.py`) shows five structural ceilings. These are the
opportunities — Phoenix exceeds them, it does not copy them:

| # | Hermes ceiling | Evidence | Why it matters |
|---|---|---|---|
| C.1 | **No structured post-turn verdict.** The review fork asks only "what should I save?" and replies through raw tool calls; the only structured output anywhere is the curator's trailing YAML block, reconciled post-hoc. | `background_review.py` — output contract is `"Nothing to save."` or tool calls | An agent that never scores its own turns cannot measure whether it is improving |
| C.2 | **File-shaped, non-transactional persistence.** `.usage.json` rewritten whole under flock; `.curator_state` one JSON blob; goal state one JSON row. | `skill_usage.py::_locked_update`, `goals.py` `state_meta` | No multi-tenant scoping, no concurrent writers, no queryable efficacy history |
| C.3 | **No skill→outcome linkage.** Efficacy is `use_count`/`reuse_after_patch` counters — how often a skill loaded, never whether it helped. | `skill_usage.py::_empty_record` | The curator cannot learn which skills actually work; "stale" means idle, not ineffective |
| C.4 | **The learning graph is derived and store-less.** Rebuilt on demand from file walks. | `learning_graph.py` | No history, no temporal query, no cross-session aggregation |
| C.5 | **Single-tenant by construction.** Everything keys off `get_hermes_home()`. | every module | No per-owner namespaces, no shared-server deployment |

## 1. What Phoenix already has (the launchpad)

| Subsystem | Crate | State |
|---|---|---|
| Background review fork (post-turn proposal) | `phoenix-agent` `review_completed_turn` | complete (H1.1) |
| `/learn`, curator, ledger, nudges, MEMORY/USER store | `phoenix-learning` | complete (H1.2–H1.4) |
| Learning graph | `phoenix-learning::graph` | complete (H1.6), served at `/api/learning/graph` |
| Skill usage telemetry | `phoenix-skills` `SkillLibrary::record_use` | complete |
| Goal loop with fail-open judge + deterministic acceptance | `phoenix-storage::goals` + `phoenix-agent` | complete (H5.3), **verdicts already persisted**, SurrealDB adapter exists |
| Self-evolution engine (baseline → candidates → promotion gate → rollback) | `phoenix-evolution` | complete, HTTP surface live |
| Hybrid retrieval memory (HNSW + BM25 + RRF in-database) | `phoenix-storage-surrealdb::memory` | **beyond Hermes** (files only upstream) |
| Delegation route audit (this branch) | `phoenix-storage-surrealdb::delegation_repository` | **beyond Hermes** (no upstream persistence) |

The gap is not capability — it is **integration**: the subsystems run
independently, and nothing closes the loop from *turn outcome* back into
*what the agent changes about itself*. That loop is this plan.

## 2. Architecture: the self-improvement loop

```
        ┌──────────────────────────────────────────────────────────┐
        │                    the closed loop                        │
        │                                                           │
   turn runs ──► scorecard judge (auxiliary, fail-open)               │
        │           │  verdict + 3 scores + what worked/failed        │
        │           │  + next_turn_improvement                        │
        │           ▼                                                 │
        │   review_scorecard (SurrealDB / SQLite, owner-scoped) ──────┤
        │           │                          │                      │
        │           │ rolling efficacy         │ latest improvement   │
        │           ▼                          ▼                      │
        │   /api/self/status            next turn's context rides     │
        │   (self-awareness)            the user message (nudge path) │
        │           │                                                 │
        │           ▼                                                 │
        │   curator + evolution consume efficacy (which skills        │
        │   correlate with effective turns — C.3 answered)            │
        └──────────────────────────────────────────────────────────┘
```

**Storage rule (standing direction, binding for every new subsystem):**

> **SurrealDB is the database.** Every new self-improvement artifact lives in
> SurrealDB first and only. Phoenix builds its **own** database layer
> (`phoenix-storage`, SQLite via rusqlite — the "own DB in Rust") **only**
> where SurrealDB genuinely cannot support that kind of data or storage need
> — and each such exception is recorded here with its reason. A feature is
> never silently rerouted to a second store: without its SurrealDB repository,
> it stays fail-closed (judged but not recorded, refused rather than dropped).

Currently **no self-improvement artifact needs the exception**: delegation
route audits and turn scorecards are owner-scoped rows, change-feed tables and
index queries — all native SurrealDB. The pre-existing SQLite facade remains
the runtime's primary store only until the documented cutover gate
(`docs/SURREALDB_RUNTIME_GAP_INVENTORY.md`) closes; new subsystems do not add
to it.

### Phase 1 — the scorecard loop (implemented on this branch)

| Piece | Where | Notes |
|---|---|---|
| `TurnScorecard` + `ScorecardVerdict` + `ScorecardAverages` | `phoenix-storage/src/scorecard_repository.rs` | verdict ∈ effective/partial/ineffective; scores 0–100 for goal adherence, tool efficiency, verification evidence; `what_worked`/`what_failed`/`next_turn_improvement` (one sentence each, clamped) |
| `ScorecardRepository` trait | same | `record_scorecard`, `list_thread_scorecards`, `recent_scorecards`, `average_scores`; `scoped_to(owner)`. **SurrealDB-only** per the storage rule — no second store exists |
| SurrealDB impl + `review_scorecard` table | `phoenix-storage-surrealdb/src/scorecard_repository.rs`, `schema.rs` | CHANGEFEED 30d, owner indexes; in-memory round-trip test |
| Scorecard judge (fail-open, 45 s, auxiliary chain) | `phoenix-agent/src/scorecard.rs` + `file_turn_scorecard` | runs **independently** of the learning fork; `[learning] scorecards_enabled` (default off), needs the SurrealDB repository to record |
| Self-awareness surface | `phoenix-api/src/routes/self_status.rs` | `GET /api/self/status` (rolling efficacy, latest `next_turn_improvement`, staged proposals, learning posture, delegation picture), `GET /api/threads/{id}/scorecards` |

**What this already exceeds upstream (C.1, C.2, C.5 answered):** a structured
verdict exists; it is transactional and owner-scoped; it is queryable.

### Phase 2 — close the loop: improvement rides the next turn
- Feed the latest `next_turn_improvement` into the next turn's context **as a
  user-message nudge** (the `phoenix-learning::nudge` path — never the system
  prompt; the prompt-cache invariant holds).
- Persist nudge→scorecard correlation: did the turn that followed the
  improvement note score higher? The first measurable self-improvement curve.
- Seam: `NudgeState` + `file_turn_scorecard` (the scorecard's `turn` index
  fills when the funnel learns the run id).

### Phase 3 — efficacy-linked curation (C.3, C.4 answered)
- Correlate `review_scorecard.proposals` (skill names) with the scorecards'
  verdicts: a skill proposed by turns that later score *ineffective* is a
  candidate for curator review even while "fresh"; a skill proposed by
  *effective* turns gains retention weight.
- Persist the learning graph into SurrealDB (`learning_graph` table with
  versioned snapshots) so it becomes temporal, not derived-on-demand.
- Seams: `phoenix-learning::curator` (decision inputs), `graph::build_learning_graph`.

### Phase 4 — goal-driven mastery
- Goal-loop verdicts are already persisted (`goal_loop_turn`, SurrealDB
  adapter live). Add: per-goal efficacy roll-up joining `goal_loop_turn` with
  `review_scorecard` by thread+time — which goals stall and why, from the
  agent's own records.
- Port Hermes's richer judge vocabulary (DONE/BLOCKED/WAIT/CONTINUE with
  wait directives) onto the existing fail-open `Judgement` type.
- Port the deterministic quality gates ("gates run before the judge; a failing
  gate's output IS the continuation prompt") onto
  `phoenix-orchestrator::acceptance` recipes.

### Phase 5 — evolution consumes the loop
- `EvolutionService::start` gains a scorecard-derived dataset source: the
  turns scored *ineffective* become the evolution targets, with the
  `what_failed` text as the optimization brief.
- The promotion gate's evidence bundle gains a scorecard delta requirement:
  a promoted candidate must not lower the next window's efficacy.

## 3. Working agreement (unchanged from the parity program)
1. Contract first; migration first; tests are part of the deliverable.
2. A row is `IMPLEMENTED` only with a test or a recorded run.
3. Fail closed: a failed self-review records nothing and is never shown as data.
4. The judge is advisory: it can never block, gate, or fail a user turn.
