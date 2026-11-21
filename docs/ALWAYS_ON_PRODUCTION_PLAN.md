# Phoenix — Always-On Production Agent Plan (Months/Years Operation)

Goal: Phoenix runs 24/7 on this machine as a **proactive, self-improving,
self-healing agent platform** — starts at boot, survives crashes, heals its own
failures, improves itself within governed bounds, and stays fast and healthy
for months and years without operator babysitting.

Every capability below is either an existing plugin or lands as one — the
plugin host owns lifecycle, the datastore owns truth, the supervisor owns
processes. Nothing in this plan introduces a second store or bypasses
approvals.

---

## Part 1 — The always-on lifecycle (auto-start → survive → heal)

### A1 — Boot chain (auto-start, already half-built)
- Windows service (`phoenix service install`) = supervisor process that owns
  the gateway. **Gap**: the service's recovery options and boot-start.
- Plan: supervisor registers with `--passive` recovery (restart on failure,
  reset after 1h clean); boot-start = service start type AUTO. The watchdog
  heartbeat already detects a wedged gateway and repairs it (documented
  env-quirks procedure) — formalize it: watchdog kills and restarts when
  `/api/ready` misses N consecutive beats.
- Bottleneck fixed: a wedged gateway that keeps LISTENING but never answers
  (the documented failure mode) is killed by the watchdog automatically.

### A2 — Crash-loop protection
- Exponential backoff with jitter on restart (30s → 1m → 5m → 15m cap);
  crash-loop state recorded in the store; **the proactive layer escalates to
  the operator** after 3 failed restarts instead of spinning forever.
- Kill switch interaction: crash-loop escalation is allowed to engage the
  fleet kill switch autonomously (it is a safety action, T0-permitted).

### A3 — Self-healing checks (the doctor runs itself)
- `phoenix doctor` probes become a periodic internal health pass (every 5
  min): config parses, models resolve, datastore answers, schema current,
  workers claimed, plugin states active.
- Each failing probe triggers a targeted repair action where one exists
  (schema re-apply is idempotent; store connection re-dial; plugin
  deactivate/reactivate), and a workforce_event records every heal.
- The `/self-heal` route already diagnoses — this gives it teeth.

### A4 — Soak safety
- RAM ceiling: the gateway supervises its own RSS; above a watermark it
  triggers internal compaction (context windows, memory consolidation) and
  logs; sustained above → graceful restart (the supervisor handles it).
- **Bottleneck (measured)**: this 6 GB machine swaps under parallel rustc and
  under long-lived gateway RSS growth. Fixes: RAM watermark restarts (above),
  `-j 1` build discipline (kept), and SurrealDB memory budget config.

---

## Part 2 — The proactive agent loop (agents that act unprompted)

### P1 — Event subscriptions (agents react to the world)
- The live-hub pattern (rooms, kanban) becomes the **event bus**: card moved,
  run finished, escalation, company tick, inbox message → subscribed bots.
- A new `proactive` plugin route registers subscriptions: {event, room/bot,
  action (notify | run | escalate)}. Delivery = inbox message (durable), so
  nothing is lost if the bot is busy.

### P2 — Scheduled proactive behaviors (cron with catch-up)
- **Bottleneck (found)**: scheduled jobs that missed their window while the
  process was down are silently skipped. Fix: the jobs worker records
  `next_run`; on startup it claims every occurrence whose window passed
  while offline (bounded catch-up, deduped by idempotency key) — a restart
  never loses a daily digest.
- Digests: daily company/board/project summaries posted into their rooms
  (metrics history + room activity as the source).

### P3 — Goal loops as the long-horizon driver
- Goal loops (already durable with verdicts/pause/resume) become the
  months-scale driver: a loop runs N turns per window, records verdicts,
  and pauses itself on failure with an escalation. `/loop start` is the
  operator's "work on this for weeks" handle.

### P4 — Escalation chains (no silent failures)
- Escalation route (built) + scheduler: an unanswered escalation or a stalled
  goal escalates to the operator room after N minutes, then to the kill
  switch after M. Every hop is journaled.

## Part 3 — The self-improvement cadence (governed evolution)

- **Nightly evolution pass** per active bot (scheduler): performance + events
  + inbox → soul revision proposal (the engine built this session).
- Autonomy tiers gate application: T0/T1 → operator review; T2 → auto-apply
  trivial proposals (typo fixes, clarifications); T3/T4 → auto-apply with
  next-day rollback window. Every application is journaled; the rollback
  route is the safety net.
