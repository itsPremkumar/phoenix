# Phoenix Super-agent Plan — dsh-superagent Features Mapped onto Existing Phoenix Crates

**Date:** 2026-11-03 · **Reference implementation:** `external/dsh-superagent-prototype` (DeepSeek, MIT, cloned & read in full)
**Companion report:** `.research/deepseek-superagents-report.md` · **Branch:** `feature/proactive-advanced` (`wt/proactive-advanced`)

## Ground rules (per operator instruction)

1. **Nothing gets deleted.** Every existing crate, module, plugin and route stays exactly as it is. All work below is *additive*: new crates, new modules inside existing crates, new routes, and thin adapter layers.
2. **Already-available things become usable** by *wiring* them together, not by rewriting them.
3. Every claim about Phoenix below is evidence-based (crate doc headers and public types were read); every claim about dsh-superagent cites its repo docs.

---

# Part A — Complete dsh-superagent feature inventory

## A1. Domain model (docs/001)
Source (event stream; kind + instance; read position per instance; own bot identity) → **Trigger** (immutable event; audit + idempotence unit) → **Thread** (triggers in time order; serial Evals; holds Subscriptions + Decision history) → **Eval** (gate → assessment → Decision `accept/stop/ignore/unavailable`) → **Mandate** (immutable grant: policy version, scope, strength explicit/inferred, matched rules, sender identity) → **Ticket** (unit of authorized work; own state machine, resumable) → **Assignment** (Ticket↔Executor binding, pending/running/ended) → **Channel** (write side: replies, PRs) → **Subscription** (many-to-many Ticket↔Thread fan-out, context without authority) → **Correlation** (context only). Plus **Disposition** (full audit of where every trigger went) and **Input** (context delivered to a ticket).

## A2. Authorization (docs/002)
- Two paths: **gate** for new work vs **subscription fan-out** (bypasses gate, grants no authority).
- **Strength**: explicit / inferred / not-admitted.
- **Admission table** per Source: rows = receiving scopes (per Feishu chat, DMs; GitHub new Issues / new PRs / comments / default-branch CI), 3 cells each deciding explicit/inferred/ignore for (on-list, addressed) combinations.
- **Accept modes**: `off` / **`observe` (shadow: records "would accept")** / `auto`.
- **Policy versioning**: every Mandate records the version; changes discard running Evals (re-queue), notify only affected live tickets; weakening bites at **revalidation-before-resume**.
- **Follow-up ownership**: Executor owns follow-ups on its own Threads (handle in scope / hand back once with reason); Router may only *stop* on follow-ups; ended tickets release unread follow-ups to Eval.
- **Bots**: listed bots → inferred only; other bots not admitted; CI/bot feedback can never authorize work.

## A3. Eval (assessment)
Gate (code) → model assessment against versioned rules; each enabled rule judged exactly once; ≥1 match required for proactive accept; `ignoredFromCard` shortcut for clearly-irrelevant candidates; bounded context (trigger ≤4,000 chars, ≤8 related tickets, thread window 5+5, 50-char stubs expandable by id); timeouts → requeue ×2 → `unavailable` + health surfacing; pause processing freezes evals without losing triggers.

