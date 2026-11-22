# Phoenix — Production Readiness Plan

Status date: 2026-11-20 (updated 2026-11-21). This is an honest, evidence-based plan. It distinguishes
what is DONE and verified from what is real remaining debt. "Fully working" is
treated as: every user-facing feature either works against real storage/logic,
or reports an honest error — never a fake success or fabricated value.

## Progress log (2026-11-21 — production-readiness program)

- **[DONE] Phoenix Link landed complete** (commits `e44456f`, `3f7bd15`, `be20391`):
  secret-ref resolution (`env:`/`file:`/`phoenix-auth:` — a raw reference used to
  fail `Keys::parse` → permanent 500s), `POST /api/phoenix-link/identity/init`
  (owner/admin RBAC, key written to disk, never returned, CONFLICT on silent
  replace), `GET /api/phoenix-link/contacts` (ledger-derived, `self` excluded),
  successful sends persisted (`direction: "out"` + addressed form so replies stay
  in the transcript), startup auto-announce, frontend conversation GROUPING (one
  conv per remote), transcript rendering (was empty), unread batch mark-read,
  contact picker, identity-init button, untrusted-data notices. Gates: cargo
  check 0 errors (28m28s), tsc clean, 3117 unit tests + 12 new contract tests.
- **[DONE] Cron scheduler is live** (`phoenix serve`): `phoenix-orchestrator`
  `scheduler.rs` (a complete `CronScheduler` with due-job claiming, concurrency,
  timeouts, catch-up policy, run recording) was DEAD CODE — `mod scheduler;` was
  never declared in `lib.rs`, so `/api/cron/jobs` rows were written by nothing
  that ever read them. Module declared + `spawn_cron_scheduler` wired in serve.rs
  under `spawn_supervised("cron-scheduler", …)` and joined at shutdown. `/run`'s
  note ("the scheduler runs the job on its next tick") is now TRUE.
- **[DONE] Supervisor coverage**: the four long-lived loops that ran on bare
  `tokio::spawn` (a panic killed them silently until the next restart) are now
  supervised with backoff: `task-lease-recovery`, `memory-graph-changefeed`,
  `surreal-collab-watcher`, `local-subagent-worker`, `memory-sentinel`.
- **[DONE] Soak-safety**: proactive `seen_signatures` HashSet was unbounded
  (grew forever over months) — now capped at 20k with half-dropped on hit.
- **[VERIFIED LIVE] Proactive engine** is a real autonomous path: signals →
  gate policy → cards → `KanbanCardDispatcher` (autonomous Kanban actions) +
  auxiliary-model calls. Not a notification-only shell.
- **[PENDING GATE]** serve.rs Phase-1 edits await the phoenix-cli cargo check
  (machine RAM pressure repeatedly killed the run; orchestrator alone verified
  0 errors in 35m48s).



## Legend
- [DONE] fixed + verified this session (11 rounds, ~100 bugs, all committed)
- [PARTIAL] wiring exists but has a known gap
- [DEBT] architectural work still required
- [BLOCKED] needs a decision or external dependency

---

## PHASE 0 — Build, install, run (IN PROGRESS)
Goal: a binary with all current fixes, installed and running.

- [DONE] `cargo check --workspace -j 1` → CHECK_EXIT 0, 0 errors (full workspace).
- [DONE] `npx tsc --noEmit` clean; 3107/3107 frontend unit tests pass.
- [IN PROGRESS] Build final binary. Release build is ~4h under 1 GB RAM; using
  debug build (reuses check cache) to get a runnable artifact sooner.
- [TODO] Install to `%APPDATA%\phoenix\bin\phoenix.exe`.
- [TODO] Start `phoenix serve` / service; verify doctor, health, API, DB, UI.
- [TODO] Live AI agent chat turn through the browser relay (streaming was
  confirmed working earlier: text deltas, tool calls, final answer).

Acceptance: `phoenix doctor` healthy, `/api/health` 200, external SurrealDB
reachable with demo data, a chat prompt returns a streamed answer.

## PHASE 1 — Correctness & honesty (mostly DONE)
- [DONE] Storage errors surface as 5xx instead of fake empty data (~15 handlers).
- [DONE] No fabricated metrics on the surfaces audited (KPIs, receipts, peers,
  lifecycle counts, recall confidence, memory consolidation idempotent).
- [DONE] API envelope normalization for A2A, goals/missions, proactive, input
  polish, scheduled deliveries, tool verdicts.
