# Phoenix master plan (advanced consolidated)

Status: ACTIVE. This is the consolidated, most advanced version of the plans:
`PHOENIX_CLOSED_LOOP_SYSTEM_PLAN.md` (loop), `PHOENIX_BACKEND_FULL_COVERAGE_PLAN.md` (subsystems), `PHOENIX_BOT_MODE_MASTER_PLAN.md` (bot mode), `PHOENIX_AUTONOMOUS_SWEEP_PLAN.md` (coverage method), `PHOENIX_UI_LIVE_TEST_PLAN.md` (case inventory + D-rows), `PHOENIX_SWEEP_FINDINGS.md` (queue), `PHOENIX_LIVE_TEST_RESULTS.md` (ledger).

## 1. Vision

Phoenix is a plugin-composed AI agent platform (Rust host, SurrealDB store, React frontend). This plan makes it *provably* correct and complete: every feature tested on the real running product, every claim backed by evidence, every defect fixed at its cause with a test, and the whole loop running continuously under parallel agent lanes with no operator babysitting.

Success = a bot that owns its model, skills, memory, sandbox policy, tool grants, learning state and UI - each proven by a cross-bot negative test - plus a backend whose every surface has been verified against its own client and the database.

## 2. Operating system for the loop

### 2.1 Actors
| Actor | Job | Writes? |
|---|---|---|
| Lead | browser sweeps, triage, queue owner, gate re-runs, commits | queue + commits |
| Hunter (5 varieties: contract, truth, lifecycle, realtime, boundary) | find defects with evidence | no |
| Fixer | fix one defect group in exclusive paths with RED->GREEN | its paths only |
| Verifier | independent re-check with adversarial counterexamples | no |
| Automation | spawn bounded rounds on a schedule | via round agent |

### 2.2 The single queue
`PHOENIX_SWEEP_FINDINGS.md`: inventory tables (`<ID> | sev | title | owner`) plus one queue-state table (`ID | state | claimed by | attempt | details | verify evidence | updated`).
States: `open -> claimed -> fixing -> gated -> verifying -> closed`, or `regressed`, `escalated`, `blocked`, `deferred`, `dup-of <ID>`. Absent = open. One writer (the lead / round queue-writer).

### 2.3 Round protocol
`HUNT -> FILE -> TRIAGE -> FIX -> GATE -> VERIFY -> CLOSE/REGRESS -> LEDGER`, repeated.
- GATE is always the lead: `bun run typecheck` + matching unit tests, or `cargo check -p <crate> --all-targets -j 1` (`CARGO_TARGET_DIR=C:\phx-t`, `CARGO_INCREMENTAL=0`) plus DB-backed tests only through `powershell/tests/Run-IsolatedDbTests.ps1`.
- VERIFY is prompt-based: re-run the original failing prompt/scenario and a changed variant; record both.
- Two failed attempts -> escalated with both reports.

### 2.4 Verification layers
L1 UI (exact text/DOM/aria), L2 API read-back, L3 DB read-back after reload/restart, L4 logs (zero new ERROR **and** important events present), L5 disk bytes, L6 realtime second tab exactly once. A case passes only when all applicable layers agree.

### 2.5 Resource locks
One Cargo command at a time; one isolated DB run; browser only for the lead; one owner per file; target 10 concurrent lanes (5-8 Rust fixers, the rest frontend/hunters).

### 2.6 Cadence and resilience
In-session rounds + automation `aut_2849ed789001ahyXubv78zDCGK` (every 2 hours, overlap-guarded by `.superpowers/sweep-round.lock`, expires 24h after set; extend/pause/delete any time). State survives restarts in the documents; the next round resumes from the first `open`/`regressed` row.

### 2.7 Non-negotiables
Evidence before assertion; honest states (unrun = BLOCKED, outage = BLOCKED never FAIL/PASS, unknown is not 0); fix at the cause; no lint suppression, no weakened tests, no embedded DB, no compiler bypass; external SurrealDB only; unsafe/suppression counts only go down.

## 3. Subsystem coverage matrix

