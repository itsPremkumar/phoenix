# Phoenix Bot Mode — Advanced Plan (surpassing Hermes Agent)

Target: a Bot Mode where every bot is a durable, self-improving colleague —
not a profile folder. Benchmarked feature-by-feature against Nous Research's
**Hermes Agent Bot Mode** (docs: hermes-agent.nousresearch.com/docs/user-guide/bot-mode).
Everything rides Phoenix's existing canonical seams: `bot`/`bot_model_config`/
`bot_routine`/`workforce_event` tables, `BotProfileRepository`, the forge, the
ticket worker, bot routines, workforce_event audit, and the company/kanban/
messages integrations. No profile folders, no second store.

## Where Phoenix already LEADS Hermes

| Capability | Hermes | Phoenix today |
|---|---|---|
| Storage | file folders per profile | durable owner-scoped SurrealDB rows |
| Identity history | SOUL.md, one file | **soul revisions + proposals + review + rollback** |
| Self-improvement | none documented | evolve route + profile proposals (needs wiring into a loop) |
| Autonomy | routines only | routines **+ ticket worker** (bots pick up kanban work) |
| Governance | none | kill switch, fleet health, org chart, budgets, max_concurrency |
| Audit | logs | workforce_event per transition (paused→resumed→deleted…) |
| Economy | none | per-bot budgets, cost telemetry (usage totals) |
| Team context | none | bots as company employees; project crews |
| Creation | 3-field + clone | **transactional forge**: steps, smoke test, rollback report, templates |

## Tier 1 — Parity + polish (close the gaps)

| # | Feature | Seam |
|---|---------|------|
| B1 | **Roster 2.0** — latest-message preview, per-bot timestamps, roster search, "Active now" filter, hide/show eye-toggle, user-made sections (drag-drop filing) persisted durably | bot list + agent_message last-per-bot + a `bot_section` kv per owner |
| B2 | **Canonical Bot Chat per bot** — one pinned durable thread per bot; `/new` reroutes to context compaction instead of a new thread; archiving retires it | threads + bot chat history (exists) |
| B3 | **Avatar system v2** — deterministic generated faces from the bot name (with randomize/lock), idle/working animation states, AI-generated portraits stored as attachment artifacts | group-avatar (exists) + artifacts |
| B4 | **Per-bot voice** — TTS settings carried by the bot profile, honored in bot chats and room playback | voice.ts + bot profile metadata |
| B5 | **Routines 2.0** — named `[bot:<name>] <routine>` listing, results delivered INTO the bot chat history, edit beside the chat | bot_routine + scheduled jobs |
| B6 | **CLI parity** — every Bot Mode surface reachable from `phoenix bot …` (chat/list/create/clone/routines/inbox/sections) | phoenix-cli ops |

## Tier 2 — Group intelligence (the turn engine)

| # | Feature | Seam |
|---|---------|------|
| B7 | **Group turn engine** — per-message: up to 3 serial rounds, N-message cap, bots reply only when they add value, @mention scoping, stop/hold directives | group runs (exists) + a cheap router model call (`auxiliary.group_router` pattern) |
| B8 | **Routing modes per room** — everyone / single lead / auto-assignment by a cheap router model | RoomMode + model router |
| B9 | **Escalation as a first-class token** — `@user` escalates with a "needs you" badge; silence tokens (`[SILENT]`, `NO_REPLY`) honored fleet-wide | mention handler + rooms |
| B10 | **In-room approvals** — tool approvals surface in the room with allow once/session/always/deny; failures land in an Activity summary with typed causes | approval flow + rooms |
| B11 | **Loop guard** — default 4-hop cap per bot-to-bot exchange, auto no-reply-needed on replies, typed failure codes, one safe retry for transient failures | message_agent + inbox |
| B12 | **History compression** — "compress member history" per room keeps long-lived rooms fast | memory consolidation |

## Tier 3 — The self-improving loop (Phoenix's decisive edge)

