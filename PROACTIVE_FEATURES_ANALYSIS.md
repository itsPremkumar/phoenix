# Proactive Features for Kanban / Project / Company Context

Deep research + full-codebase analysis of Phoenix's proactive system, and a roadmap
for board-, project- and company-aware proactive behavior.

> Status: Part I (industry and research synthesis) complete.
> Parts II-III (codebase findings, gap analysis, roadmap) are appended after the
> repository sweep completes.

---

## Part I - What the industry and research say (2026)

### 1. What "proactive" actually means

The research community now treats proactivity as a *capability*, not an
architecture: the ability to **anticipate a need, decide whether/when/how to
intervene, and then act, ask, suggest, remind - or stay silent**.
A proactive system is judged on four axes:

| Axis | Question | Failure if wrong |
|---|---|---|
| Anticipation | Did it detect the latent need before the explicit request? | It only reacts |
| Timing | Was the intervention at the right moment? | Useful advice, too late |
| Appropriateness | Was the intervention wanted, respectful, low-cost? | Noise, annoyance, distrust |
| Restraint | Could it stay silent when nothing was warranted? | Alert fatigue, ignored inbox |

Key reference points:
- *Towards Human-centered Proactive Conversational Agents* (SIGIR 2024) frames
  the goal as **intelligence, adaptivity and civility**.
- *Proactive Agent* (ICLR 2025, arXiv 2410.12361) established the canonical
  agent baseline: a desktop event stream is fed to a model that predicts the
  user event, proposes a response, and is scored by a reward model estimating
  user acceptance - evaluated on ProactiveBench (1,000+ events).
- *Need Help?* (CHI 2025) showed proactive IDE help only works when the user
  keeps final control and when the help is evidence-backed.
- Newer benchmarks target exactly the gaps: **PROBE** (proactive problem
  solving, arXiv 2510.19771), **ProAgentBench** (real-world data, 2602.04482),
  **ProEvent** (event-centric, 2607.17701), **π-Bench** (long-horizon
  act/ask/stay-silent, 2605.14678), **PROACTIVITY-GYM** (multi-day stateful
  scenarios and trust, 2609.37267), **AutoBuddy-Bench** (unprompted task
  discovery in a simulated workplace, 2611.12393), and *Ask Now, Use Later*
  (the proactivity gap in long-lived agents, 2605.28108).
- **Interruption-budget** research ("Ask Less, Ask Better", 2610.24411)
  formalizes that the cost of asking matters, not just the count of questions.
  **HALO-Arena** (2610.39086) scores appropriateness, timing and intensity
  separately from usefulness.

Takeaway for Phoenix: the differentiator is not "an agent that can act
unattended" - it is **calibrated initiative**: high recall on incidents that
matter, near-zero noise, and a measurable interruption budget.

### 2. Industry product patterns

#### Linear Agent (launched 2026-03-24) - the closest kanban analogue
- An **agent platform**: delegate an issue to an agent exactly like assigning a
  teammate; third-party agents (Cursor, Codegen, Sentry, Codex, Devin) take
  assigned issues and do not consume a paid seat.
- **Triage intelligence**: on new issues, suggest team, assignee, labels and
  duplicate links.
- **Automations trigger when issues enter triage** - i.e. *column transitions
  are the event source*, not just mentions.
- **Skills**: a good conversation can be saved as a reusable skill and re-run
  from a slash command; the agent also decides when a skill applies.
- Inbound channels: Slack/Teams threads → issues; Intercom/Zendesk tickets →
  triage issues with the customer attached.
- **Code Intelligence** (coming): codebase grounding for diagnosis and specs.
- Project updates, cycle planning, backlog theme clustering are explicit
  examples of proactive assistance the product advertises.

#### GitHub Copilot coding agent
- The **issue is the launch button**: assign an issue → the agent works in the
  background → it opens a draft PR and reports progress as a checklist.
- The context it sees is the issue body plus existing comments *at assignment
  time*; later conversation has to happen on the PR.
- An **agents panel** lets tasks start from anywhere; "agentic workflows" run
  agents inside Actions on repository events.
- The universal pattern across tools: **issue → context → agent → branch → PR →
  review**.

#### Asana / Notion / Monday / ClickUp AI
- Summaries, status-update drafts from actual task data, meeting-notes → action
  items, task creation inside the workspace, no-code AI steps in automations
  (AI Studio), and "what changed / what is at risk" answers over the workspace.
- The common criticism: value comes from *removing admin work*, not from
  bolting chat onto every surface.

#### Company-context agents
- **WorkBoard's vertical agents** are the cleanest company-level template: an
  **AI Chief of Staff** for goals/OKRs, a **Portfolio Analyst** for
  initiatives and investment decisions, and a **Leadership Coach** - all
  grounded in the same organizational knowledge graph.
- **Glean-style** assistants compete on company knowledge retrieval: "when AI
  does not know how your company works, every task starts from zero."
- **MetaGPT / ChatDev** show the role-SOP pattern: agents for product manager,
  architect, project manager, engineer and QA, communicating through
  standardized documents and an assembly-line workflow.

#### Runtime infrastructure
- **Trigger.dev / Inngest** define the modern harness for durable agents:
  event-triggered functions, step memoization, retries, queues, human-in-the-loop
  waits, realtime streaming, and observability by default.
- **OpenClaw's heartbeat** pattern: a periodic "check for scheduled tasks and
  monitor on your own" tick (default ~30 min), with configurable cadence and
  HEARTBEAT.md instructions. It is the simplest proactivity primitive - and the
  one most prone to spam without suppression rules.

### 3. The recurring architecture (what all of this converges on)

```
event sources (board, repo, calendar, mail, chat, logs, agent's own runs)
        │
        ▼
ingest → normalize → dedupe/merge  (signature per logical incident)
        │
        ▼
eligibility & suppression (quiet hours, owner scope, sensitivity,
        │                  snooze, expiry, opt-out, already-resolved)
        ▼
candidate (evidence items + "why now" + suggested action + confidence)
        │
        ▼
ranking (expected value = utility × acceptance prior − interruption cost)
        │
        ▼
decision gate (autonomy level: suggest / draft / approve / act)
        │
        ▼
dispatch (card on board, inbox item, chat, notification) + receipts
        │
        ▼
outcome + feedback (accept / dismiss / snooze / complete / undo)
        │
        └──────────► ranking & suppression learn
```

Two properties matter more than the model choice:
1. **Idempotent, durable execution** - at-least-once delivery with operation
   identity so a restart cannot double-act.