| Subsystem | Prefix | Verify | Layers |
|---|---|---|---|
| Bot mode | BM/BOT | selection, pinning, persona, per-bot model/skills/caps/toolsets, thread+rail, memory scope, lifecycle, routines, inbox, presence, preset, settings, rooms, mentions, bot+project | L1 L2 L3 L4 |
| Projects | P/PRJ | every create field, edits, crew/roles, room, conversations, all tabs, filters, deep links, delete/orphans | L1 L2 L3 L4 |
| Kanban | K/KAN | boards, every card field, both move paths, recurring, CSV, WIP, metrics, bulk, filters, live sync | L1 L2 L3 L4 L6 |
| Scheduler | SCH | trigger kinds, timezone, fire once, history/deliveries/incidents, terminal guards, subresources | L2 L3 L4 |
| Memory | MEM | every store (see 4) | L2 L3 L4 |
| Proactive | PRO | status, signals, attention, trust, insights, inbox, admission, tick, cards->board | L2 L3 L4 |
| Subagents & swarms | SUB/SWM | batches, delegation, swarm leader/members/messages/board, work board | L2 L3 L4 |
| Sentinel/Autonomy | SEN | observe-only pass, reports, signals, escalations + note, readiness, quarantine | L2 L3 L4 |
| Messages | MSG | rooms, send, members, mentions+admission, details, DM inbox, read state, edit/delete/forward, two-tab, reconnect | L1 L2 L3 L4 L6 |
| Workflows & runs | WF/RUN | CRUD, plans+approval, start, events, resume/cancel/pause, fork/replay/compensate/patch/signals, triggers, run inspector | L1 L2 L3 L4 |
| Durable docs | DUR | conversations, entries, documents, submissions, tasks, watch/stream, auth | L2 L3 L4 L6 |
| Channels & MCP | CH/MCP | providers, connect/disconnect, bindings, delivery, MCP config + staged runtime | L2 L3 L4 |
| Skills & harness | SK/HAR | catalog, tiers, usage, proposals, workshop, install/remove/reload, harness status/bundles/promotions/runs/budgets | L2 L3 L4 |
| Evolution & Forge | FORG | candidates, benchmark, gate, rollback, ledger, update-state | L2 L3 L4 |
| Auth & tenancy | AUTH/TEN | credential policy, ownership scoping, principal per route, owner migration, cross-owner refusal | L2 L4 |
| Ops & console | OPS | health, status, version, vitals, network, companies, reliability, readiness, advice, plugins, commands | L2 L4 |

## 4. Memory matrix (every universe, tested separately, never summed)

Record store (`memory_item`): write/read/recall/update/forget, per-owner and per-bot scope, expiry, prune, backup round-trip.
Legacy tiers (episodic/semantic/working/procedural/prospective): each tier's write/read/clear, the 500-row cap disclosed, no dead state shown as live.
Substrate blackboard: post/read per section, follow stream delivers updates and closes, failed reads are errors.
Graph engine/RAG: ingest -> nodes/edges -> vector recall returns the document, HNSW honoured.
Letta blocks: block write/read, per-bot scope.
Brain/dreaming: consolidation records what it merged, nothing lost silently.
Facts API: limit honoured, only live states, counts equal rows.
Per-bot scope: bot A's codeword invisible to B and recalled by A (the isolation proof).

## 5. Logging standard (both directions)

Required per event class: request 5xx (ERROR: correlation id, route, owner, entity, cause); refused mutation (WARN); discarded must-handle result (WARN/ERROR - never silence); audit write failure (ERROR); SSE open/close/reconnect/lag (INFO/WARN); scheduler tick/claim/fire/skip (INFO); memory write/embed/prune/consolidate (INFO/WARN); bot dispatch/admission/reply (INFO); provider failure (WARN).
Verified two ways: (a) zero new ERROR lines on happy paths; (b) a forced failure produces exactly one structured line with those fields.
Work: every `let _ =`, `.ok()`, `unwrap_or_default()` on a must-handle path gains a log (this equals the ERR hunt).

## 6. Realtime matrix

Room stream, board stream, run stream (chat + thread), durable watch, notifications, swarm stream, memory blackboard, cross-tab chat, restart: one subscription per scope, resume not duplicate, scope filtering, monotonic ids bound to the stream, lag disclosed, in-place updates, error frames surfaced, honest polling fallback.

## 7. Bot mode program (the flagship)

