# Phoenix → World-Class Autonomous AI Agent: Full Requirements & Roadmap

Date: 2026-11-20. This document is grounded in the actual Phoenix codebase as it
stands today (after 11 rounds of bug hunting, ~190 committed fixes, and the
Phoenix Link feature). It is an honest, detailed plan — not marketing.

## 1. What "world-class, fully working, runs for months/years" actually requires

A system that runs unattended for months is not defined by feature count. It is
defined by these properties:

| Property | What it means | Phoenix today |
|---|---|---|
| **Correctness** | No fake success, no fabricated data, every failure surfaced | Strong — ~190 fixes this session made handlers honest; remaining stubs documented |
| **Durability** | State survives crashes/restarts; work can resume | Good — SurrealDB + durable agent + checkpoint/resume; a few paths still ledger-only |
| **Memory** | Real long-term learning across months | Partial — substrate works but embeddings fall back to hashing; consolidation just made idempotent |
| **Autonomy** | Agent pursues goals without being prompted | Partial — proactive engine exists; executor/loops partly unwired |
| **Recovery** | Self-heals, never crash-loops | Good — supervisor crash-loop detection, backoff reset, schema retry added |
| **Connectivity** | Talks to other agents anywhere | New — Phoenix Link (E2E, worldwide) + External Phoenix peer plane |
| **Safety** | Cannot be tricked into destructive action | Good — path jail, risk policy, approval gates; incoming remote data tagged untrusted |
| **Economics** | Cheap enough to run for months | Good — OpenRouter free models (480), nemotron default, circuit breaker/fallback |
| **Observability** | Operator can see what it did and why | Good — UI views, doctor, vitals, audit; some fabricated metrics fixed |
| **Extensibility** | New features add without destabilizing | Good — plugin SDK, tool registry, capability ledger |

The bottleneck is **not** "more features" — Phoenix already has bots, projects,
company OS, kanban, messages, goals, skills, memory, proactive, superagent, A2A,
MCP, voice, swarm, workflows, and more. The bottleneck is **closing the gaps
between "defined" and "actually working end-to-end"**, then hardening for
unattended operation.

## 2. Current state — what genuinely works (verified this session)
- Service + external SurrealDB (persistent RocksDB path) — `/api/health` OK.
- AI chat streaming via browser relay (text deltas, tool calls, final answer).
- Bots 11, Projects 11, Companies 2, Groups 8, Skills 26, Goals 26 — seeded,
  rendered in UI via screenshots, survive restarts.
- Security: PathJail, secret redaction, RBAC, approval policy, CLI session expiry.
- Config: env-only mode, seed opt-out, serde secret round-trip safe.
- Proactive signals processed (seen in serve logs).
- Phoenix Link: 3 tools + 6 HTTP routes + ledger persistence + "External" chip.
- Frontend: tsc clean, 3107/3107 tests pass. Backend: `cargo check --workspace` 0 errors.

## 3. Known bottlenecks / debt (the real blockers)

These are ranked by how much they prevent "months/years of unattended operation":

### B1. Workflow execution is a ledger shell (P0 architectural)
`/api/workflows/*` persists runs/events but **no handler dispatches a node to a
real executor**; runs never reach a terminal state. Real engines exist
(`phoenix-workflow-js` VM, `phoenix-lane` runner, `phoenix-workflow` mock) but no
crate depends on them from `phoenix-api`. Runs can never finish → any goal that
uses workflows stalls forever. **Fix:** engine adapter (`WorkflowDriver`) in
`AppState`; wire `create_workflow_run`/`step_run` to execute nodes; add terminal
state transition (`completed`/`failed` + `ended_at`).

### B2. ~163 compat-store `unavailable()` stubs, ~10 on live paths (P0)
Tool permissions, channels, brain files/proposals, project instructions,
execution engines, recipe runs return errors or fake empty data. Some need new
typed repositories + schema. **Fix:** implement facade methods by delegating to
typed repos (or inject repos into the routes that bypass them).

