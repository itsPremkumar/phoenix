# Proactive agenda

Phoenix's proactive agenda is a durable inbox for evidence-backed proposals. It is the first
control-plane slice described in the [proactive system blueprint](../Phoenix_Proactive_AI_System_Blueprint.md):
signals become deduplicated candidates, candidates are ranked with a transparent rule, and
the user chooses whether to accept, dismiss, snooze, or complete the proposal.

Candidate state, signal receipts, and lifecycle events live in the primary SurrealDB through
`SurrealProactiveCandidateRepository`. The API injects this repository only from the SurrealDB
runtime composition; it returns `503` if the selected runtime has no adapter. The feature does
not write to SQLite.

`POST /api/proactive/signals` stores an authenticated, owner-scoped event in the durable
SurrealDB inbox. Signals require a source event ID, are idempotent by owner/source/event, and
are processed asynchronously into candidates by a supervised worker. The inbox persists
queued/leased/completed/dead states, bounded retry counts, lease expiry for restart recovery,
exponential retry delays, and a truncated last error. Candidate upsert receipts make a replay
safe if a worker stops after writing the candidate but before acknowledging the inbox record.
The same worker polls SurrealDB's owner-scoped task-event journal for terminal task failures;
its durable event cursor and generated inbox records commit in one transaction, and the
failure details remain labeled as untrusted evidence.
It also scans the SurrealDB scheduled-occurrence ledger for failed runs of owner-bound jobs.
The occurrence ID is the idempotency key; ownerless installation jobs do not generate a
personal proactive signal.
If a terminal task event cannot be joined to its owner-scoped task record, a diagnostic
dead-letter signal is committed with cursor progress instead of silently dropping it.
The same supervised worker reconciles overdue proposals and due snoozes in a repeat-safe
SurrealDB transaction. It appends lifecycle events for each change and remains silent when
there is no state to update.
Owners can inspect their own inbox receipts and retry a dead-lettered item; replay resets
the per-cycle retry schedule while preserving cumulative attempts and the last error, and
reuses the same idempotent source-event identity. At most three operator retry cycles are
allowed, with at most eight worker attempts per cycle. Each replay is recorded in append-only
signal history. A retry never widens the
signal's authority or bypasses input validation.

Notification policy is owner-scoped and stored in SurrealDB only. Preferences include an
enabled switch, minimum priority, optional local quiet-hour window, and validated IANA
timezone. Eligible proposed candidates can be written idempotently to a SurrealDB outbox;
quiet-hour candidates are deferred until the next local quiet-window end. Receipts have
queued/leased/delivered/failed/suppressed states, recoverable leases, and bounded errors.
The supervised worker automatically schedules eligible candidates and transactionally inserts
due notifications into Phoenix's existing owner-scoped SurrealDB operator inbox while marking
the matching outbox receipt delivered. A crash cannot create duplicate inbox notifications.
External push/email transports are not configured by this slice.

## Contract

`POST /api/proactive/candidates` creates or refreshes a proposal synchronously for a trusted
operator flow; integrations should use the durable signal route above.
Each proposal carries a stable `dedup_key`, optional `source_event_id`, a source label, a
summary, evidence, and four normalized values in `[0, 1]`: confidence, urgency, impact, and
risk. Evidence is required and is treated as untrusted data. It is stored as evidence only;
the agenda does not execute text from the signal or grant authority to the submitting source.

```json
{
  "dedup_key": "repo:phoenix:ci:workflow-442",
  "source": "ci",
  "source_event_id": "workflow-442",
  "title": "Investigate failed CI run",
  "summary": "The Rust checks failed on the main branch.",
  "evidence": [{"ref": "https://ci.example/runs/442", "excerpt": "test failed"}],
  "confidence": 0.94,
  "urgency": 0.8,
  "impact": 0.75,
  "risk": 0.1,
  "goal_id": null
}
```

The deterministic version-1 priority is:

`100 × (0.30 × urgency + 0.25 × impact + 0.25 × confidence + 0.20 × (1 − risk))`.

This is an ordering hint for review, not an authorization or probability of success. The
stored rationale contains the exact factors and score version. A stable owner/key identity
keeps one candidate record per agenda key. A repeated key refreshes the summary and evidence,
retains the strongest observed confidence/urgency/impact, and keeps the highest observed risk.
Source event receipts are deterministic and durable, so replaying a source event is idempotent.
A dismissed key is suppressed for 24 hours. Unspecified candidates expire after 72 hours;
expired proposals are moved to history during agenda reads. Snoozed proposals automatically
return to `proposed` when their due time arrives.

## API