| # | Feature | Seam |
|---|---------|------|
| B13 | **Evolution pipeline** — periodic per-bot review: performance + recent runs + inbox → the bot drafts a **soul revision proposal** (what to change about itself and why) | evolve route + profile proposals (exist) |
| B14 | **Proposal review UI** — operator approves/edits/rejects revisions in Bot Ops; approval applies the soul revision with full attribution; rejected proposals train the next draft | profile proposals + review/rollback (exist) |
| B15 | **Skill acquisition** — repeated successful tool patterns become saved skills (name + steps), proposed like souls; the bot's capability scope grows with approval | skills + capability ledger |
| B16 | **Memory consolidation** — routine compaction of the bot's chat/inbox history into durable memory summaries the bot reads on wake | memory plugin per bot scope |
| B17 | **Performance-driven model routing** — the fleet health + per-bot performance feeds model-config suggestions (cheaper model when quality holds) | resolve_model + usage totals |
| B18 | **Self-improvement ledger** — every evolution event (proposal, approval, regression) is a workforce_event; a bot's "growth chart" renders its soul revision timeline | workforce_event (exists) |

## Tier 4 — Federated fleet (multi-machine, beyond Hermes)

| # | Feature | Seam |
|---|---------|------|
| B19 | **Remote bot creation** — "create on" another connected host; remote bots appear with device-qualified handles | supervisor + channels |
| B20 | **Cross-host DMs** — gateway-to-gateway bot messaging with idempotency keys and delivery deadlines | a2a plane + peer pattern |
| B21 | **Fleet-wide rooms** — rooms spanning hosts with per-member device badges and authority transfer (promote/demote with fencing) | group graph + supervisor |
| B22 | **Unified roster** — local + remote bots in one roster, last-known rows for unreachable hosts | B1 roster |

## Implementation status (this pass)

- ✅ **B13** `POST /api/bots/{id}/evolve` now drafts a REAL proposal from measured
  usage/events/inbox and persists it (the pipeline was stubbed before).
- ✅ **B14** `BotEvolutionPanel` in Bot Detail: propose, review (approve applies the
  soul as a journaled revision), reject, review notes.
- ✅ **B15/B17** the draft carries measured stats + suggested skills in its
  evidence; skill application rides the normal `PATCH /bots/{name}`.
- ✅ **B16/B18** consolidation rides the proposal draft (recent context woven into
  the soul); the ledger is the proposals + soul revision timeline in the panel.
- ✅ **B1** Roster 2.0: `/api/bots/roster` (latest message + unread per bot),
  BotGallery sections/hide/search/filter chips persisted locally.
- ✅ **B3** deterministic generated faces (`lib/bot-face.ts`) wired into Bot
  Detail and message avatars; uploaded portraits still win.
- ✅ **B8/B7 (message-level)** routing modes (`lead`/`everyone`/`auto`) via the
  room policy JSON + a 3-reply turn cap; ✅ **B9** silence tokens; ✅ **B11**
  loop guard (4-hop cap) in `message_agent`.
- ⏳ Deferred to the next batch: **B2/B5** (canonical-chat rerouting + routine
  result delivery — both need the run-engine hook), **B6** CLI parity,
  **B7's serial-round engine + B10 in-room approvals + B12 compression**,
  **B19–B22 federation**.

## Recommended build order

1. **B13–B18 (the self-improving loop)** — the decisive edge; the seams already exist and only need wiring + UI.
2. **B1, B2, B5** — daily-driver roster/chat polish.
3. **B7–B11** — the group turn engine (rooms that behave like a well-run meeting).
4. **B3/B4 polish, B6 CLI parity.**
5. **Tier 4 federation** once multi-host matters to you.

## Guardrails (unchanged)

- Every bot mutation stays owner-scoped, journaled (workforce_event), and
  behind the kill switch; self-improvement applies ONLY through reviewed
  proposals — a bot never rewrites its own soul without an operator decision
  unless the charter's autonomy tier says otherwise.
- No profile folders: the bot row + revisions + memory remain the one source
  of truth (arch gates G13–G15 continue to hold).