### B3. Memory is not truly long-term learning (P1)
Embeddings fall back to `HashingEmbedder` (no configured model) — semantic recall
is deterministic token hashing, not learned meaning. Consolidation is now
idempotent but produces facts from keyword-ish rule sets. For months/years you
want: real embeddings (local model or API), episodic→semantic consolidation that
actually improves answers, importance scoring, and forgetting that doesn't lose
critical facts. **Fix:** configure a real embedding provider; add retrieval
quality eval; journal consolidation provenance.

### B4. Disjoint card stores (P1)
Company-OS Work items, workspace Board, Kanban plugin, legacy `company_board`
are not reconciled — a card in one surface is invisible in another. **Fix:**
canonical board migration (documented in `BUG_HUNT_LOG.md` round 5): pick plugin
`task` table as canonical, redirect readers, backfill, alias IDs.

### B5. Cron jobs inert + inert scheduler config (P1)
`CronScheduler` is defined but never constructed in `serve.rs`; `/run` only
re-arms a timestamp. `SchedulerConfig` fields (max_parallel_jobs, catch_up_missed)
are stored but unused. **Fix:** spawn the scheduler worker; use a semaphore;
honor catch-up.

### B6. Notification prefs don't reach delivery (P1)
Master/sound switches write `ops_notification_preference` but delivery reads
`proactive_notification_preference` — they only mute the local bell. **Fix:** wire
delivery to the same preference table (or mirror).

### B7. Contract drift on several surfaces (P1)
Harness status, goal-integrity, side-effects, benchmark, workflow report/
executors/durability — frontends read keys the Rust handlers don't emit (or
vice versa), yielding blank/"0"/"unavailable". **Fix:** per-surface decide
"implement backend contract" vs "simplify UI + honest not-reported". No
fabrication.

### B8. Build/ops ergonomics under low RAM (P2)
A full release build takes ~4h; debug link ~1 GB. Release binary predates fixes.
**Fix:** build speed plan (already documented in `BUILD_SPEED_*.md`): incremental
crates, isolated target dirs, CI; ship the verified debug binary until release
is affordable.

### B9. No true self-improvement loop (P1, strategic)
The agent cannot evaluate its own answers, learn from approvals/rejections at
scale, or update its own prompts/strategies safely. **Fix:** outcome journal +
feedback→training signal, with human approval for any self-modification.

## 4. What to improve — grouped plan

### Phase A — "Make every declared feature actually work" (highest leverage)
1. Wire the workflow executor (B1) — unlocks all workflow UIs and goal→plan→work.
2. Implement the ~10 live compat stubs (B2) — removes silent 500s on live paths.
3. Canonical card store + cron worker + notification prefs (B4/B5/B6).
4. Contract consolidation (B7) — no fabricated metrics anywhere.
5. Finish Phoenix Link install/enable + verify live DM both directions (just built).

Exit criteria: every button in every UI view either works against real storage
or returns an honest "unavailable" reason; no "success without effect".

### Phase B — "Make it survive months" (durability/recovery)
6. Real embeddings + retrieval quality eval + consolidation provenance (B3).
7. Full checkpoint/resume for every long-running task (durable agent already
   exists; extend to workflows, swarms, cron, Phoenix Link inbox cursor).
8. Supervisor resilience: crash-loop detection (done), watchdog stand-down (done),
   add health-probe-backed restart and "degraded but alive" reporting.
9. Persistent external SurrealDB as the supported install mode (done); document
   it in setup scripts so restarts never lose data again.
10. Backup/restore/export verified end-to-end; periodic snapshots.

Exit criteria: kill -9 any process at any time → restart → all work resumes, no
duplicated side effects, no lost messages.

### Phase C — "Make it genuinely proactive/autonomous"
11. Proactive engine: verify signal→candidate→decision→action is fully wired;
    implement the trust ladder, predictor, anomaly, routine mining if any are
    placeholders (mapping agents will report which).
12. Superagent: needs-person detection + worker slots + ticket dispatch must be
    real, not ledger-only.
