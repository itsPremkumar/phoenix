# Phoenix — Full Production-Readiness Program

## Context

Phoenix is already far along: ~190 verified fix commits, live-verified real-time agent chat (SSE streaming + tools + persistence), persistent SurrealDB (rocksdb datastore, survives restarts), UI verified per-view with seeded data, `cargo check` 0 errors, 3107/3107 frontend tests, and the optimization mission (56 commits) complete. Uncommitted in the working tree: **Phoenix Link** (E2E agent-to-agent messaging) — routes, plugin crate, frontend client, Messages "External" chip are done; identity-init, startup-announce, contacts, approval-gate remain.

This program closes every known gap so the platform runs **non-stop for months, proactively**, with every feature verified working. Evidence base: PRODUCTION_READINESS_PLAN.md, BUG_HUNT_LOG.md, FULL_SYSTEM_VERIFICATION_REPORT.md, HONEST_STATUS.md, FEATURE_INTERLINKING_ANALYSIS.md, PHOENIX_LINK_COMPLETION_PLAN.md.

## Ground rules (established workflow, honored throughout)

- **Verify via the real runtime path**: install binary → `phoenix serve` → drive the real browser UI. Never claim a fix is done until it is exercised live.
- **Honesty rule**: every feature either works against real storage/logic or reports a clear error — no fake success, no fabricated data, no masking errors with empty 200s.
- **Never weaken tests**; add golden tests for new contracts.
- **Build gates sized to this machine** (5.9 GB RAM, hours-long builds): per-phase gate = `cargo check --workspace -j 1` + `tsc --noEmit` + `node --test tests/unit/*.test.mjs`; full `profile.fast` release build **once** at the end (then install to `%APPDATA%\phoenix\bin` and restart the service).
- **Commits**: one commit per completed, verified feature (green gates first). Stage only files I touched.
- **Subagents run serialized** (one at a time — machine constraint).
- **Storage safety**: keep SurrealDB datastore path explicit; never point tests at live `PHOENIX_HOME`; respect the SurrealKV lock.

---

## Phase 0 — Land in-flight Phoenix Link (working tree)

1. Finish the 4 remaining features from PHOENIX_LINK_COMPLETION_PLAN:
   - **#2 identity init**: `POST /api/phoenix-link/identity/init` → generate keypair, store via `file:` secret ref; plus support `[phoenix_link].private_key = "file:..."`.
   - **#5 startup announce**: call `client.announce()` once at serve startup when enabled (near worker spawn in serve.rs), log accepted/failed relay counts.
   - **#6 contacts**: `GET /api/phoenix-link/contacts` derived from persisted `phoenix_link_message` (handle + last-seen); small contact picker in the External pane.
   - **#8 approval gate**: surface the untrusted-data notice in the External pane; require owner-approval path for sends to new recipients via existing `permissions.auto_max_risk` policy.
2. Gate: `cargo check -p phoenix-api`, `tsc`, frontend unit tests; commit as one feature commit.

## Phase 1 — Always-on runtime core ("runs for months non-stop, proactive")

1. **Cron scheduler goes live**: `CronScheduler` is defined but never constructed in serve.rs — construct it, arm it with jobs from `/api/cron/jobs` + scheduled jobs + automations, and make `/run` actually execute (not just re-arm a timestamp). Verify a job fires on schedule in the live process.
2. **Proactive engine loop**: wire the proactive-candidate pipeline into an autonomous loop — generate candidates → score → act within policy (`max_auto_risk` gates) → notify. Verified live by triggering a candidate and watching the agent act + notify without a user prompt.
3. **Supervisor coverage**: audit every `tokio::spawn` in the serve path; move all long-lived loops under the existing `spawn_supervised` (backoff + crash-loop detection, already fixed for the Unhealthy path). No background loop may die silently — a dead loop must be restarted and logged.
4. **DB resilience**: SurrealDB reconnect/backoff on dropped connections mid-run; confirm schema statements use `OVERWRITE` so restarts upgrade safely; datastore health surfaced in doctor + `/api/ops/status`.
5. **Doctor truthfulness**: fix doctor reporting the legacy `database.url` path instead of the real datastore; tray/service must report real state (currently false success).
6. **Soak-safety audit** (months-long resource discipline): sweep for unbounded growth — in-memory caches/maps, SSE connection cleanup on disconnect, thread/event store retention, subagent lifecycle limits, artifact/log/disk growth guards; add log rotation for the tracing file sink.
7. **Graceful degradation**: verify a SurrealDB outage yields honest 503s + auto-recovery, not a crashed server.

## Phase 2 — Big functional gaps (the "not fully working" list)

1. **Workflow executor** (single biggest gap): `WorkflowDriver` trait + production impl in an engine adapter owned by `AppState` (real engines exist: `phoenix-workflow-js` VM, `phoenix-lane` runner). Wire `create_workflow_run`/`step_run` to it; add terminal transitions (`completed`/`failed` + `ended_at`); make compensate/replay/replan/approve call engine operations. Verified by running a real workflow to a terminal state in the UI.
2. **~10 live compat-store `unavailable()` stubs** → typed repositories + schema (pattern: existing `repositories/` + `schema/mod.rs all_statements()`): tool permissions, channels/bindings, cognitive brain (files/proposals), project instructions, execution engines, kanban comments, recipe runs, bot state transitions, harness lessons, memory extraction health.
3. **Notification delivery**: delivery path reads `proactive_notification_preference` while master/sound prefs live in `ops_notification_preference` — unify so the switches actually control delivery.
4. **Card-store canonical migration**: reconcile Company-OS work items / workspace Board / Kanban plugin / legacy `company_board` behind one canonical board (5-step plan already drafted in BUG_HUNT_LOG round 5).
5. **Harness Lab**: give the control-plane ledger a real executor or honest "not reported" panels — no fabricated status.

