# Phoenix full backend coverage plan (all major features, closed loop)

Status: ACTIVE. Companion documents: `PHOENIX_CLOSED_LOOP_SYSTEM_PLAN.md` (the loop design), `PHOENIX_AUTONOMOUS_SWEEP_PLAN.md` (coverage method), `PHOENIX_SWEEP_FINDINGS.md` (the queue), `PHOENIX_LIVE_TEST_RESULTS.md` (the ledger).

## 1. Goal

Complete backend verification of every major Phoenix subsystem - bot mode, projects, kanban, scheduler, memory, proactive, subagents/swarms, Sentinel, messages, workflows, runs, durable documents, channels/MCP, skills, harness, evolution, auth/tenancy, ops/console - on the real running gateway, in the closed loop, with parallel lanes that never collide.

"Complete" means: every feature row in the coverage register is PASS, BLOCKED-with-reason, or operator-deferred; every S1/S2 defect is closed with a test; logging is both clean (no new errors) and present (important events actually recorded); realtime behavior is proven in two tabs.

## 2. Subsystem matrix (case prefixes, verification, owners)

Each subsystem gets a register section and case ids. Verification = which layers apply (L1 UI, L2 API, L3 DB read-back, L4 logs, L5 disk, L6 realtime).

| Subsystem | Case prefix | Core features to verify | Layers | Primary evidence source |
|---|---|---|---|---|
| Bot mode | BM/BOT | selection (palette tag/switch/chip/pin), persona, per-bot model/skills/caps/toolsets, own thread + rail, memory scope, create/edit/clone/evolve/smoke/archive/delete, routines, inbox, presence, subagent preset, settings panels, room membership, mention dispatch + admission, bot+project | L1 L2 L3 L4 | `/api/bots/**`, bot detail page, run records |
| Projects | P/PRJ/PR | create fields (name/desc/instr/folder/company/constitution), settings edits, crew add/remove/roles/presence, room provisioning, conversations binding, all detail tabs, board tab, messages tab, memory, governance, activity, work & cost, autonomy, filters/counts, deep links, delete + orphans | L1 L2 L3 L4 | `/api/projects/**`, plugin API, project hub |
| Kanban | K/KAN | boards+scope, card CRUD, every field (stage/priority/assignee/project/company/description/evidence/deps/estimate/blocked/progress/deadline/time/comments), both move paths, recurring, CSV, WIP, metrics, bulk, filters/search/swimlanes, live sync, persistence | L1 L2 L3 L4 L6 | plugin `/v1/**`, company aggregate, board UI |
| Scheduler | SCH/LIF | create (cron/interval/once), timezone honesty, fire exactly once, run history, deliveries, incidents, pause/resume/delete, terminal guards, subresources, trigger preview | L2 L3 L4 | `/api/scheduled-tasks`, `/api/automations`, run rows |
| Memory - every store | MEM/TRU | record store (`memory_item`), legacy tiers (episodic/semantic/working/procedural/prospective), substrate blackboard, graph engine/RAG, Letta blocks, brain/dreaming consolidation, facts API, lifecycle pass, prune, backup/import, per-bot scope | L2 L3 L4 | `/api/memory/**`, memory plugin `/v1/**`, substrate tables |
| Proactive | PRO | engine status, signals, attention, trust, insights, inbox, admission, config, tick dispatch, cards->board | L2 L3 L4 | proactive plugin `/v1/**`, proactive section |
| Subagents & swarms | SUB/SWM | managed subagents, batches (create/list/state/reopen/cancel/retry/items/results), delegation, swarm create/list/leader/messages/board, work board, swarm runs | L2 L3 L4 | `/api/subagents/**`, `/api/swarms/**`, delegation |
| Sentinel/Autonomy | SEN | run pass (observe-only), reports, signals, escalations resolve with note, readiness, quarantine | L2 L3 L4 | `/api/autonomy/**`, `/api/sentinel` |
| Messages | MSG/MS | rooms list/open/send, members, mentions + admission, details tabs, polls/files/activity, DM inbox, read state, edit/delete/forward/reactions, realtime two-tab, reconnect | L1 L2 L3 L4 L6 | `/api/groups/**`, messages plugin |
| Workflows & runs | WF/RUN | workflow CRUD, plans + approval, start/run, events, resume/cancel/pause, fork/replay/compensate/patch/signals, triggers, run inspector (usage/verification/transcript/artifacts/delivery), runs page | L1 L2 L3 L4 | `/api/workflows/**`, `/api/runs/**` |
| Durable documents | DUR | conversations CRUD, entries, documents, submissions, tasks, watch/stream, auth boundary | L2 L3 L4 L6 | `/api/durable/**` |
| Channels & MCP | CH/MCP | provider list, connect/disconnect, bindings, delivery, MCP config, staged runtime honesty | L2 L3 L4 | `/api/channels/**`, `/api/mcp/**` |
| Skills & harness | SK/HAR | skill list/tiers/usage/proposals/workshop, install/remove/reload, harness status/bundles/promotions/runs/budgets | L2 L3 L4 | `/api/skills/**`, `/api/harness/**` |
| Evolution & Forge | FORG | candidates propose/benchmark/gate/rollback, ledger, update-state | L2 L3 L4 | `/api/evolution/**` |
| Auth & tenancy | AUTH/TEN | credential policy, ownership scoping, principal per route, owner migration, cross-owner refusal | L2 L4 | middleware + per-route probes |
| Ops & console | OPS | health, status, version, vitals, network, companies, reliability, readiness, advice, plugins, commands | L2 L4 | `/api/ops/**` |

## 3. Memory plan (every store, every tier)

Phoenix keeps more than one memory universe. Each is tested separately and never summed into one number:

| Store | What to prove |
|---|---|
| `memory_item` (record store) | write -> read -> recall -> update -> forget; per-owner and per-bot scope; expiry; prune; backup/import round-trip |
| Legacy tiers (episodic / semantic / working / procedural / prospective) | each tier's write/read/clear; the 500-row per-tier cap is disclosed; refuted/superseded facts never shown as live |
| Substrate blackboard | post/read per section; follow stream delivers updates and closes; failed reads are errors, not empty sections |
| Graph engine / RAG | ingest -> node/edge reads -> vector recall returns the document; HNSW index honoured |
| Letta blocks | block write/read; memory scope per bot |
| Brain / dreaming | consolidation run records what it merged; nothing is lost silently |
| Facts API (`/memory/facts`) | limit honoured; only live states; counts match rows |
| Per-bot memory scope | bot A's facts never appear for bot B (the codeword test BI-06) |

Rule: "tiers" and "items" are different universes - the UI must never print one total that pretends they reconcile.

## 4. Logging plan (add logs where they matter)

Today's evidence rule only checks for *no new ERROR lines*. This plan also requires that important events ARE logged, at the right level, with the right fields. Standard per boundary:

| Event class | Level | Required fields |
|---|---|---|
| Request failed (5xx) | ERROR | correlation/request id, route, owner, entity id, cause |
| Mutation refused (4xx with a reason) | WARN | route, owner, entity, reason |
| Swallowed/best-effort result that failed | WARN or ERROR (never silence) | what failed, what was kept, correlation id |
| Audit journal write failed | ERROR | entity, action, cause |
| SSE open/close/reconnect/lag | INFO/WARN | channel, scope, reason, missed frames |
| Scheduler tick / claim / fire / skip | INFO | job id, occurrence, outcome |
| Memory write/embed/prune/consolidate | INFO/WARN | owner, scope, count, outcome |
| Bot dispatch / mention admission / reply | INFO | room, bot, message, run id, admitted/refused |
| Provider failure | WARN | provider, model, class, retried lanes |

Work per subsystem: grep every `let _ =`, `.ok()`, `unwrap_or_default()` on a must-handle path and add a log where the result is discarded (this doubles as the ERR hunt). Verify: (a) L4 zero new ERROR lines on happy paths; (b) a forced failure produces exactly one structured line with the fields above (log-presence test per event class).

## 5. Real-time testing plan

| Path | Test |
|---|---|
| Room stream | two tabs: send in A, appears once in B; bot reply arrives live (RT-3); reconnect has no duplicates; archived room behavior |
| Board stream | two tabs: card create/move/edit in A appears once in B; lag emits resync; board filter honoured |
| Run stream | token streaming incremental, stop, resume, reconnect from Last-Event-ID, cursor bound to the run |
| Durable watch | conversation filter (RT-2), lag resync (RT-4) |
| Notifications | bell badge increments live; mark-read propagates |
| Chat cross-tab | tab B follows tab A's thread (D-9) |
| Restart | backend restart mid-session: streams reconnect, no duplicates, no data loss after reload |

## 6. Parallel lane allocation (no two lanes on one file)

Round structure: 1 lead + 5 hunter varieties + up to 8 fixers, each fixer owning one file group.

| Wave | Lanes | File groups |
|---|---|---|
| Hunting | contract, truth, lifecycle, realtime, boundary | read-only - any surface |
| Fix wave 1 (Rust) | bots | company_workforce.rs, workforce.rs |
| | projects | projects.rs, operator.rs, project_instructions.rs, parity projects.rs |
| | kanban | phoenix-kanban/** |
| | messages | groups.rs, threads.rs, messages plugin |
| | scheduler | scheduled.rs, phoenix-scheduler/** |
| | memory | memory.rs, memory-service, memory-support |
| | durable/realtime | durable crates, groupchat, live.rs |
| | sentinel/autonomy | autonomy.rs, war_rooms.rs |
| Fix wave 2 (frontend) | up to 4 | one directory family each: bots/**, chat-shell/**, messages/**, sections/** |
| Cross-cutting | unsafe/suppression | one crate at a time, no overlap with a fixer |

Rules: Cargo serializes across all lanes; each lane's gate is re-run by the lead; a lane that needs a file another lane owns stops and reports.

## 7. Update/deploy plan

1. Finish and commit the in-flight Rust fixes (each gated).
2. Regenerate `qa/endpoint-manifest.json` (`--write`), docs facts (`generate-facts.mjs`) and any generated inventory.
3. Rebuild `phoenix.exe` once the workspace is green (`cargo build --locked -p phoenix-cli --bin phoenix -j 1`), with the operator's authorization.
4. Restart the gateway on the new binary and re-run every held live row (BND-1, D-32/37/38/40, RT-7, the auth boundary).
5. Re-run the full frontend suite and the workspace gates (`cargo check`, `cargo rustc -- -D warnings`, `cargo clippy -- -D warnings`, `cargo doc`).
6. Update the queue and ledger with the deployed revision.

## 8. Round order and exit criteria

1. Auth/tenancy architecture decision (operator) - blocks a class of S2s.
2. Deploy window (rebuild+restart) - unblocks live re-verification of every committed Rust fix.
3. Logging-presence pass per subsystem.
4. Memory matrix (all stores) including the per-bot codeword isolation.
5. Realtime matrix.
6. Remaining S2s by subsystem, then S3 batches.
7. Unsafe/suppression ratchet.

Exit: coverage register complete (no untested rows), all S1/S2 closed or operator-deferred, every original FAIL re-run and passed, and the queue/ledger agreeing with `git log`.

## 9. Snapshot (2026-12-18)

64 verified commits; ~470 findings indexed; 5 hunter varieties with 3+ rounds each; frontend suite green; Rust fixes gated but not live (the running gateway is an older binary); the 2-hour round automation active.