13. Approval gates: destructive/external actions require operator consent by
    default; keep `max_auto_risk = mutating`.
14. Goal engine: goals → plans → staffed tasks → supervised execution → verified
    completion; close the workflow executor gap so this loop actually finishes.
15. Self-improvement: journal outcomes, learn from accepts/rejects, propose
    prompt/strategy changes for human approval — never auto-apply.

Exit criteria: with no human prompt, the agent can notice a problem, form a goal,
plan it, execute it safely, verify the result, learn, and report — for weeks.

### Phase D — "Make it world-class on economics and reach"
16. Model routing: 480 free OpenRouter models, nemotron default, circuit breaker
    (done); add cost/quality-aware routing and automatic failover benchmarking.
17. Phoenix Link + External Phoenix peer plane as first-class transports; contacts,
    identity, and untrusted-message safety already built.
18. Tool breadth: keep 100+ builtins; add computer-use with OS-enforced sandbox;
    never allow unreviewed self-modification.
19. Observability: dashboards (already many), plus trace/metric export and
    alerting; no fabricated numbers (this session's honesty fixes).
20. Documentation + tests: keep `cargo check`/`tsc`/3107 tests green on every
    change; maintain `HONEST_STATUS.md`, `BUG_HUNT_LOG.md`, plans.

## 5. Requirements checklist (concrete)
- [ ] Workflow executor wired; runs reach terminal state (B1)
- [ ] Zero live `unavailable()` stubs on user paths (B2)
- [ ] Real embeddings configured (B3)
- [ ] One canonical card store (B4)
- [ ] Cron scheduler spawned (B5)
- [ ] Notification prefs reach delivery (B6)
- [ ] No fabricated UI metrics (B7)
- [ ] Release binary shipped with all fixes (B8)
- [ ] Phoenix Link installed/enabled + live DM verified
- [ ] Checkpoint/resume for all long tasks
- [ ] kill -9 resilience test passes
- [ ] Proactive loop fully wired + verified unattended for 7 days
- [ ] Human approval gate on every destructive/external action
- [ ] Outcome journal + safe self-improvement proposal
- [ ] Cost-aware model routing + failover
- [ ] Backup/restore verified

## 6. Recommended order (highest value first)
1. Finish shipping Phoenix Link (binary already built in source; install/enable).
2. Workflow executor (B1) — the single biggest "not fully working" gap.
3. Live compat stubs (B2).
4. Cron + card-store + notification prefs (B4/B5/B6).
5. Real embeddings + retrieval eval (B3).
6. Contract consolidation (B7) + honesty pass.
7. Proactive/autonomy verification (Phase C).
8. Durability tests + self-improvement (Phase B/C).
9. Economics/reach/observability polish (Phase D).

## 7. Honest assessment
Phoenix is already a very capable agent platform — more feature-rich than most
single-purpose bots — and this session made it honest and stable. It is **not**
yet "the most advanced fully working AI agent in the world": that title would
require closing B1–B9 and proving months of unattended operation. The plan above
is the concrete path. The next single most valuable action is #2 (workflow
executor), because today any multi-step autonomous goal that uses workflows
cannot complete.

## 8. Technical deep-dive: the agent loop, memory, durability (verified file:line)

This section reflects a read-only audit of the core systems. It sharpens B1/B3
and adds concrete gaps not obvious from the feature list.

### Core agent loop (crates/plugins/agents/phoenix-agent/src/lib.rs)
- Strengths: layered defensive context assembly with explicit "tool outputs and
  memory are untrusted data" framing (`:7031-7033`); full cancellation via
  `CancellationToken` through every await (`:7233-7315`); `BudgetTracker` +
  step-limit clamp 1..200 (`:6994-7023`); message-count compaction with
  model-written summaries (`:6577-6658`) and durable context archive with
  read-back tools (`:6952-6988`); tool approval parking w/ digest + expiry
  (`:1044-1080`); per-bot delegation tools (`:6823-6937`).