## Phase 3 — Contract consolidation + tracked bug backlog

1. Fabricated-surface decisions (implement or honestly "not reported"): harness/status, workflows report/executors/durability, side-effects, goal-integrity, parity capability flags.
2. Thread contract fixes (BUG_HUNT round 7 deferred): rename/move/branch/compact no-ops or 422, token-usage null, `search_threads` first-page-only, `undo_thread` intent-only.
3. Round-1/2 tracked: kill-switch `paused_bots`/`paused_count`; run deep-link `?run=` consumed by RunInspectorSection; room-run "Start a run" targets nonexistent `/groups/{name}/runs`; `/runs/{id}/join` returns JSON but client requires SSE; composer delegation/plan-mode 501s; regenerate/edit-resend missing; Stop must actually cancel the server run.
4. Round-4 tracked: swarm plugin cross-swarm message leak (`list_messages` discards `swarm_id`); memory consolidation duplicate facts; `workspace_ops` payloads drop `tagline`/`autonomy_tier`/`description`; OpenRouter cache mutex held across network fetch; frontend hardcoded model fallback.
5. Round-6 deferred: notification sound prefs in delivery path; autoplay stale state; plans/attempts session-only persistence; deliverables API.
6. SSE latent gaps: Content-Location header for pre-first-frame reconnects; O(n²) text snapshot fix; subagent task panels never receiving custom events (non-breaking, producer-side only).

## Phase 4 — Fresh full-system bug hunt (every slice, serialized rounds)

Re-run the proven BUG_HUNT_LOG protocol with fresh rounds over slices not recently swept: chat/execution, providers/models, memory/skills/learning, swarm/team, company/kanban, notifications/voice/settings, goals/brain/proactive, A2A/MCP, CLI/config/runtime, DB schema integrity. Each round: specialist agent audits a slice → I fix confirmed bugs → `cargo check` + tests gate → live re-verification of each fix. Zero unfixed tracked items at the end (each either fixed or explicitly decided).

## Phase 5 — Feature interlinking (every feature properly linked)

Close the 5 gaps in FEATURE_INTERLINKING_ANALYSIS.md:
1. Kanban card `assignee` (bot name) → clickable bot profile.
2. Bot → Messages/Kanban deep links with real `?room=`/card targets (not generic links).
3. Decide + implement company-store unification (core `/api/companies` vs workspace plugin) — one directory, both views.
4. Bot page room list gains `?room=` targets.
5. Migrate remaining hand-spelled URLs to the canonical deep-link builders (`workspace-view.ts:172-199`) so renames can't silently break links.

## Phase 6 — Security hardening

1. CSRF double-submit validation on all mutating `/api/*` routes (frontend already sends `X-CSRF-Token`; add server validation alongside the Origin check).
2. PAT lifetime clamp + revoke-on-password-change.
3. Central 500 redaction with correlation IDs (no internal error strings echoed).
4. A2A JSON-RPC stub: implement or honestly disable with a clear error (decide by usage).

## Phase 7 — Verification gate: every feature, real runtime

The full protocol, executed against the installed release binary:
1. **Build + install**: `profile.fast` release build → install → restart service → `phoenix doctor` all-Pass (with correct DB path) → `/api/health` 200.
2. **API sweep**: re-run the full `/api/*` probe (1,350 paths) — zero unexpected 500s; every stub either implemented or honestly labeled.
3. **Browser verification**: drive every view live (Chat, Bots, Projects, Companies, Board, Messages, Workflows, Skills, Memory, Notifications, Usage, Settings, Harness, APEX, Phoenix Link External pane) — CRUD each surface, zero console errors.
4. **Live agent turn**: streamed prompt with real tool calls through the browser relay; tokens/cost counters real.
5. **Proactive proof**: trigger a proactive candidate → agent acts autonomously within policy → notification delivered with the correct preference honored.
6. **Cron proof**: create a job via API → observe it fire on schedule in the live process → result persisted.
7. **Workflow proof**: create + run a workflow through the UI to a terminal state.
8. **Phoenix Link proof**: send/receive roundtrip between two identities (live relay test per the completion plan's verification section).
9. **Restart persistence**: restart SurrealDB + Phoenix; all data survives; schema upgrades apply cleanly.
10. **Soak test**: 24h+ continuous run — flat memory (no leaks), no dead background loops, log rotation working, disk stable. This is the "runs for months" dress rehearsal.

## Phase 8 — Improvements beyond parity (better than other agents)

Small, high-leverage upgrades layered on the verified base:
1. Proactive intelligence: better candidate scoring + deduped facts (fixes consolidation duplication), quiet-hours + rate caps.
2. Memory: consolidation idempotence already fixed — add recall-quality golden tests.
3. Phoenix Link as differentiator: contacts, presence, board topics fully productized.
4. Model routing: fix OpenRouter mutex + frontend stale-fallback so the catalog is always fresh.

## Execution order & gates

Phases 0→1→2→3→4→5→6→7→8. After **every** phase: `cargo check --workspace -j 1` (0 errors) + `tsc --noEmit` (clean) + full frontend unit suite (all pass) + live runtime verification of that phase's features + one feature commit. Only Phase 7 triggers the multi-hour release build.

## Risks & constraints (managed, not ignored)

- Build times (hours) — mitigated by per-phase check-only gates and one final release build.
- Serialized subagents — exploration/audit rounds run one at a time.
- Storage contamination — tests never touch live `PHOENIX_HOME`; SurrealDB datastore path always explicit.
- Scope: this is the full platform (per your standing expectation), executed in dependency order so each phase lands working and verified.