2. **A full audit trail** - source → eligibility → suppression reason or
   candidate → approval → actual delivery/effect.

### 4. Design principles that keep proactive systems trustworthy

1. **Silence is a first-class output.** Score precision (unique correct
   alerts / delivered alerts) and detection rate (incidents detected /
   eligible incidents) with raw denominators. An empty denominator is
   undefined, not perfect.
2. **Evidence-conditioned suggestions.** Every card should carry its evidence
   items, the trigger event, and a ranking rationale. A suggestion the user
   cannot audit gets dismissed.
3. **Autonomy ladder, risk-tiered.** Suggest → draft → act-with-approval →
   act-autonomously-with-audit-and-rollback. Approval should gate *irreversible,
   external, or costly* effects only.
4. **Interruption budget.** Approval fatigue is real: roughly 93% of permission
   prompts get approved, and attention collapses after ~50 prompts. Batch,
   pre-authorize, and use execution boundaries instead of per-action confirmations.
5. **Feedback closes the loop.** Accept/dismiss/snooze must change future
   ranking and per-signature suppression, or the inbox degrades into noise.
6. **Quiet hours, expiry, snooze, revocation and opt-out** are table stakes,
   per user, per channel, per workspace.
7. **Deterministic triggers over vibes.** Event-driven (column transitions,
   new issues, failed runs, stale cards) beats a heartbeat that always speaks.
   Heartbeats are for *checking*, not for *speaking*.
8. **Scope discipline.** Multi-tenant isolation (company → workspace →
   project → board → card) and least-privilege tool grants per autonomy level.
9. **Score autonomous actions separately from suggestions.** A great suggester
   is not evidence of a safe actor.
10. **Ground in the org's knowledge.** Company-level proactivity needs the
    knowledge graph (docs, OKRs, ownership), not just the board.

### 5. The kanban/project/company proactive feature catalog

Synthesized from the products and papers above; each item is a plausible
Phoenix capability. IDs are local to this document (PF = proactive feature).

#### A. Board-level (card/lane events)

| ID | Feature | Trigger | Suggested action | Autonomy default |
|---|---|---|---|---|
| PF-A1 | Stale card detection | Card in "in progress" beyond expected time with no activity | Nudge owner, ask for status, offer to split/close | Suggest |
| PF-A2 | Blocked-card escalation | Card marked blocked / dependency unresolved | Ping blocker owner, propose unblock steps, escalate after SLA | Suggest |
| PF-A3 | Triage intelligence | New card created | Suggest lane, assignee, labels, duplicates, linked customer signal | Suggest (auto-apply when confidence high) |
| PF-A4 | WIP-limit breach | Column exceeds limit | Warn, propose what to pull/finish first | Suggest |
| PF-A5 | Review-queue aging | Card in review > N hours | Remind reviewer, detect merge conflicts, draft review checklist | Suggest |
| PF-A6 | PR/commit linkage | Card linked to branch/PR | Update card status from CI/review events, flag failing checks | Act (internal) |
| PF-A7 | Deadline windows | Due date entering bounded window | Notify with context, propose plan to hit it | Suggest |
| PF-A8 | Meeting/chat → cards | Notes or threads contain commitments | Draft cards for approval | Draft |
| PF-A9 | Customer feedback → issue | Support ticket / feedback arrives | Synthesize into a triage card with customer attached | Draft |
| PF-A10 | Duplicate/merge detection | Similar cards appear | Propose merge with diff of requirements | Suggest |
| PF-A11 | Card completion hygiene | Card moved to done | Check acceptance criteria, linked PR merged, docs updated; reopen if not | Act (internal) |
| PF-A12 | Agent-assignment loop | Card assigned to an agent | Run agent, produce draft PR/artifact, report checklist on card | Act, with approval for merge |

#### B. Project-level

| ID | Feature | Trigger | Output |
|---|---|---|---|
| PF-B1 | Project status draft | Cycle boundary / on request | Progress, risks, blockers from real card data |
| PF-B2 | Milestone risk prediction | Velocity + open scope drift | Early warning with evidence cards |
| PF-B3 | Cycle planning assist | Planning window | Cluster backlog themes, propose scope, flag over-commitment |
| PF-B4 | Spec drafting | New initiative with related issues | Spec skeleton extracted from related cards/customer requests |
| PF-B5 | Dependency graph analysis | Cross-project links | Critical path, orphaned dependencies, ripple risk |
| PF-B6 | Retro synthesis | Cycle close | Themes from comments, repeated blockers, action items |
| PF-B7 | Release readiness | Release card | Checklist: merged PRs, failing tests, open blockers, changelog |
| PF-B8 | Standup digest | Daily | What moved, what is stuck, who needs help - one message |

#### C. Company-level

| ID | Feature | Context needed | Output |
|---|---|---|---|
| PF-C1 | OKR/initiative health | Goals + project rollups | "At risk" list with evidence, portfolio view |
| PF-C2 | Cross-team bottleneck detection | Board events across teams | Review queue, dependency stalls, overloaded owner |
| PF-C3 | Weekly leadership digest | All of the above | Decisions needed, risks, wins - ranked by impact |
| PF-C4 | Org knowledge grounding | Docs, owners, glossary | Suggestion quality tied to company vocabulary and ownership |
| PF-C5 | Agent budget/cost monitor | Run usage | Spend per agent/project, anomaly alerts, budget gates |
| PF-C6 | Compliance & audit receipts | Candidate/outcome records | Exportable trail of every autonomous action |
| PF-C7 | Role agents (SOP) | Role definitions | PM agent, QA agent, chief-of-staff agent with explicit SOPs |
| PF-C8 | Onboarding/ownership map | Code owners, team docs | Route cards to the right owner; detect single-owner risk |

---

## Part II - Phoenix codebase analysis

### II.1 The proactive plugin family

Four crates under `crates/plugins/proactive/`:

| Crate | Purpose |
|---|---|
| `phoenix-proactive` | The proactive engine: signals, judgment, watch rules, briefs, approval-gated actions. Owns the whole domain model. |
| `phoenix-superagent` | Larger autonomous agent runtime backed by SurrealDB (sources, workers, policy, receipts, autopilot), ~500 unit tests across the family. |
| `phoenix-superagent-core` | Graph/DAG, memory, a2a, plugin contracts extracted from the superagent. |
| `phoenix-superagent-integrations` | CI, pull-request, ids and stage integrations. |