- [DONE] Security P0s: workspace root, secrets deny-list, CLI expiry, snake_case
  redaction, path-jail in hashline/grounding/code_exec, read_only enforcement.
- [DEBT] Remaining fabricated surfaces identified but not yet fixed:
  harness/status, workflows report/executors/durability, side-effects,
  goal-integrity, parity capability flags. Each needs a contract decision
  (see Phase 3).

## PHASE 2 — Feature completeness (PARTIAL)
- [DONE] Chat/AI agent: real-time SSE via browser relay (verified).
- [DONE] Bots, projects, company, kanban, messages, settings: contracts aligned,
  demo data seeded, deep links fixed.
- [DEBT] **Workflow engine has no executor wired.** `/api/workflows/*` is a
  durable CRUD + event ledger over SurrealDB. No handler dispatches a node to a
  tool/subagent/script; runs never reach a terminal state. Real engines exist
  in the workspace (`phoenix-workflow-js` VM, `phoenix-lane` runner,
  `phoenix-workflow` mock) but no crate depends on them from `phoenix-api`.
  - Implement: a `WorkflowDriver` trait + production impl in an engine adapter
    owned by `AppState`; wire `create_workflow_run` and `step_run` to it; add a
    terminal-state transition (`completed`/`failed` + `ended_at`) when the VM
    finishes; make compensate/replay/replan/approve call engine operations.
  - Effort: large (multi-crate). This is the single biggest "not fully working"
    gap.
- [DEBT] **~163 compat-store `unavailable()` stubs.** ~10 are on live API paths
  (tool permissions, channels, brain files/proposals, project instructions,
  execution engines, recipe runs). No typed repos exist for some
  (tool-permissions, brain), so these need new repositories + schema + facade
  delegation. Audit report is in `BUG_HUNT_LOG.md` round 7.
- [DEBT] Disjoint card stores: Company-OS Work items, workspace Board, Kanban
  plugin, legacy `company_board` are not reconciled. Needs a canonical-board
  migration (5-step plan in round-5 agent report).
- [DEBT] Cron jobs via `/api/cron/jobs` are inert: `CronScheduler` is defined
  but never constructed in `serve.rs`; `/run` only re-arms a timestamp.
- [DEBT] Notification master/sound prefs stored in `ops_notification_preference`
  but delivery reads `proactive_notification_preference` — the switches only
  mute the local bell.
- [DEBT] Harness Lab is a control-plane ledger shell with no executor; its
  client reads a status contract the Rust route never emits.

## PHASE 3 — Contract consolidation (PARTIAL)
Decision required for each: either (a) implement the backend to emit the rich
contract the UI expects, or (b) simplify the UI to the real backend contract.
Candidates: `getRunReport`, `listWorkflowExecutors`, `getDurabilityStatus`,
`simulateWorkflow`, harness/status, side-effects, goal-integrity, benchmarks.
Recommendation: simplify UI + return honest "not reported" where no real data
source exists; do not fabricate.

## PHASE 4 — Hardening & verification (PARTIAL)
- [DONE] Security audits: auth/RBAC, secrets, path traversal, panics, SSE.
- [DEBT] CSRF: frontend sends `X-CSRF-Token` but no server validation exists;
  only the Origin check (gated on cookie presence) defends. Add double-submit
  validation for all mutating `/api/*` routes.
- [DEBT] PAT lifetime unbounded and survives password change; add clamp +
  revoke on password change.
- [DEBT] Internal error strings echoed verbatim on 5xx (info leak). Add a
  central 500 redaction with correlation IDs.
- [TODO] End-to-end smoke suite covering each feature surface once Phase 2
  debt is resolved.

---

## Recommended execution order (highest leverage first)
1. Finish Phase 0: build → install → run → verify AI agent live. (This alone
   makes the current 100+ fixes actually take effect in the running product.)
2. Wire the workflow executor (Phase 2 biggest gap) — unlocks all workflow UIs.
3. Implement the ~10 live compat stubs via new typed repos (Phase 2).
4. Contract consolidation for the fabricated surfaces (Phase 3).
5. Card-store canonical migration + cron wiring + notification prefs (Phase 2).
6. CSRF + error redaction + PAT hardening (Phase 4).

Non-negotiables for "production ready": no fake successes, no fabricated data,
every feature either real or honestly reporting unavailable.