- **Skill acquisition**: repeated successful tool patterns surface as
  suggested skills in proposals; approval grows the capability scope.
- **Memory consolidation**: nightly per-bot compaction of chat/inbox history
  into durable memory summaries (the memory substrate's consolidation pass),
  so context rot never degrades a months-old bot.

## Part 4 — Datastore and log hygiene (the years-scale bottleneck)

### D1 — SurrealKV growth (the #1 years-scale bottleneck)
- **Bottleneck (measured)**: the SurrealKV single-file store grows forever;
  on this machine the file is already large and a bloated store slows every
  query and backup.
- Fixes: retention policies (transcripts older than N months → archived
  export then delete), workforce_event compaction (keep 90d details + monthly
  rollups), kv-area compaction (snapshot stores keep bounded rings — the
  metrics/rooms/kanban kv stores already cap themselves), and a periodic
  `surreal export` backup + fresh-store re-import cadence (monthly), which
  also exercises disaster recovery.

### D2 — Log rotation
- Service logs rotate at 50 MB × 10 files ( supervisor setting); gateway
  request logs sampled; tracing filters tightened in steady state.

### D3 — Backups
- Nightly: export the datastore to a dated archive + copy workspace folders
  bound to projects. Monthly: restore drill (the backup route already
  exists; the drill proves it).

## Part 5 — Observability (the operator's dashboard)

- Health endpoints (ready, doctor, fleet health) + metrics history feeds the
  Overview strip (built).
- **Alerting**: the proactive layer posts alerts into an ops room (built) and
  the Overview strip (built); escalation chains make them actionable.
- The daily digest ties it together: fleet health, board flow, escalations,
  evolutions applied, datastore size, RAM watermark readings.

## Part 6 — Security posture over time

- Session TTL enforced (24h default); credential redaction on every profile
  write (exists); PAT/keys in the OS secret store (exists); workspace_roots
  jail on every file touch (built); kill switch as the global stop (built).
- Quarterly: rotate the datastore password (store.pass), re-run
  `/security-audit`.

## Part 7 — Upgrades without downtime

- Schema migrations are idempotent `DEFINE` statements applied at startup
  (exists) — a new binary upgrades the store on boot.
- Rolling restart: the supervisor drains, stops, swaps the binary, starts,
  and the watchdog verifies `/api/ready` — same restart path as crash
  recovery, so upgrades ride tested machinery.

---

## The bottleneck register (found → fix → verification)

| # | Bottleneck | Fix | Verification |
|---|---|---|---|
| N1 | Wedged gateway listens but never answers | Watchdog kills after N missed ready-beats | kill -STOP the gateway → watchdog restarts it |
| N2 | Missed cron runs while offline are lost | Startup catch-up claims overdue occurrences | schedule a job, stop 1h, start → run executes once |
| N3 | Crash-loop spin | Backoff + escalate after 3 | force-crash 3× → escalation in ops room |
| N4 | SurrealKV unbounded growth | Retention + monthly export/reimport | datastore size plateaus; restore drill passes |
| N5 | RAM swap under load | RSS watermark restart + compaction | soak 24h: RSS plateaus |
| N6 | Log growth | Rotation + sampling | log dir size plateaus |
| N7 | Context rot in months-old threads | Nightly consolidation | compaction route runs; recall stays sharp |
| N8 | Build times (fixed) | msvc + lld (done) | rebuild after change < 20 min |

## Implementation order

1. **A1–A3** (lifecycle: watchdog teeth, crash-loop backoff, self-healing doctor pass) — the always-on foundation.
2. **P2 catch-up + P4 escalation chains** — nothing is lost or silent.
3. **D1–D3** (retention, rotation, backups) — the years-scale hygiene.
4. **Part 3 nightly evolution cadence** — the governed self-improvement loop.
5. **P1 event subscriptions** — proactive reactions.
6. **N5 soak verification** — 24h run with the watermark instrumentation.

## Verification harness

- **Soak test**: 24h continuous run with a scripted workload (goal loop +
  routines + room traffic); pass criteria: RSS plateau, datastore size delta
  bounded, zero wedged-ready misses, all scheduled jobs fired (incl. the
  restart catch-up), digest posted daily.
- **Chaos pass**: kill the gateway mid-run (watchdog recovers), kill surreal
  (store re-dial), fill the inbox (triage), engage the kill switch (fleet
  stops), break a probe (doctor heals/escalates).
- Every fix above lands with its verification in the same commit.