### 7.1 Per-bot ownership today (verified) vs to build
Verified: model field, skills selection, capabilities, toolsets, soul, canonical thread, routines, inbox/DM, subagent preset, learning ledger, project membership.
To build (each needs a cross-bot negative test): memory scope enforcement, self-authored skill workspace, MCP grants, sandbox policy, provider key reference, channel identity, learning isolation, notification preferences, optional home project.

### 7.2 Phases
0. Harness: two disjoint bots + a control, the codeword protocol, a bot coverage register.
1. Truth/contract completion of the bot surfaces (most rows already fixed in the sweep).
2. Isolation wave B1 memory, B2 skills workspace, B3 access (MCP + sandbox), B4 learning, B5 identity (provider/key, channels), B6 notifications/home project.
3. UI completion: Overview, Chats, Work, Organization, Access, Memory, Skills, Learning, Settings - honest states, real tablists, ConfirmDialog on destructive actions.
4. Full BM matrix run (seven passes per feature).
5. Closed-loop rounds over bot mode.
6. Deploy and ratchet.

### 7.3 UI/UX rules for every bot panel
Show the source; absent values say not-reported; failures stay failures; no dead controls; destructive actions confirm; counts match rows; a bot's own data is labelled with its scope.

## 8. Security/tenancy decisions needed (operator)

- BND3-1/2/3: ownership scoping for `/api/bots/**` and plugin routers; enabling auth on an existing `local-user` installation locks the owner out.
- BND2-2: durable routes merged after the auth layer.
These block whole classes of S2s and are architectural, not fixable blind.

## 9. Parallel execution waves

Wave A hunting: 5 hunter varieties over the subsystem matrix (read-only, any surface).
Wave B backend fixers (Rust, serialized on Cargo): memory-scope, skills-workspace, access/MCP/sandbox, learning, identity/channels, durable/realtime, scheduler, sentinel, messages, logs.
Wave C frontend fixers (parallel with B): bot detail, bot gallery/chat, messages, sections, primitives.
Wave D verification: verifiers + live prompt re-runs by the lead.
Wave E docs/ratchet.
Rule: one owner per file; a lane needing another's file stops and reports; Cargo serializes all Rust; browser only for the lead.

## 10. Quality gates

Rust: `cargo check`, `cargo rustc -- -D warnings`, `cargo clippy -- -D warnings`, `cargo doc` with `-D warnings`, `--no-default-features` for feature configs, no suppressions/unsafe additions.
Frontend: `bun run typecheck` + full unit suite green; no `@ts-ignore`, `as any`, non-null `!` bypasses.
Docs: facts generator and docs checker green; no stale counts.

## 11. Update/deploy plan

1. Commit every gated scope.
2. Regenerate generated files (`qa/endpoint-manifest.json --write`, docs facts).
3. One authorized rebuild: `cargo build --locked -p phoenix-cli --bin phoenix -j 1`.
4. Restart the gateway on the new binary; re-run every held live row.
5. Re-run the full gates; update the queue/ledger with the deployed revision.

## 12. Risk register

| Risk | Mitigation |
|---|---|
| Per-bot claims unproven | the codeword negative test is the gate |
| Provider instability / step budget | 3-lane retry then BLOCKED; propose `max_steps` patch |
| Shared-checkout churn | one owner per file, commit per settled scope, lead gates on a stable tree |
| Cargo saturation / OOM | serialize, `-j 1`, `CARGO_INCREMENTAL=0`, one lane at a time |
| Auth/tenancy design | operator decision before touching it |
| Context loss in long sessions | all state in the documents; each round starts from them |

## 13. Milestones

M0 harness + register; M1 bot surfaces honest; M2 memory isolation proven; M3 skills/access/learning/identity; M4 bot UI complete; M5 full BM matrix; M6 multi-tenant decision; M7 deploy and re-verify; M8 queue empty of S1/S2.

## 14. Snapshot (2026-12-18)

64+ verified commits of fixes on `main`; ~490 findings indexed across 30+ hunt rounds; frontend suite green; Rust fixes gated but not live (older running binary); five hunter varieties with multiple rounds; the 2-hour automation active. Open operator decisions: tenancy/ownership, durable auth, one rebuild+restart window.
