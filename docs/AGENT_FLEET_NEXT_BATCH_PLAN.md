# Phoenix — Fleet Batch 2 Plan (Routine Execution · Recurring Cards · Escalation)

The next implementation batch over the five surfaces, closing the functional
gaps left after the first two passes. Same guardrails: one canonical store,
owner-scoped, journaled, `#[serde(default)]` on every new serde field, the
live hub stays delivery-only.

## R1 — Bot routine execution (B5, the biggest hole)

Routines were CRUD-only: stored, listed, never fired. This batch:

| Piece | Route / change |
|---|---|
| **Due computation** | `GET /api/bots/{bot}/routines/due` — interval triggers (`every_seconds`) are due when `last run + interval <= now`; daily cron triggers are due when not already run today |
| **Execution** | `POST /api/bots/{bot}/routines/{name}/run` — delivers the routine's steps into the bot's inbox as a structured `routine` message **from the scheduler**, increments the run counter, records a workforce_event. The bot's next turn picks it up through the same inbox every other message uses — no new execution path, no approval bypass |
| **Frontend** | "Run now" button in the Bot Detail routines panel |

## R2 — Kanban recurring cards + SLA signals (K6/K7)

| Piece | Route / change |
|---|---|
| **Recurring card templates** | `POST /api/plugins/phoenix.kanban.core/v1/recurring` (template + trigger), `GET …/recurring/due`, `POST …/recurring/{id}/instantiate` — creates the card from the template; definitions live in the plugin kv area |
| **Agent tool** | `kanban_board_manage` gains `recurring_set` / `recurring_list` — the agent can stand up a recurring card autonomously |
| **SLA signals** | card list/read responses gain computed `overdue` (deadline past, not done) and `stale` (untouched > 7 days) flags — the facts automations and the UI act on |

## R3 — Messages escalation + pin-to-link (N5/N6-lite)

| Piece | Route / change |
|---|---|
| **Escalation** | `POST /api/groups/{name}/escalate` {subject, from} — posts a structured `escalation` message + live event; the UI renders it with a "needs you" treatment |
| **Pin → link** | `POST /api/groups/{name}/messages/{id}/pin-link` — a pinned message becomes a durable room link (type `pinned`), so decisions/files survive the transcript scroll |

## R4 — Deferred (unchanged, documented)

Routine cron-firing daemon (the scheduler-level integration), in-room
approvals, history compression, deliverables file pipeline, org chart editing,
federation. Each is seam-mapped in BOT_MODE_ADVANCED_PLAN.md /
AGENT_USECASES_ADVANCED_PLAN.md.