## A4. Tickets, assignments, execution (docs/003)
Deterministic ticket **stages** (delivery-failure / awaiting-answer / awaiting-review / blocked·failed / queued / idle / working); one **Executor session per ticket** (`worker-<id>`) + **one directory per ticket** (prepared by a prepare command, typically `git worktree`, 10-min cap); **worker slots** with concurrency limit + one reserved human slot; background jobs (5 s auto-background; ≤30 min; killed at handoff), execution **variables** (`DSH_SUPERAGENT_*`); **auto-merge policy** in prompts (never as the agent account; separate merger CLI; <200-line default condition; withdrawn per push); ticket endings (`ready`/`dropped`/PR-closed rules incl. resumed-work guards); PR following; failure holds (person's message releases), retries (new Assignment, same session/dir/branch), **restart recovery** (recovery notes, claimed-message semantics survive), **stored work** (persist-before-execute with retries), source/channel failure policies, **pause processing**.

## A5. Worker pool & identity
Worker slots per deployment; sessions `worker-<ticket>` under the `dsh-superagent-worker` preset (DZH `standard` minus people-facing tools: no ask/present/plan-mode/plugin-manager/scheduling/goals/workflows/web-fetch/forked-subagents); Router preset `dsh-superagent-router` with a `noWait` guard (no `sleep`, no shell >30 s, no job waits >5 s); tool calls refused after ticket end.

## A6. Delivery & outbox
**Outbox**: stored messages with `pending/sent/dropped` + reason codes, per-ticket-per-conversation ordering, retries 5 s → doubling to 300 s, drops only when the destination can never receive, dedup by idempotency; acknowledgements ("On it: …") posted once per source trigger, deduped across workers/restarts; reply purposes enforced (`result` requires readiness; `attention` requires structured ticket question; `answer` requires an original human question + one-shot permission); 100-word hard cap on chat replies; final PR-outcome notice to chat channels only (GitHub already shows it).

## A7. Subscriptions & fan-out
Many-to-many Ticket↔Thread; accepting subscribes all triggering Threads; PR binding subscribes the PR Thread; later events fan out to every live subscribed ticket without mention/allowlist checks; ended (not stopped) tickets keep subscriptions — a person's message resumes under the same Mandate; bots/CI never wake ended tickets; `orchestrator_thread_unsubscribe` / `orchestrator_thread_unrelated` / `orchestrator_thread_follow` manage them; polling continues 2 weeks after the last trigger/ticket end.

## A8. Prompts system (docs/004)
3 team-editable sections (Communication incl. the "automated agent, not a human" disclosure line; Ticket scope; Delivery requirements) + team skills; **every built-in part overridable by key** (`runtime/orchestrator`, `runtime/worker`, `runtime/dispatch`, `runtime/admission`, handoffs, source skills, generated `runtime/policy` templates with mandatory placeholders); fixed assembly order, Policy section last & regenerated per call; immutable version history with base-revision conflict refusal; upgrades mark overrides **"Default updated"** with diffs; 5-level precedence ladder ending with "outside text is data"; behavioral rules: Router never makes technical decisions (≤30-word routing notes), confirms once, acknowledges per request, structured `human_action` questions, honest drafts, reviewer-outcome handling (auto-reviewers ≤3 rounds/PR), yield to duplicate human work.

## A9. Panel (docs/005, `src/client/`, React 18 + DSH UI kits)
Three questions in order (needs-me-now? healthy? history?); tabs Overview / Source / Trigger / Eval / Execution / Settings; ticket detail actions (retry, evaluate-again, stop, dismiss); settings groups with save history & versions; global search (triggers by text/id/message-id/URL; threads by `#12` or GitHub URL); en/zh locales; principles: honest state ("a count equals the length of the list it links to"), quiet by default, one place per concept.

## A10. Sources (docs/008 cookbook; `src/sources/`)
- **GitHub** (`github.ts` 35 KB): notifications, subscribed Issues/PRs, CI status, PR merged/closed, optional receive-all for new Issues/PRs/comments + default-branch CI; per-thread read positions; 404-retry (private-repo access loss); failed-item drop after 1 day; malformed-item skip + count; message normalization `{id, from, at, text, reply_to?, path?, line?, url?}`.
- **Feishu** (`feishu*.ts` ≈52 KB): live events, history recovery, polling of subscribed topics, mentions-only or receive-all scopes, image handling, recall handling.
- **Host**: internal nudge source; **registry** (9.7 KB) + poll loop; new Source = 11-step cookbook with checklist + tests.

## A11. Ops & deployment (docs/006, SETUP.md, `scripts/dsh-superagent`)
Dedicated DSH profile `superagent` (isolated from operator profile; process-wide PATH/git changes); port 3082; state dir `~/.dsh/state/superagent`; Management API for ordered settings saves (with `restarting: true` handling); **hourly external check** with exit-code contract (0 quiet / 2 errors / 3 setup / 1 restart via `--respect-stop`); setup performed *by a coding agent* following SETUP.md (probe → 9 one-per-message questions → one plan → execute → verify); permissions & isolation honesty (runs as operator OS user, wrappers are defaults not a security boundary; recommend dedicated OS account); account wrappers choose agent credentials.

## A12. Model-facing tool surface (docs/007)
**Main Session (Router) — 14 tools**: `orchestrator_read`, `orchestrator_route` (1–20 ordered accept/attach/stop/ignore decisions, per-item refusal isolation), `orchestrator_ticket_retry`, `orchestrator_ticket_request_status`, `orchestrator_ticket_note` (context-not-authority), `orchestrator_trigger_requeue`, `orchestrator_eval`, `orchestrator_eval_read`, `orchestrator_eval_decide`, `orchestrator_reply` (purpose-enforced), `orchestrator_thread_unsubscribe`, `orchestrator_settings_save`, `orchestrator_policy_sync`, `orchestrator_prompts_save` (+ DSH base tools: skill/bash/read/read_image/job_output/job_list/job_kill).
**Executor — 6 tools**: `orchestrator_read` (own ticket only), `orchestrator_ack`, `orchestrator_report` (progress/waiting/ready/blocked/failed/dropped; binds PRs), `orchestrator_thread_unrelated`, `orchestrator_thread_follow`, `orchestrator_trigger_handback` (once, reason carried to next Eval).
**Panel-only**: dismiss unavailable decision, rerun setup, refresh source display names, send executor-owned follow-up to Eval (deliberately tool-refused). `tests/model-surface.spec.ts` guards this surface against drift.

## A13. Read resources (the context graph)
Paged `{items, next_offset}` lists (tickets/triggers/threads/decisions), `decision/<id>`, `thread/<key>`, `trigger/<id>` (with neighborhood), `ticket/<id>` + subresources (`/assignments`, `/inputs`, `/report/<id>`, `/transcript`, `/message/<n>`, `/input/<id>`), `settings[/<block>]`, `prompts[/revision|current|defaults|preview]`, `models`, per-source originals (`github/…`, `feishu/…`); page limits 4,000 chars (max 8,000) / 20 items (max 50); Executor reads are **scoped to its own ticket** — pages omit ids it cannot read.

## A14. Persistence (docs/007)
One SQLite DB: `trigger`, `disposition`, `trigger_thread`, `thread`, `ticket`, `decision`, `effect` (durable work queue), `outbox` (receipts, pending/sent/dropped), `kv` (settings/prompt versions, session ids, source read positions, CI fingerprints); generated columns (`active`, `open`, `subscribed`, `dropped`) with indexes so passes touch only active work; bounded in-memory read caches.

## A15. Testing & engineering
63 spec files (~1 MB): `runtime.spec.ts` 144 KB, `core-engine.spec.ts` 109 KB, `sources.spec.ts` 104 KB, `runtime-concurrency.spec.ts` 65 KB, `policy.spec.ts` 45 KB, `tools.spec.ts`, panel UI specs, fixtures (host, panel server); `pnpm check` = typecheck + tests + build; model-surface drift guard.

## A16. Essay-only (future directions, not in prototype)
Watchdog (model-driven stuck-worker supervisor), Chain-of-Recall memory at months scale, BYOM endpoint daemons, cross-machine execution environments, speculative execution beyond observe-mode.

---

# Part B — What Phoenix already has (evidence-based audit)

| Phoenix crate | Evidence (doc header / public types) | Super-agent analogue |
|---|---|---|
| **`phoenix-kanban`** | "Task board management, card lifecycle, progress tracking"; `Board`/`Card`/`Column`/`CardStatus`/`CardPriority`/`BoardEvent`/`BoardMetrics`, `block/unblock/move/create`, SurrealDB storage, `create_kanban_router`, CLI ops; API handlers accept a `bot_name` actor | **Tickets + board visualization** (ticket list/stages ≈ columns) |
| **`phoenix-bot`** | "Specialist bot profiles, capabilities resolution, fleet health, autonomous routines, agent-to-agent inbox management": `BotProfile`, `BotState`, `BotRoutine`, `BotInbox`, `BotTransitionRequest`, `BotService`, `BotPerformance`, `BotUsage` | **Executor identity + worker routines + assignment inbox** |
| **`phoenix-proactive`** (upgraded on this branch) | Signal/Trigger vocabulary (23 kinds incl. GitHub/CI/deadline/anomaly/goal families), `GatePolicy` (admission!), Judgment (heuristic+model, clamped), Mandates (`OperatorMandate`, autonomy L0–L5), attention model + budget, arbitration, trust ladder, insights, predictor, anomaly detector, routine miner, goal tracker, trigger registry w/ capability binding, eval harness, inbox/cards, briefs | **Gate + Eval + Mandate + attention + panel-notifications + shadow observe** |
| **`phoenix-swarm`** | "Authenticated worker identity, fenced & reclaim-safe task leases, typed peer messaging, shared blackboard, plan proposals, operator telemetry, audited operator API"; `LeaseState`, fencing tokens, `SwarmStore` (SQLite/SurrealDB parity), `TrustClass` | **Worker slots, worker identity, assignment safety** |
| **`phoenix-swarms`** | kyegomez/swarms port: SwarmAgent, Conversation, handoffs, hierarchical/sequential/concurrent/graph workflows, routers, planners | **Sub-worker teams inside a Ticket** (essay: "a complex Worker can itself use subagents") |
| **`phoenix-orchestrator`** | "Durable, bounded task scheduling primitives… task claims and leases"; acceptance/apex/collaboration layers (`Chief`, `GuardianDecision`, `ExecutionMode`) | **Assignment lifecycle + acceptance decisions** |
| **`phoenix-subagents`** | `SubagentRuntime` owning "creation, routing, authorization, execution, monitoring, verification, collection, resume, cancellation and close", budgets, lineage | **Assignment lifecycle for sessions** |
| **`phoenix-fleet`** | `SubagentBatch`, `SupervisionNode`, restart strategies, router | **Parallel worker batches** |
| **`phoenix-workforce`** | Rosters, councils, war rooms, `RegisterWorkerRequest`/`WorkerSpec` | **Team roster for bots** (who may execute what) |
| **`phoenix-scheduler`** + **`phoenix-cron`** + **`phoenix-automations`** | Persisted jobs (prompt + schedule), at-most-once claims, missed-not-backfilled, auto-disable, delivery modes, session targets | **Trigger families T01/T02 + the hourly check** |
| **`phoenix-channels`** | "A channel conversation is a Phoenix thread"; mandatory allowlists with **silent drop**; `OutboundMessage`, **`DeliveryReceipt`**, rate limits, adapters | **Channels + Outbox** |
| **`phoenix-gateway`** | `PlatformAdapter` trait + DM pairing; "platforms are plugins" (28 adapters) | **Source implementations** (GitHub/Feishu adapters slot in here) |
| **`phoenix-events`** | Durable event log (monotonic cursor, gap-reports), streams with admission/redaction, security audit | **Trigger durability + audit trail** |
| **`phoenix-supervisor`** | "Always-on service: supervision, self-healing, registration", restart with jittered backoff, `HealthProbe`, `CrashLoop`, `RecoveryAction` | **Hourly check / Watchdog (narrow form)** |
| **`phoenix-api`** | HTTP API + embedded workspace + auth/ownership + plugin route registry | **Management API + panel backend** |
| **`phoenix-notify`** | Typed notification payloads, delivery-method/category gate, attention (focus) rules, sounds | **Delivery gating for notifications** |
| **`phoenix-agent-runtime`**, `phoenix-agent`, `phoenix-checkpoint`, `phoenix-persistence`, `phoenix-storage-surrealdb` (incl. proactive candidates/receipts/outcomes/metrics), `phoenix-workflow` (typed IR), `phoenix-pipeline`, `phoenix-graph-engine`, `phoenix-memory`/`phoenix-brain`, `phoenix-tools`/`phoenix-skills`/`phoenix-mcp`/`phoenix-hooks`, `phoenix-decisions`/`phoenix-epistemic` | Agent loop, session durability, storage, skills/tools | **Executor substrate, store, skills, memory** |

**Direct answer to the operator's question:** *bot mode as the worker for a ticket, using Kanban as the ticket board — yes, this is the right skeleton, and it is the same shape dsh-superagent uses.* Kanban `Card` ≈ Ticket (it already has status/priority/blocking/events), `BotProfile`+`BotInbox`+`BotRoutine` ≈ Executor identity + assignment inbox + routines, `phoenix-swarm` leases ≈ worker slots. What is **not wired yet** (verified by grep): no path turns a proactive signal into a Kanban card, no bot claims a card and reports back, no subscription fan-out, no mandate attached to a card. Everything needed to wire it already exists.

---

# Part C — Feature-by-feature gap map (superagent → Phoenix)

Legend: ✅ exists (reuse as-is) · 🟡 partial (extend) · ❌ missing (add, additive only)

| # | Super-agent feature | Phoenix status | Reuse / add |
|---|---|---|---|
| 1 | Source → Trigger normalization | 🟡 `phoenix-events` + `phoenix-gateway` adapters + our `Signal`/`TriggerFamily` | New `TriggerIntake` adapter translating gateway/platform events → `proactive::Signal` with signatures; no changes to events crate |
| 2 | Deterministic admission gate | ✅ `phoenix-proactive::policy::GatePolicy` | Keep; add per-source-scope **admission table** as a new config struct |
| 3 | Strength (explicit/inferred) | 🟡 Signal has severity, not strength | Add `strength` field to `Signal` (serde default) |
| 4 | Accept modes off/**observe**/auto | 🟡 `AutonomousMode` off/reversible_only/full | Add `Observe` shadow-recording mode that logs "would accept" decisions (mirrors storage `ProactiveCandidate` dedup flow) |
| 5 | Versioned Policy + Mandate w/ version | 🟡 `OperatorMandate` (no version); settings-history exists in proactive engine | Add `policy_version: u64` stamped on mandates/cards; bump on config save |
| 6 | Revalidation before resume | 🟡 proactive has snooze/resume, no revalidation | Add `revalidate(mandate, current_policy) -> Result` before unsnoozed delivery |
| 7 | Eval (gate→LLM assessment, one judgment per rule) | ✅ `judgment.rs` (heuristic + model, clamped) | Add per-rule assessment loop over `runtime/policy` rules list |
| 8 | Ticket as authorized work unit | 🟡 Kanban `Card` (no mandate/subscription fields) | **Extend kanban card metadata** (additive serde fields): `mandate`, `policy_version`, `subscriptions`, `origin_signal`, `assignments` — or link card↔proactive candidate id |
| 9 | Assignment (ticket↔executor binding, lifecycle) | ✅ `phoenix-swarm` leases + `phoenix-subagents::SubagentRuntime` + bot `BotInbox` | New thin `TicketAssignment` service wiring card → bot/lease |
| 10 | Worker identity & slots | ✅ `phoenix-swarm` IdentityService + fencing + leases; `phoenix-workforce::RegisterWorkerRequest` | Keep; map concurrency limit onto lease pool |
| 11 | Worker session + per-ticket directory | ✅ agent runtime + workspace; 🟡 no per-ticket dir convention | Add prepare-command support (runs `git worktree` etc.) in the new assignment service |
| 12 | Background jobs / 5-s auto-background / 30-min cap | 🟡 `phoenix-unified-exec`/agent runtime have job concepts | Add preset config mirroring worker preset limits; host-level guard |
| 13 | Outbox (ordering, receipts, drops, retries) | 🟡 `phoenix-channels` has `DeliveryReceipt` + rate limits | Add per-ticket-per-conversation ordering + drop-reason codes on top of receipts (new `outbox` module in channels or new crate) |
| 14 | Acknowledgements ("On it: …") | ❌ | Add to bot worker protocol (one ack per source signal, deduped) |
| 15 | Reply purposes (result/attention/answer) | 🟡 `phoenix-notify` gates notifications; proactive cards have rationale | Enforce purpose enum on outbound replies; `attention` requires structured question (matches our `human_action` ≈ `Ask` verdict) |
| 16 | Subscriptions & fan-out | ❌ (no Ticket↔Thread relation) | New `SubscriptionStore` keyed by thread id (kanban card metadata + `phoenix-events` for delivery) |
| 17 | Resume-by-person / stopped-by-person semantics | 🟡 proactive inbox has approve/reject/snooze/ignore | Map: person's message on subscribed thread resumes ended ticket unless stopped; add `stopped_by_person` sticky state |
| 18 | Router/worker two-session split | ✅ `phoenix-orchestrator` (claims/leases) + `phoenix-subagents` + bot profiles | Wire: main session = proactive engine's judgment loop; workers = bots/subagent runtime |
| 19 | 14 router tools / 6 worker tools | 🟡 `phoenix-tools` + plugin tool registration (we already register 3 proactive tools) | Add the remaining orchestrator_* equivalents as plugin tools (read/route/retry/note/requeue/eval*/reply/settings/policy_sync/prompts_save; ack/report/thread_unrelated/thread_follow/handback) |
| 20 | Read-resource graph w/ scoping | 🟡 `phoenix-api` routes + proactive `/insights`,`/trust`,… | Add paged resource endpoints (`tickets/triggers/threads/decisions` + ticket subresources) with executor scoping |
| 21 | Panel (needs-me-first, honest counts, versions, search) | 🟡 `phoenix-api` embedded workspace + TUI; kanban router exists | Add a Superagent overview route aggregating: cards needing a person, system problems, 24 h activity, worker load — reusing kanban metrics + proactive status |
| 22 | Prompt packs w/ versioned overrides + "Default updated" diffs | 🟡 proactive has editable config; `phoenix-skills` exists | Add versioned prompt-pack store (immutability + base revision + diff view) feeding judgment/dispatch prompts |
| 23 | Sources: GitHub (notifications/CI/PRs) | 🟡 `phoenix-gateway` adapter interface; `phoenix-file-watcher`/events exist | Implement a GitHub adapter (webhook or gh CLI poll) as a gateway plugin emitting our signals |
| 24 | Sources: Feishu | 🟡 gateway adapters exist per platform list | Optional adapter; same path |
| 25 | Scheduled proactive acts / hourly check | ✅ `phoenix-scheduler` + `phoenix-automations` + `phoenix-cron` | Register the hourly status/recovery job with the exit-code contract (0/1/2/3) via automations |
| 26 | Supervisor/self-healing | ✅ `phoenix-supervisor` (restart w/ backoff, health probes) | Keep; wire `--respect-stop`-style manual-stop marker |
| 27 | Disposition audit (every trigger's fate) | 🟡 `phoenix-events` audit + proactive gate notes | Persist per-signal disposition (filtered/deferred/dropped/emitted/batched) — we already track gate outcomes; store them |
| 28 | SQLite single-store persistence | ✅ `phoenix-storage-surrealdb` (proactive tables) + swarm stores | Keep SurrealDB (no SQLite swap needed); tables already exist for candidates/receipts/outcomes |
| 29 | Eval harness (MN/NR/CD/FA) | ✅ `phoenix-proactive::evals` + `/eval/replay` | Keep; replay through the new admission tables once added |
| 30 | Model-surface drift tests | 🟡 phoenix-arch-tests exists | Add a surface test enumerating plugin tools + routes |
| 31 | Watchdog (essay-only) | 🟡 supervisor + vitals + automations | Phase-later: model-driven stuck-worker judgment on top of supervisor probes |
| 32 | Speculative execution shadow | 🟡 observe mode (row 4) + routine miner | Same mechanism: record-only proactive work with "would have done" cards |

---

# Part D — Phased plan (additive only)

## Phase 0 — Wire what exists: "Phoenix Super-agent v0" (no new crates)
**Goal: a proactive signal becomes a Kanban card, a bot claims it, works it, moves the card, reports back.**
1. New module `crates/plugins/proactive/phoenix-proactive/src/dispatch.rs`: map an admitted `Judgment` (verdict Suggest/Ask) → create a **Kanban card** (via `phoenix-kanban` service, actor = `bot_name`) with `priority` from arbitration, description = title+body+evidence, column = workflow stage (new columns: `queued → working → awaiting-person → done`).
2. New module `crates/plugins/work/phoenix-bot/src/worker_loop.rs` (or `phoenix-bot` service extension): a routine that claims cards (via `phoenix-swarm` lease so fencing/identity are preserved), runs the bot's session on the ticket (prepare command → worktree), moves the card (`working`), reports via proactive `record_feedback` + card update (`awaiting-person` on blocked/failed/question, `done` on ready).
3. Engine hook: `ProactiveEngine` gains an optional `Dispatcher` trait (serde-free trait object, default = no-op) called for emitted cards — phoenix-cli passes the Kanban dispatcher. No engine behavior changes when absent.

## Phase 1 — Authorization parity
4. `strength` + `policy_version` fields (serde defaults) on `Signal`, cards, mandates; policy version bumps on settings save (proactive settings-history already exists).
5. **Admission tables** per trigger family/source scope in `ProactiveConfig` (+ serde defaults, + tests) feeding `GatePolicy`.
6. **Observe mode**: new `AutonomousMode::Observe` — assessments recorded as "would accept" (reuse storage `ProactiveCandidate` upsert + `would_accept: true` marker), nothing executes.
7. **Revalidation before resume** of snoozed/expired tickets: `revalidate(mandate) -> Result` checking mode/rules/allow-list membership.

## Phase 2 — Subscriptions, fan-out, follow-ups
8. New crate `crates/phoenix-subscriptions` (or module in proactive): `SubscriptionStore` (thread key → card ids), fan-out delivering later `Signal`s on the same thread/signature-family to subscribed cards as **Inputs (context, no authority)**; person-message resume semantics with sticky `stopped_by_person`.
9. Follow-up ownership in the worker loop: in-scope handle / hand-back-once with reason (reason feeds the next Eval's candidate context, like `handed_back`).

## Phase 3 — Sources & delivery
10. GitHub adapter behind `phoenix-gateway::PlatformAdapter` → signals (`mention`, `issue`, `pr`, `ci`, `review`); acknowledgements + replies through `phoenix-channels` (allowlists already enforced there).
11. Outbox upgrades in `phoenix-channels`: per-ticket-per-conversation ordering, drop-reason codes, dedup (builds on existing `DeliveryReceipt`).
12. Execution variables for workers (`PHOENIX_TICKET_*`) injected by the assignment service; prepare command support.

## Phase 4 — API & panel surface
13. `phoenix-api` routes: paged `tickets/triggers/threads/decisions` resources + ticket subresources (assignments/inputs/reports/transcript) with worker scoping; overview aggregate (needs-person first — kanban metrics + proactive status + retry-health).
14. Register the remaining orchestrator/worker plugin tools (list in gap-map rows 19–20) through the existing plugin-tool path; add the arch-test surface guard.

## Phase 5 — Ops
15. Hourly check automation via `phoenix-automations` with the 0/1/2/3 exit-code contract and manual-stop marker (proactive engine pause already exists).
16. Prompt-pack store with immutable versions + "Default updated" diffs (feeds judgment + worker prompts; `phoenix-skills` holds the packs).

## Phase 6 — Later (essay-only, gated)
17. Model-driven Watchdog on top of `phoenix-supervisor` probes (vitals + eval-health) — only after Phase 0–3 metrics show where workers actually stall.

**Sequencing rule:** each phase ends with `cargo test -p <touched crates>` green + one integration test proving the new wiring end-to-end; nothing above requires modifying existing public APIs (all extension points are new traits/fields with serde defaults or new crates).

---

# Part E — Risks & open decisions

1. **Kanban card as Ticket vs. proactive ProactiveItem as Ticket** — recommendation: keep **both linked** (card = human-visible board state; proactive item/mandate = authorization record), joined by id. Avoids touching kanban's domain.
2. **Worker = Bot vs. Subagent session** — recommendation: bot profile selects *which* session/preset runs; `phoenix-swarm` leases provide slots/fencing either way.
3. **GitHub adapter transport** — webhooks need a public endpoint; polling via `gh` matches dsh's default and works locally. Decide per deployment; both emit the same signals.
4. **Prompt-pack duplication** — dsh's prompt system is large; Phoenix should port the *mechanism* (versions, overrides, diffs) and only the handful of behavioral rules that matter (confirm-once, acknowledge, 100-word cap, no router technical decisions).
5. **Trust ladder ↔ observe mode** — observe-mode "would accept" records become the promotion evidence for the trust ladder (replaces part of the current accept-ratio path); needs a small evals extension.