Registered by the host at `crates/hosts/phoenix-host-composition/src/lib.rs:1208`
and `crates/hosts/phoenix-cli/src/server/serve.rs:1184-1198`.

### II.2 Domain model (all in `phoenix-proactive/src`)

| Type | Location | Role |
|---|---|---|
| `SignalKind` | `signal.rs:57` | 23 event kinds (`RunFailed`, `ApprovalWaiting`, `WatchTriggered`, `AnomalyDetected`, `GoalDiscrepancy`, `SecurityAlert`, `ExternalWebhook`…), each with `default_severity()` (`:141`) and a deliberately narrow `autonomous_eligible()` (`:169`). |
| `Signal` | `signal.rs:182` | Ingested event: kind, severity, dedup signature, summary/detail, owner, timestamp, context, source, `Strength` (Explicit/Inferred, only lowerable). |
| `SuggestionCard` | `inbox.rs:33` | User-facing card: recommended action, autonomy level, confidence, status, snooze/expiry, priority, score version, rationale, evidence trail, signal kind, shadow flag, policy version. |
| `SuggestionInbox` | `inbox.rs:92` | In-memory cache + optional durable `ProactiveCandidateRepository`; push/dedup/suppress, approve/reject/snooze, listing, expiry pruning. |
| `ProactiveConfig` | `policy.rs:103` | Every tuning knob: tick interval, min gap, daily caps, quiet hours, autonomous mode/cap, judgment mode, brief times, TTL, severity floor, dedup window, muted kinds, attention budget, batching, model-call cap, trust ladder, predictor/anomaly/routine/insight toggles, policy version. |
| `AutonomyLevel` | `mandate.rs:5` | L0 Observe → L5 Workflow Mandate ladder. |
| `OperatorMandate` | `mandate.rs:15` | Budgeted, expiring authorization: level + action kind + USD budget + policy version. |
| `SensitivityModel` | `feedback.rs:79` | Learned per-kind accept probability, "wants less", cooldown multiplier, weight, mute flags. |
| `FeedbackDecision` | `feedback.rs:9` | Accept / Reject / Ignore / Snooze. |
| `CardDispatcher` | `dispatch.rs:38` | Delivery trait; production impl is `KanbanCardDispatcher` in `phoenix-ticket-worker`; `RecordingDispatcher` is the test double. |
| `DispatchContext` | `dispatch.rs:8` | Signature, signal kind, verdict, priority, policy version, shadow. |
| `EvidenceItem` | `evidence.rs:7` | Provenance record capped at 32 items, oldest dropped. |
| `ProactiveEngine` | `engine.rs:141` | Orchestrator: inbox/config/sensitivity + attention ledger, habit model, insight store, anomaly detector, routine miner, goal tracker, trigger registry, trust ladder, watches, dedup, counters, dispatcher, event sink, durable learned state. |

### II.3 The pipeline as implemented

1. **Ingestion** - `ProactiveEngine::tick_full` (`engine.rs:483`). Signals arrive from HTTP, the durable signal queue (`enqueue_signal` / `process_pending_signals`), the changefeed parser, kanban blocked-card harvesting in the CLI host, anomaly detection, watch rules and habit-model predictions. Owner isolation drops foreign signals (`engine.rs:506-514`). Learning (`learn()`, `engine.rs:1042`) updates the habit model, routine miner and insight store.
2. **Suppression gate** - `GatePolicy::decide` (`policy.rs:304-371`) applies, in order: paused → muted kind → admission matrix → dedup window → daily cap → min gap → duplicate pending → quiet hours (Urgent exempt) → severity floor → learned sensitivity. Outcomes: `Admit` / `Defer` / `Drop`.
3. **Judgment** - heuristic judge (`judgment.rs:105`) or model-assisted judgment capped per tick; `clamp_judgment` (`engine.rs:872-925`) demotes Act→Ask unless the kind is autonomous-eligible, trust ≥ L4 and autonomous mode permits it. Kill switch demotes Act→Ask.
4. **Arbitration/scoring** - `score()` (`arbitration.rs:69-97`): urgency .30 / impact .25 / trust .25 / safety .20 minus attention cost, `EMIT_FLOOR = 45.0`. `arbitrate()` splits into emitted/batched/deferred; Note verdicts never interrupt.
5. **Card creation** - `card_from_candidate` (`engine.rs:1146`), digest card (`:1188`), shadow flagging in Observe mode with inferred strength.
6. **Dispatch** - `engine.rs:668-758`: autonomous daily cap → inbox push → dedup check → `CardDispatcher::dispatch`; dispatcher failures are counted, never fatal. Events: `proactive.card.emitted`, `proactive.card.batched`, `proactive.brief.rendered`, `proactive.trust.changed`.

### II.4 Policy, budgets and approval gates

- **Autonomy modes**: Off / Observe / ReversibleOnly / Full (`policy.rs:8`); ceiling is L4 (L2 for Off/Observe) via `autonomy_ceiling` (`engine.rs:1367`).
- **Mandates** enforce level, action kind, USD budget, expiry and policy version.
- **Budgets**: attention ledger, daily card cap, autonomous action cap, per-tick model-call cap, plugin attention budget.
- **Approval**: trust ladder L2-L4 (promotion needs 8 decisions at ≥80% accept), bootstrap autonomy, kill switch, readiness gate on mutation routes, mandate/plan gate, shadow cards never dispatched.

### II.5 Goal and plan machinery

Two separate mechanisms:
- **In-plugin goal tracker** (`goals.rs`): desired states Equals/AtLeast/AtMost/FreshWithin, discrepancy → signal after a grace period. *No production caller today.*
- **Durable promotion → plan digest → approval → activation**: contract in `phoenix-storage-contracts/src/contracts/proactive_candidates.rs` (`reserve_goal` :218, `approve_plan` :277, `current_plan_digest` :284, `activate_approved_plan` :290); implementation in `phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs` (goal reservation :2268, SHA-256 plan digest :2855, approval :2914, activation :3132 with tamper re-hash and a required finite execution budget); HTTP routes `/api/proactive/candidates/{id}/promote|promote/plan|plan/digest|plan/approve|plan/activate` in `phoenix-api-cognitive/src/cognitive/proactive.rs`.

### II.6 Tests and coverage

~163 unit tests in `phoenix-proactive` plus one DB-backed integration test (`tests/durable_authority.rs`: one suggestion per signal across live/sweep/restart, owner isolation, decisions survive restart). The superagent family adds ~500 unit tests. Heavy coverage on engine ticks, gate policy, judgment clamping, trust ladder, attention, prediction and inbox behavior.