- Gaps: history hard cap 500 messages (`:6569`); memory recall is one-shot and
  **pre-loop** with a 1.5 s timeout that silently drops recall (`:6659-6711`) —
  never re-retrieved as the goal evolves; compaction is **count-based, not
  token-budget-based** (`:6577-6607`) and clones the full history (`:6587-6591`);
  goals are stored but the loop has no goal-planning/refresh cycle
  (`MAX_GOAL_LOOP_TURNS = 32` at `:301`); no built-in verifier/self-critique.

### Memory (crates/plugins/memory/phoenix-memory)
- Real semantic embeddings are **supported but not default**: `embedder_for`
  (`retrieval.rs:144-165`) falls back to `HashingEmbedder` (`:99-141`) or
  `NullEmbedder` (`:167-182`); `AgentMemory::with_defaults` uses hashing
  (`agent lib.rs:166-171`). With the shipped nemotron default, semantic recall is
  **hash-based, not learned meaning**.
- Hybrid keyword+vector retrieval with rerankers exists (`TrustReranker`,
  `NoReranker`), but is only as good as the embedder.
- Consolidation is heuristic dedup/promotion/supersede with thresholds
  (`lifecycle/consolidation.rs:37-56`); LLM conflict detection is real but
  optional (`:129-166`); belief derivation groups on an `about` key and
  concatenates summaries (`lifecycle_jobs/consolidator.rs:57-71`).
- Forgetting is real and principled: half-life decay, salience, reinforcement,
  up to 36,500-day retention (`forgetter.rs:8-90`, `decay.rs`).
- Scale limit: `FORGETTING_SCAN_LIMIT = 256` (`forgetter.rs:10`) — no sharded
  store for millions of memories.

### Durability (crates/platform/durable)
- Full durable-core (StorageBackend, Tx/Seq, SessionSnapshot, OwnershipLease),
  crash recovery in `Harness` (lease takeover `:329-334`, `recover()` `:341`,
  per-task checkpoint JSON `:892-914`, `resume()` `:1143`, phased checkpoints
  `:1376-1414`), conformance suite.
- Gap: the **primary `run_loop` agent is not checkpointed per step** — recovery
  lives in a parallel `phoenix-durable` subsystem and simpler agent. No
  deterministic replay of a mid-turn primary run, no exactly-once side-effect
  key tied to checkpoints, no mid-stream model snapshot/resume, `restart_limit =
  5` (`:91`) too low for multi-day goals.

### Tools & models
- Tool surface is ~80–120+ effective specs (45–60 core in
  `tools/lib.rs:1171-1507` + opt-in families + per-bot dynamic + MCP). Risk
  ladder and approval policy are genuinely strong (`tools/lib.rs:145-158`,
  `:2163-2189`). Gaps: computer-use is only two opt-in tools
  (`computer_observe`/`computer_act` `:1385-1388`), no safe self-modification
  loop (agent can only propose soul/skill changes `:6783-6806`), no universal
  undo/rate limits.
- `ModelRouter` is solid: configured-only fallback, 3-failure/30 s circuit
  breaker, retry/backoff, cost budgets refusing priced providers without token
  usage, `free_only` auxiliary routing, tiered smart routing. Default model is
  nemotron (`nvidia/nemotron-3-ultra-550b-a55b:free`). No explicit 480-model
  registry found in code — free models exist via `:free` IDs and `free_only`.
- Gaps: fallback disabled unless configured (`:484`), no adaptive breakers,
  no per-free-provider quota/429 budgeting (will kill multi-day runs), no
  mid-stream failover, default free model can drift/disappear.