| Method and path | Behavior |
|---|---|
| `POST /api/proactive/signals` | Validate and durably enqueue an evidence-backed signal for asynchronous processing. Requires `source_event_id`; repeated delivery returns the same inbox record. |
| `GET /api/proactive/signals?status=all&limit=50` | List only the authenticated owner's durable inbox receipts, with bounded error details. |
| `POST /api/proactive/signals/{id}/retry` | Requeue an owned dead-lettered signal for validated, bounded processing. Other states return conflict. |
| `GET /api/proactive/signals/{id}/events` | Read the authenticated owner's append-only retry/replay history. |
| `GET /api/proactive/notifications/preferences` | Read the owner's notification policy (safe defaults apply before first save). |
| `PUT /api/proactive/notifications/preferences` | Validate and save notification threshold, quiet hours and IANA timezone in SurrealDB. |
| `GET /api/proactive/notifications/receipts` | Read the owner's durable in-app notification outbox receipts. |
| Supervised worker reconciliation | Expire overdue proposals and unsnooze due items in SurrealDB, with lifecycle events and change-only logs. |
| `GET /api/proactive/candidates?status=proposed&limit=50` | List the current owner's ranked inbox; `status=all` includes recent history. |
| `POST /api/proactive/candidates` | Create, refresh, or suppress a candidate. |
| `GET /api/proactive/candidates/{id}` | Read one owned candidate. |
| `GET /api/proactive/candidates/{id}/events` | Read its append-only lifecycle and decision history. |
| `POST /api/proactive/candidates/{id}/accept` | Admit a proposal to the user's accepted agenda. It does not start execution. |
| `POST /api/proactive/candidates/{id}/promote` | Reserve one stable goal ID and create an owner-scoped `draft` goal with source evidence. Replays reuse the same goal; no tasks are started. |
| `POST /api/proactive/candidates/{id}/promote/plan` | For an owner-bound user session, create/reuse the draft goal, then use Phoenix's existing tool-free, validated goal-plan generator. The resulting graph remains in `planning` until separately activated. |
| `POST /api/proactive/candidates/{id}/plan/digest` | Return SHA-256 over the persisted plan JSON, finite resource budget, task definitions, dependency edges, and conditional routes for the candidate's promoted goal. |
| `POST /api/proactive/candidates/{id}/plan/approve` | Persist owner approval bound to that exact candidate, promoted goal, and current graph digest. |
| `POST /api/proactive/candidates/{id}/plan/activate` | Recompute the graph digest, require a finite persisted resource budget, and activate only when it still matches the approved digest. |
| `GET /api/proactive/goals/{id}/events` | Read the owner-scoped, sequenced append-only goal approval and activation journal. |
| `GET /api/proactive/metrics` | Read owner-scoped candidate lifecycle, signal queue, and notification delivery counts for operational baselining. |
| `POST /api/proactive/candidates/{id}/dismiss` | Dismiss it and start the dedup cooldown. |
| `POST /api/proactive/candidates/{id}/snooze` | Defer it until a future RFC3339 `snoozed_until`. |
| `POST /api/proactive/candidates/{id}/unsnooze` | Return a snoozed proposal to the inbox. |
| `POST /api/proactive/candidates/{id}/complete` | Mark an accepted proposal complete. |

Every request is owner-scoped by the shared API ownership guard and by the storage query.
Candidate decisions, plan approval, and plan activation append lifecycle events in atomic
SurrealDB transactions. Invalid or repeated transitions are rejected. The control plane must
still use existing goal/task, tool-policy, approval, and execution surfaces to perform work.
Activation also appends a sequenced `goal.plan_activated` row to `proactive_goal_event` in that
transaction. This goal-level journal is separate from task execution events because the Phoenix
task journal correctly requires every row to reference an actual task.

## Research basis and limits

The implementation follows the blueprint's practical proactivity loop: awareness/input,
agenda formation, deterministic arbitration, user decision, and traceable outcomes. ProAct's
2026 benchmark gives explicit task graphs and step dependencies as structure for proactive
response, so this candidate inbox intentionally remains upstream of Phoenix's already
durable goal/task graph rather than inventing a parallel task system. Durable event state and
owner checks align with graph checkpointing and agent-risk guidance.

Primary references:

- [Phoenix Proactive AI System Blueprint](../Phoenix_Proactive_AI_System_Blueprint.md)
- [ProAct, ICML 2026, PMLR](https://proceedings.mlr.press/v306/zhu26bj.html)
- [Google Research: Proactive AI for Superintelligent Agents (2026)](https://research.google/pubs/proactive-ai-for-superintelligent-agents/)
- [LangGraph persistence documentation](https://github.com/langchain-ai/docs/blob/main/src/oss/langgraph/persistence.mdx)
- [OWASP Top 10 for Agentic Applications 2026](https://genai.owasp.org/resource/owasp-top-10-for-agentic-applications-for-2026/)
- [A2A protocol specification](https://a2a-protocol.org/latest/specification/)

Promotion creates a draft goal and records provenance; plan generation persists a validated
task DAG in `planning`. Activation is a separate owner-bound action requiring a SurrealDB
approval record and the same current plan hash. Activation only makes the goal eligible for
Phoenix's existing task scheduler and its tool-policy/approval boundaries. External watchers,
predictive models, multi-agent delegation, and self-improvement still need actual event
connectors, evaluation data, and separate authority policies. Candidate intake never directly
authorizes an external side effect.