### II.7 Gaps found in the engine core

- **Advertised but unwired**: the manifest declares changefeed consumption, goal management, trigger registration and watch rules, but `parse_changefeed_event` has no production caller, and `add_goal`/`check_goals`/`set_watches`/`register_trigger` are called only from tests.
- **`BotNotificationPreferences`** is implemented and tested but never reaches the engine - per-bot quiet hours/priority floors are dead code today.
- **Attention context is discarded** by `arbitrate()` (`let _ = attention;`).
- **L5 Workflow Mandate is unreachable** - both trust ladder and autonomy ceiling cap at L4.
- **Silent model fallback** - a failed model-assisted judgment falls back to heuristics with no log or counter.
- **Lint suppression in the family** - `phoenix-superagent/src/lib.rs:1` has `#![allow(unused_imports, dead_code)]`, contrary to the repo policy.
- **Split authority** - plan approve/activate live in the host API + storage repositories, not the proactive plugin, so the engine cannot itself reserve goals or activate plans.
- **Panic path** - `.expect("candidate validation requires a source event id")` in `proactive_repository.rs:2357`.
- No TODO/FIXME markers in the family; the gaps are silent omissions, not explicit stubs.

### II.8 HTTP API and persistence layer

**Routes.** 24 routes under `/api/proactive/*` in
`crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs:17-64`:

- Signals: list, enqueue, retry dead-letter, signal events.
- Candidates: list, create (201/200 dedup/202 suppressed), show, events, outcomes
  (read + record feedback), accept / dismiss / snooze / unsnooze / complete.
- Promotion: `promote`, `promote/plan`, `plan/digest`, `plan/approve`,
  `plan/activate`.
- Notifications: preferences (get/put), receipts.
- Observability: `/api/proactive/metrics`, `/api/proactive/goals/{id}/events`.

Plus the plugin's own namespace `/plugins/phoenix.proactive.core/v1/*`
(inbox, approve/reject/snooze/ignore, mandates/evaluate, config, attention,
feedback, insights, trust, predict, brief, eval/replay, status, kill-switch,
tick) and the graph-engine's `GET /proactive/inbox`.

**Repository contract.** `ProactiveCandidateRepository`
(`phoenix-storage-contracts/src/contracts/proactive_candidates.rs:200-325`):
candidate lifecycle + decisions, signal queue, reconciliation, notifications,
plan approval, goal audit, metrics, outcomes. Implemented by
`SurrealProactiveCandidateRepository`
(`phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs`,
trait impl at 1871-3717) and forwarded by the storage facade.

**Schema.** `phoenix-storage-schema/migrations/0018_proactive.surql` defines 11
tables: `proactive_candidate`, `proactive_candidate_event`,
`proactive_signal_receipt`, `proactive_signal_inbox`, `proactive_signal_event`,
`proactive_source_cursor`, `proactive_notification_preference`,
`proactive_notification_outbox`, `proactive_plan_approval`,
`proactive_goal_event`, `proactive_outcome`. Later migrations add per-owner
cursors (0024/0028), indexes (0108) and `PERMISSIONS NONE` hardening (0109).

**Data model highlights.** Candidate record key is
`pcand_<sha256(owner, dedup_key)>`, default expiry 72 h, priority =
`100 × (0.30·urgency + 0.25·impact + 0.25·confidence + 0.20·(1−risk))`.
Signals are leased with max 8 cycle attempts before dead-letter. Promoted goals
start `draft` with a hard-coded budget (120k tokens, 500k micros, 24 steps, 40
tool calls, 600 s wall clock).

**Ownership.** Every query is owner-filtered and cross-owner isolation is
integration-tested. Tables are `PERMISSIONS NONE`, so isolation is purely
application-enforced. The plan endpoints require an owner-bound session; the
other routes accept any principal that `resolve_owner` maps to an owner
(including the single-user fallback).

**Wiring.** The same repository instance feeds the API state, the proactive
plugin tick loop (`process_pending_signals`), the memory-lifecycle worker and
the host reconciliation/kanban signal worker
(`crates/hosts/phoenix-cli/src/server/serve.rs:4231-4322`).

**Gaps in the API/storage layer:**
1. No HTTP-level tests for any of the 24 routes.
2. No pagination beyond `limit`; event lists are fixed at 100/200.
3. No `GET /api/proactive/signals/{id}`; worker-only operations have no route.
4. Validation split between routes and repository; `CreateBody` shared between
   candidate upsert and signal enqueue with different requirements.
5. No workspace scoping in the API or `proactive_candidate` schema - two
   workspaces under one owner share one dedup space.
6. Authorization inconsistency: plan endpoints require an owner-bound session,
   but decisions/create/promote/metrics/preferences do not.
7. Brittle error mapping: `retry_signal` distinguishes 409 from 500 by
   substring-matching error text.
8. `set_notification_preferences` sends an empty `updated_at`, relying on the
   SurrealDB implementation to overwrite it.
9. Metrics are approximate: decisions derived from current statuses, and
   `suppressed` conflated with `failed`.
10. Trait default no-ops (`goal_events`, `metrics`, `record_outcome`,
    `outcomes`) can silently return empty 200 responses.

### II.9 Frontend surfaces

**Proactive workspace** - `frontend/src/components/sections/ProactiveSection.tsx`
(~1,450 lines, five tabs: Engine, Agenda, Signals, Notifications, New
proposal), backed by `frontend/src/lib/proactive.ts` (~700 lines) covering the
agenda API, the `phoenix.proactive.core` plugin API and the superagent
overview. Every call rejects on failure; absent numbers stay `null`, never 0.

**Agenda flows** - candidate cards with status-dependent actions
(proposed → accept/snooze/dismiss; accepted → create goal, create plan, review
digest, complete; snoozed → unsnooze), per-card feedback (useful / not useful /
false positive), events and outcomes history, and an inline plan-review flow:
digest → budget + task graph → approve exact plan → activate (two clicks,
"nothing here authorizes work").

**Engine tab** - status badges, 8 stat cards (ticks, signals, emitted, pending,
kanban dispatched, shadow, dispatch failures, trust changes), config editors
(autonomous mode, judgment mode, attention state), kill switch, superagent
overview, and an "Emit signal" form across all 23 signal kinds.