### The agent-team's Top 10 concrete gaps (adds to B1–B9)
1. Default embeddings hashing/empty, not semantic → ship a real local embedder.
2. Primary loop has no per-step checkpoint/replay → add it.
3. One-shot, timeout-fragile pre-loop memory recall → iterative mid-turn retrieval.
4. No persistent goal hierarchy / long-horizon planner in the loop.
5. Compaction count-based not token-based; full-history clone.
6. Heuristic consolidation; no abstractive temporally-valid fact synthesis.
7. No automatic model fallback/adaptive breakers; no free-tier quota management.
8. Computer-use shallow; no safe self-modification loop.
9. 500-message / 64 KiB turn caps; no unbounded-session architecture.
10. No exactly-once side effects/rollback tied to checkpoints; restart_limit 5.

**Bottom line from the audit:** Phoenix's *plumbing* for autonomy is unusually
mature (cancellation, budgets, approvals, compaction/archive, modular memory,
durable core, provider routing). The gaps are concentrated in making the
**defaults genuinely long-running**: real semantic memory, checkpointed primary
loop, goal persistence, adaptive model failover, safe computer-use/self-mod.

## 8b. Proactive/autonomous audit — three disconnected systems

A read-only audit found Phoenix has **three largely disconnected autonomy systems**:
- **A** — in-memory `ProactivePlugin` engine (20s tick → cards → Kanban dispatch →
  ticket worker). Real: admission gate, heuristic/model judgment, arbitration,
  briefs, feedback→trust, and real agent execution of dispatched cards
  (`serve.rs:1822-1876` TicketWorker).
- **B** — SurrealDB-backed proactive agenda (`cognitive/proactive.rs`): full HTTP
  API, DB-side signal collectors, leased/deduped processing, human approval gates,
  candidate→goal promotion.
- **C** — `phoenix-superagent`: work sources → LLM gate → tickets → worker slots →
  real execution, with durable spine and human gates.

They share almost no runtime state — the richest signal collectors (B) never feed
the in-memory engine (A), and proactive cards aren't fed back into superagent (C).

**Confirmed gaps (partially fixed in this worktree):**
1. **Kill switch was a no-op** — set/read but never consulted in `clamp_judgment`
   (`engine.rs:710-724`). FIXED here: demote Act→Ask when engaged.
2. **`autonomous_daily_cap` unused** — defined (`policy.rs:110`) but never enforced.
   FIXED here: daily autonomous-action counter gates dispatch.
3. **Learned state is volatile** — sensitivity, trust, habits, insights, routines,
   attention, dedup are all `RwLock` in-memory (`engine.rs:137-171`), reset on
   restart. Months/years of learning cannot accumulate — needs DB persistence.
4. **Signal starvation / inert intelligence** — production feeds essentially one
   signal (blocked Kanban cards, once per signature). Anomaly, predictor, routine
   mining, goals, watches, triggers, changefeed consumers have no live producers —
   the most sophisticated code never runs.
5. **No unified event bus** — B's DB signals and C's events never reach A.
6. **No self-improvement loop** — superagent evolution/memory modules are test-only
   dead code; no automatic shadow→auto promotion from measured precision.
7. **Evaluation is offline/manual** — `/eval/replay` needs caller-supplied labelled
   cases; no continuous scoring of real decisions feeds back into policy.
8. **No long-horizon goal persistence** in the loop (two incompatible goal forms).
9. **Shallow bounded autonomy** — Verdict::Act only for 5 signal kinds, ≤L4 by default.
10. **No economic self-management** — cost ledger records but does not enforce budgets.

The trust ladder, predictor, anomaly detector, and arbitration scoring are **real
math**, not placeholders — but predictor/anomaly are effectively inert because no
live metric producer feeds them (flat zero baseline; once-per-signature dedup).

## 9. Files / docs that support this plan
- `HONEST_STATUS.md`, `PRODUCTION_READINESS_PLAN.md`, `BUG_HUNT_LOG.md`
- `NOSTR_A2A_IMPLEMENTATION_ANALYSIS.md`, `PHOENIX_LINK_COMPLETION_PLAN.md`
- `FULL_SYSTEM_VERIFICATION_REPORT.md`, `SEED_AND_UI_VERIFICATION.md`
- `BUILD_SPEED_MASTER_PLAN.md`, `BUILD_TIME_ANALYSIS.md`