**Notifications** - a single `NotificationsBell` in the top bar (polls every
20 s), with a pure rules model (`notifications-model.ts`: priority ladder,
quiet hours incl. midnight-crossing, bounded 3-toast stack, day grouping in
the operator's calendar), sound and desktop popups, and a second, separate
proactive notification policy (enabled, min priority, quiet hours, timezone)
plus delivery receipts inside the Proactive view.

**Inboxes** - four distinct inboxes coexist: the Proactive agenda/signal
inbox, the Messages inbox (6 scopes, attention ordering approval > input >
failure > running > unread), the TeamOps agent mailbox, and the bot DM inbox.

**Kanban** - `KanbanSection.tsx` (~2,400 lines): 8-stage local board
(Backlog, Ready, Doing, Blocked, Review, Testing, Approval, Done) merged with
the server card store, drag/drop + arrow moves with versioned compare-and-set,
swimlanes, bulk move/scope, WIP limits, recurring cards, card editor with
dependencies/estimate/deadline, CSV export, SSE live pill, company/project
scoping, flow-history read. `CompanyBoardPanel.tsx` is the company-level
5-column board with an approvals card.

**Workflows** - `WorkflowsSection.tsx` (~2,500 lines) with workflows, dynamic
graph, runs & events, goals, missions, checkpoints & jobs; the client
(`workflows.ts`, ~1,200 lines) covers the full run lifecycle including
approvals, replan, compensation, replay and durability.

**Frontend tests** (unit, .mjs): proactive status/contract honesty tests pin
the client to the Rust wire shapes (signal kinds read from `signal.rs`,
attention states from `attention.rs`, no invented counters); notifications
model plus preference honesty; inbox failure honesty; 15+ kanban tests
(identity, merge semantics, projections, conflicts, persistence, WIP); and
workflow observability/honesty tests.

**Frontend gaps:**
1. The plugin suggestion inbox (`fetchProactivePluginInbox`) has no UI, and
   there is no client at all for deciding on a `SuggestionCard`.
2. Trust ladder and insights clients exist but have no UI.
3. No digest UI; per-type notification switches missing (only global/sound/
   desktop).
4. Snooze is hardcoded to 24 h.
5. Metrics grid omits completion rate, proposed/snoozed/expired counts,
   queued signals, suppressed notifications, decisions and feedback totals.
6. Kanban flow history is fetched and discarded - no throughput/cycle-time chart.
7. Approvals are fragmented across five surfaces; no single "everything
   awaiting a human" queue, and no link from a promoted proactive goal to the
   Workflows Goals panel.
8. No company/project view of proactive candidates (Kanban has scoping,
   Proactive does not).
9. Company kanban lacks drag/drop and filters.
10. Superagent "needs a person" tickets are read-only.
11. No unified "needs attention" inbox across the four inboxes.
12. Proactive notification receipts are display-only (no retry/ack).

### II.10 Configuration, registration, documentation and requirement status

**Configuration.**
- `ProactivePluginSettings` (`phoenix-proactive/src/plugin.rs:26-60`):
  `enabled` (true), `tick_seconds` (20, 1..=3600), `attention_budget` (12,
  ≤1000), `bootstrap_autonomy` (None), `signal_batch_limit` (20, 1..=200),
  `watch_board_ids` (empty - no board watched). `deny_unknown_fields`.
- `ProactiveConfig` (`policy.rs:103-183`): runtime policy (min gap 45 min,
  4 items/day, quiet 22:00-08:00, autonomous mode ReversibleOnly, daily cap 8,
  heuristic judgment, 72 h TTL, severity floor Notable, 240 min dedup window,
  batching, model-call cap, trust ladder, predictor/anomaly/routine/insight
  toggles). Served by the plugin's `GET/PUT /config`, not a TOML section.
- `SuperagentConfig` (`phoenix-superagent/src/config.rs:24-54`): workers (3),
  limits, capabilities, cron and fs-watch sources, projects, intelligence.
- **No proactive or superagent entry exists in any shipped TOML** - not in
  `phoenix.toml`, `phoenix.toml.example`, or `config/catalogs/`. The docs
  (`docs/user/AUTOMATIONS.md:59`) point operators to settings that are absent.

**Requirement status (P01-P12, production plan §18.2).** The trials are
defined (feature off, opt-in blocked card, duplicates/restart, failure recovery,
re-block, second workspace, quiet hours, resolved-before-delivery, revoked
authority, capacity overflow, dismiss/snooze/opt-out persistence, self-trigger
loop) but **no per-trial PASS/FAIL record exists anywhere**. They are tracked
only through finding **F11**, which is `FIXED_PENDING_VERIFICATION` in
`PHOENIX_BUG_TRACKER.md:21` (claimed: 152 unit + 1 real-store integration,
clippy clean; open: serve.rs handoff build-unverified, `watch_board_ids` must be
configured) and still listed as an open P0 blocker in
`PHOENIX_RELEASE_READINESS.md:31`. `PHOENIX_LIVE_TEST_RESULTS.md` has no
proactive rows.

**Plugin registration.** Manifest is in code (`plugin.rs:206-231`): ID
`phoenix.proactive.core`, 13 capabilities (`proactive.watch`,
`proactive.goal.manage`, `proactive.changefeed.consume`, …), services
`phoenix.proactive.inbox` and `phoenix.proactive.engine`. Superagent
(`phoenix.superagent`) registers separately. Both are built in
`crates/hosts/phoenix-cli/src/server/serve.rs` only when enabled, with the
blocked-card signal worker reading `watch_board_ids` (`serve.rs:1785-1810`,
`4234-4266`).

**Documentation.** Primary: `docs/architecture/PROACTIVE_ENGINE.md`
(components, tick pipeline, approval/safety, limitations). Supporting:
`MULTI_AGENT.md`, `DATA_FLOW.md`, `TOOL_EXECUTION.md`, `FEATURE_MATRIX.md`
(proactive engine `I`, changefeed `E`), `AUTOMATIONS.md`.

**Gaps:**
1. No P01-P12 evidence; F11 unverified and still a P0 release blocker.
2. Blocked-card harvesting is inert by default (`watch_board_ids` empty
   everywhere).
3. No example TOML for either plugin; docs point at nonexistent settings.
4. No proactive integration test target under `tests/integration`; the two
   relevant files there (`graph_engineering_tests.rs`, `superagent_tests.rs`)
   are orphaned per the orphan-test baseline.
5. Stale documentation: `PROACTIVE_ENGINE.md` still claims an in-memory inbox
   and 140 tests (tracker says 152 + 1); `FEATURE_MATRIX.md` repeats 140;
   `AUTOMATIONS.md` repeats the in-memory claim.
6. Stale plan checkboxes: proactive API endpoints, tools and crate are marked
   unchecked though they exist.
7. TRU2-8 (status dishonesty) and LIF2-15 (swallowed candidate upsert failure)
   are recorded only in `PHOENIX_SWEEP_FINDINGS.md`, not the bug tracker.
8. Declared-but-dead surface: changefeed consumer unused outside the crate;
   32 trigger families partly live; per-bot notification preferences have no
   host route.

### II.11 Kanban dispatch, ticket work and scheduling

**End-to-end wiring** (`crates/hosts/phoenix-cli/src/server/serve.rs`):

- *Forward*: `ProactiveEngine::tick_full` → `SuggestionCard` in the inbox →
  `KanbanCardDispatcher::dispatch` creates a Kanban card → `TicketWorker::work_next`
  polls `ready` cards → `ServerAutonomousTicketExecutor` runs an agent turn
  (90 s timeout) → `DurableReceiptTicketReportVerifier` checks the run receipt
  → the card moves to review/blocked/done → `ProactiveEngine::record_feedback`.
- *Reverse*: a 30 s host sweep lists `blocked` cards on configured boards and
  enqueues them as proactive signals.

**`KanbanCardDispatcher`** (`phoenix-ticket-worker/src/ticket_worker/kanban_dispatch.rs`):
write-only (never reads the board); board fixed at construction (`default`);
verdict maps to column (`ask`→Approval, `suggest`→Ready, `act`→InProgress, else
Backlog); priority bands (≥75 urgent, ≥55 high, ≥35 medium, else low); a
`[proactive] card=… signature=… kind=… verdict=… policy_version=…` description
marker plus at most 10 evidence lines; JSON metadata in `evidence`
(`proactive_card_id`, …) whose write error is discarded; shadow cards are
refused. Kanban cards have no label field - `phoenix.proactive` is the actor
name and `proactive_card_id` is the de-facto tag.

**Ticket worker** (`worker_loop.rs`): driven by a 15 s host ticker (the configured
`poll_seconds` is dead); claims only `ready` cards whose assignee matches, or
unassigned when `claim_unassigned`, with `proactive_only` requiring
`proactive_card_id` in evidence; moves to InProgress with a claim note and a
race re-check; executes; applies the report only after durable receipt
verification. Feedback is recorded only for `Ready` (Accept) and `Dropped`
(Ignore) - `Blocked` and `Failed` are silent to the engine.

**Scheduling stacks** - four parallel systems with no shared admission or
deduplication: the scheduler kernel (inert Phase-1 feature registry), the
durable `Scheduler` (`scheduled_job` tables, catch-up policy), the
`AutomationService` (at/every/cron jobs, leases, heartbeats, retry/backoff,
auto-disable after 10 consecutive failures), and the orchestrator
`CronScheduler`/`TaskScheduler`, plus Kanban recurring cards.

**Multi-tenancy**: owner is the primary boundary (every repository is
owner-scoped). `ProactiveScope` carries a `workspace_id` but persists it only
inside evidence JSON. Kanban cards carry `company_id`/`project_id`, and boards
scope by convention (`default`, `project:<id>`, `company:<id>`) - but
`project_board()` has no callers, and the proactive dispatcher/worker are not
company- or project-scoped.

**Tests**: dispatcher mapping and shadow refusal; worker claim→review→feedback;
durable receipt runs once; missing receipt parks without reward; evidence-write
failure; claim race; engine dispatcher/shadow/failure tests; Kanban
scope/WIP/dependency/company tests; automations claim/retry/auto-disable tests.
No host test covers the proactive ticket worker or the blocked-card sweep.

**Gaps:**
- No board-event consumers: everything polls. No column-transition triggers
  exist (company-workspace `CardMovedTo` rules only fire when the workspace
  itself moves a card, not from the Kanban event stream).
- No project-level aggregation; proactive work always targets board `default`.
- Durable candidates approved through the API are never dispatched to Kanban -
  only cards emitted during a tick are.
- Verdict/column mismatch: `ask`/`act` cards land in Approval/InProgress, but
  the worker only claims Ready, so they never execute.
- A discarded metadata-write error can strand a card outside `proactive_only`
  claiming.
- No retry path for failed tickets; the blocked sweep can re-signal the same
  stuck card, feeding a loop.
- Feedback is one-way and partial.
- `poll_seconds` is dead configuration; there is no lane/swimlane in the backend.
- Automations cannot touch Kanban; the scheduler kernel is not wired.

## Part III - Gap analysis and recommended roadmap

### III.1 Maturity scorecard

| Layer | State today | Basis |
|---|---|---|
| Signal→card engine | Strong core, several dead branches | 163 unit tests; changefeed, goals, watches and trigger registry unwired |
| Durable authority | Real | 11 tables, signal queue with retries, plan-digest chain, restart-safe integration test |
| Autonomy and safety | Strong on paper | Trust ladder, mandates with USD budgets, kill switch, sensitivity model; L5 unreachable |
| Dispatch loop | Working but narrow | One board, Ready-only claims, partial feedback |
| Board awareness | Minimal | Only blocked cards, polled every 30 s; no transition triggers |
| Project awareness | Absent | `project_board()` unused; candidates are not project-scoped |
| Company awareness | Adjacent plumbing only | Company workspace has boards and `CardMovedTo` rules, but they are not fed by board events; no portfolio agent |
| Operator UI | Broad but incomplete | Suggestion-inbox decisions, trust and insights have no UI; approvals fragmented across five surfaces |
| Verification | Weakest layer | No HTTP-level tests, P01-P12 unrecorded, F11 still a P0 release blocker |

### III.2 What the 2026 convergence implies for Phoenix

The market has converged on three loops Phoenix only half has: **triage
intelligence on new work items** (Linear suggests team/assignee/labels/
duplicates and fires automations on column transitions), **assignment as the
launch button** (GitHub Copilot and Linear delegate an issue to an agent that
returns a reviewable artifact), and **company-context agents** (WorkBoard's
chief-of-staff / portfolio-analyst roles over an OKR graph). Phoenix already
owns the harder part - a durable, audited, autonomy-gated proactive engine with
a real approval chain - but it is wired to a single default board, reacts only
to blocked cards, and has no project or company context in the candidate model.
The largest wins come from connecting the engine it already has to the board
events, project scopes and company rollups the rest of the product already
models.

### III.3 Critical loop breaks (fix before any new feature)

| ID | Break | Detail | Owner |
|---|---|---|---|
| B1 | Approved candidate never reaches the board | `/api/proactive/candidates/{id}/accept` records a decision; only tick-emitted cards are dispatched. The reverse path (blocked card → candidate) has no forward completion. | `phoenix-proactive`, `phoenix-ticket-worker` |
| B2 | Ask/Act cards are never worked | Dispatcher maps `ask`→Approval, `act`→InProgress; worker claims only Ready. A card that asked for approval is unreachable by any worker. | `phoenix-ticket-worker` |
| B3 | No board events | `KanbanService::subscribe` is used only by the SSE endpoint. Stale, review-aging, WIP and triage signals cannot exist without consuming `card_created`/`card_moved`/`card_updated`. | `phoenix-kanban` |
| B4 | Feedback is partial | Only Ready/Dropped reach `record_feedback`; Review/Approval decisions, blocks and failures never train sensitivity or trust. | `phoenix-ticket-worker` |
| B5 | Workspace scope missing in candidates | `proactive_candidate` has no workspace column; one owner's workspaces share a dedup space. P06 (second workspace) cannot pass as specified. | `phoenix-storage-schema`, `phoenix-api-cognitive` |
| B6 | Board harvesting is off by default | `watch_board_ids` defaults to `[]` and appears in no TOML or doc example; the host warns and idles. | config + docs |
| B7 | Silent failures | Model fallback unlogged, evidence update discarded, swallowed candidate upsert (LIF2-15), status dishonesty (TRU2-8). | `phoenix-proactive`, `phoenix-cli` |
| B8 | P01-P12 unverified | No trial has a PASS/FAIL record; F11 is `FIXED_PENDING_VERIFICATION` and still a release blocker. | verification |

Acceptance for Phase 0: every P01-P12 trial has a recorded result with a
command, revision and evidence; B1-B8 are closed or explicitly re-scoped.

### III.4 Feature gap catalog

Legend: **Missing** = no implementation; **Partial** = some plumbing exists but
no proactive behavior is wired; **Have** = implemented and reachable.
Priority follows the phase plan in III.5.

| PF ID | Feature | Phoenix today | Owning plugin(s) | Priority |
|---|---|---|---|---|
| A1 | Stale-card detection | Missing (Kanban has timestamps/metrics, no signal) | `phoenix-kanban` + `phoenix-proactive` | P1 |
| A2 | Blocked-card escalation | Partial: blocked cards are harvested, but no SLA, no blocker-owner ping, and re-signal loop risk | `phoenix-kanban`, `phoenix-proactive` | P1 |
| A3 | Triage intelligence | Missing | `phoenix-kanban` + `phoenix-proactive` | P1 |
| A4 | WIP-limit breach | Partial: WIP limits exist in service/UI, no signal | `phoenix-kanban` | P2 |
| A5 | Review-queue aging | Missing | `phoenix-kanban` | P1 |
| A6 | PR/commit linkage | Partial: superagent has CI/PR integrations and cards hold evidence fields; no bridge | `phoenix-superagent-integrations`, `phoenix-kanban` | P2 |
| A7 | Deadline windows | Partial: deadline field in UI, no signal | `phoenix-kanban` | P1 |
| A8 | Meeting/chat → cards | Missing | `phoenix-proactive` + messaging plugins | P3 |
| A9 | Customer feedback → issue | Missing | `phoenix-proactive` + inbound integration | P3 |
| A10 | Duplicate/merge detection | Missing | `phoenix-kanban` | P2 |
| A11 | Completion hygiene | Missing | `phoenix-kanban` | P2 |
| A12 | Agent-assignment loop | Partial: worker executes proactive Ready cards with receipt verification; no merge gate | `phoenix-ticket-worker` | P1 |
| B1 | Project status draft | Missing | `phoenix-projects` + `phoenix-proactive` | P2 |
| B2 | Milestone risk prediction | Missing | `phoenix-projects` | P2 |
| B3 | Cycle planning assist | Missing | `phoenix-projects` | P2 |
| B4 | Spec drafting | Missing | `phoenix-projects` | P3 |
| B5 | Dependency graph analysis | Partial: dependencies exist on cards; no analysis | `phoenix-kanban` | P2 |
| B6 | Retro synthesis | Missing | `phoenix-projects` | P3 |
| B7 | Release readiness | Partial: workflows/checkpoints exist; no board link | `phoenix-projects` + `phoenix-scheduler` | P3 |
| B8 | Standup digest | Partial: brief machinery (`brief.rs`, brief times) exists | `phoenix-proactive` | P2 |
| C1 | OKR/initiative health | Missing | `phoenix-company-workspace` + `phoenix-proactive` | P3 |
| C2 | Cross-team bottleneck detection | Missing | `phoenix-company-workspace` | P3 |
| C3 | Leadership digest | Missing | `phoenix-company-workspace` | P3 |
| C4 | Org knowledge grounding | Partial: superagent memory + projects; not connected to proactive | `phoenix-superagent-core` | P3 |
| C5 | Agent budget/cost monitor | Partial: USD budgets in mandates, usage tracking; no anomaly monitor | `phoenix-proactive` | P2 |
| C6 | Compliance/audit receipts | Partial: goal events + outcomes stored; no export or retention policy | `phoenix-storage-evolution-repos` | P2 |
| C7 | Role agents (SOP) | Partial: superagent roles/projects exist | `phoenix-superagent` | P3 |
| C8 | Ownership map | Partial: `OWNERS.toml`, bot roster; not connected | `phoenix-company-workspace` | P3 |

### III.5 Recommended roadmap

#### Phase 0 - Make the loop true (P0)

1. **B1 - Dispatch approved candidates.** On `accept` (or a new `dispatch`
   action), build the card via `authority::card_from_candidate` and send it
   through the configured `CardDispatcher`, recording the dispatched card id on
   the candidate event. *Acceptance*: blocked card → candidate → accept → card
   on board → worker claims it; P03-style restart test stays at one logical
   suggestion.
2. **B2 - Reachable Approval/InProgress cards.** Either teach the ticket worker
   to park `Approval` cards until an operator decision, or map `ask` to a
   Ready card with an approval gate inside execution. No proactive card may be
   unreachable. *Acceptance*: a P02-style `ask` card is either executed or
   explicitly parked with an operator-visible reason.
3. **B3 - Kanban event signals.** Subscribe the proactive plugin (or the ticket
   worker) to `KanbanService::subscribe` and translate `card_created`,
   `card_moved`, `card_updated` into `SignalKind::ExternalWebhook`/custom
   signals with a stable signature. *Acceptance*: moving a card into Review
   produces exactly one signal; duplicates coalesce.
4. **B4 - Complete feedback.** Record feedback for Review/Approval decisions,
   Blocked and Failed outcomes with distinct decisions. *Acceptance*:
   sensitivity and trust events change on block/failure; no silent path.
5. **B5 - Workspace scope.** Add a workspace column to `proactive_candidate`
   and signal inbox, filter every query by it, and include it in dedup keys.
   *Acceptance*: P06 passes with two workspaces under one owner.
6. **B6 - Ship configuration.** Add documented `[plugins."phoenix.proactive.core"]`
   and `[plugins."phoenix.superagent"]` examples to `phoenix.toml.example`
   with `watch_board_ids`, and correct the docs that point at nonexistent
   settings.
7. **B7 - Kill silent failures.** Log/count model fallback; propagate the
   evidence update error; fix LIF2-15 and TRU2-8. *Acceptance*: no `let _ =`
   on a must-handle error in the proactive path.
8. **B8 - Execute P01-P12** with the isolated harness, record PASS/FAIL in
   `PHOENIX_LIVE_TEST_RESULTS.md`, and close F11 only with evidence.

#### Phase 1 - Board-aware proactivity (P1)

1. **Signal catalog on board events** (A1, A5, A7, A2): stale card, review
   aging, deadline window, blocked escalation with SLA and blocker-owner
   routing. Each signal gets a signature, severity, evidence items and a
   shadow-mode period before any autonomy.
2. **Triage intelligence** (A3): on card creation, propose assignee, status,
   priority, project/company and duplicate links using existing roster and card
   history. Start as a suggestion card; allow auto-apply only at high
   confidence behind a policy flag.
3. **Assignment loop hardening** (A12): worker retry path for Failed tickets,
   merge/review gate for agent-produced PRs, no re-signal loop on repeated
   blocks (P12 guard).
4. **WIP and duplicates** (A4, A10): WIP breach warning; duplicate/merge
   suggestion with a requirement diff.
5. **Completion hygiene** (A11): verify acceptance criteria and linked PR
   before Done; reopen suggestion otherwise.

#### Phase 2 - Project-aware (P2)

1. **Project scoping** of candidates and boards: actually use
   `project_board(project_id)`, add `project_id` to candidate input and API
   filters (the UI already scopes Kanban by project).
2. **Project digests** (B1, B8): daily standup digest and cycle status draft
   built from board events + card metrics, delivered through the brief
   machinery and the notification outbox.
3. **Risk and planning** (B2, B3, B5): milestone risk from velocity, cycle
   planning with backlog clustering, dependency critical-path analysis.
4. **Cost and receipts** (C5, C6): spend per agent/project from run usage,
   anomaly alerts, exportable audit receipts for every autonomous action.
5. **UI**: project filter on the Proactive agenda; unified "needs attention"
   queue across the four inboxes; trust-ladder and digest UI.

#### Phase 3 - Company-aware (P3)

1. **Company rollups** (C1, C2): initiative/OKR health and cross-team
   bottlenecks from project rollups; company workspace already has the boards
   and `AutomationRuleSet`, so the work is to feed it real board events and
   aggregate upward.
2. **Leadership digest** (C3): weekly "decisions needed / risks / wins",
   ranked by impact, with evidence links down to cards.
3. **Role agents** (C7, C8): chief-of-staff, portfolio-analyst and PM agents
   with explicit SOPs, grounded in the ownership map and org knowledge (C4).
4. **Knowledge grounding** (C4): connect superagent memory/projects to
   proactive ranking so suggestions use company vocabulary and ownership.
5. **Meeting/chat and customer signal intake** (A8, A9) once the board loops
   are trustworthy.

#### Cross-cutting track (all phases)

- **Interruption budget and ranking**: attention cost already exists in
  `arbitration.rs`; feed real delivery/acceptance data into it and expose it in
  config.
- **Shadow mode for every new signal kind** before autonomy (the engine
  already supports shadow cards).
- **Per-signal-kind metrics**: precision (unique correct / delivered),
  detection rate, duplicates, stale alerts, wrong recipients, time to first
  relevant suggestion, interruption cost, autonomous actions scored
  separately. Extend `/api/proactive/metrics` to compute from event history,
  not current statuses.
- **API hardening**: HTTP tests for the 24 routes, pagination, typed errors
  instead of substring matching, consistent owner-bound-session checks.
- **UI completion**: SuggestionCard decisions, plugin inbox, trust ladder,
  insights, digest and per-type notification switches, custom snooze.
- **Documentation truth**: regenerate `PROACTIVE_ENGINE.md` counts and inbox
  claims; update `FEATURE_MATRIX.md`; keep plan checkboxes in sync.
- **New verification trials** proposed alongside P01-P12: P13 stale card,
  P14 WIP breach, P15 triage suggestion, P16 review aging, P17 project digest,
  P18 company rollup, P19 cost anomaly, P20 board-event dedup storm.

### III.6 Definition of success for "proactive on boards, projects and companies"

A release is credible when:
- every P01-P20 trial has a recorded result on an isolated store;
- the board-event → signal → candidate → approval → dispatch → feedback loop
  closes with exactly one logical effect per incident across restarts;
- precision on delivered suggestions is measured per signal kind with raw
  denominators, and autonomous actions are scored separately;
- no proactive card lands in a column no worker can reach;
- workspace, project and company scopes isolate data and route recipients;
- every autonomous action has an audit receipt and a rollback or compensation
  story;
- the UI exposes the same numbers the API computes (the honesty tests already
  enforce this pattern for engine status).

### III.7 Guardrails

- Stay plugin-only: all feature behavior in `phoenix-proactive`,
  `phoenix-kanban`, `phoenix-projects`, `phoenix-company-workspace`,
  `phoenix-ticket-worker`; the host only composes. Extend the plugin SDK if a
  contract is missing - never add a parallel registry.
- New signal kinds default to shadow mode; autonomy is earned through the
  trust ladder and mandates, never assumed.
- Approval gates apply to irreversible, external or costly effects; internal
  reversible card moves can be autonomous under the existing tiers.
- Self-trigger guard (P12) and scope isolation (P06) are non-negotiable
  acceptance criteria for every new signal.
- Never claim a feature from source reading alone: run the trial, record the
  command, revision, exit code and counts.
- Do not weaken gates or tests to make the P-trials pass; a stale premise is
  corrected explicitly in the plan, not silently in the test.
