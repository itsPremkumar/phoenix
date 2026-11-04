# Phoenix remaining gaps

This is the working inventory of what separates Phoenix from "every Alpha feature,
implemented in Rust". It exists because the route-count metric is finished and can
no longer tell anyone what to build.

## How this list was produced

- `node scripts/alpha_frontend_gap.mjs --json` and
  `node apps/frontend/scripts/phoenix-coverage.mjs --json` were run on 2026-10-30:
  **962/962** Alpha method+path shapes have a registered Phoenix route, and the
  shared frontend's **333** request paths split into 320 wired + 13 translated +
  **0 unresolved**.
- Everything below is therefore *behavior*, not routing. Each row names the file
  or route where the gap lives, and says whether it was verified by reading the
  source in this pass (`verified`) or is carried from
  [`ALPHA_BACKEND_PARITY.md`](ALPHA_BACKEND_PARITY.md) (`reported`).
- Nothing here was compiled or run. A row marked "source only" means exactly
  that.

---

## Tier 0 - a working endpoint that answers the wrong thing

These are defects, not missing features: the route exists, the UI calls it, and
the answer is wrong or the side effect never happens.

| # | Gap | Where | Status |
|---|---|---|---|
| 0.1 | Swarm detail answered `{data, members, tasks:<aggregate>}` instead of Alpha's plan document, so the board read no status/objective/tasks | `crates/hosts/phoenix-api/src/workforce.rs` `get_swarm` | **fixed** (2026-10-30) |
| 0.2 | `/metrics` had no `telemetry` and read SQLite directly | `routes/workforce.rs` `swarm_metrics` | **fixed** |
| 0.3 | `/events` returned `{data:[...]}` with `kind`/`seq`; `/events/stream` returned JSON instead of SSE | `workforce.rs` `swarm_events`, `routes/workforce.rs` | **fixed** |
| 0.4 | Queued channel replies were never delivered: `flush_outbox` had no caller | `routes/channels.rs` (webhook inbound) | **fixed** |
| 0.5 | Per-run `reasoning_effort` and `autonomous` were dropped by the relay and unrepresentable in Rust | `lib.rs` run handlers, `phoenix-agent`, `rules.ts` | **fixed** |
| 0.6 | Effort ladder advertised 7 levels while the model layer can send 4 | `lib.rs` `/api/models` | **fixed** |
| 0.7 | MCP server CRUD stores owner-scoped config but never applies it to the live registry, and startup does not hydrate it | `routes/parity/mcp_ext.rs`, `phoenix-tools` | open (`verified`) - needs a mutable catalog seam |
| 0.8 | Swarm `/leader`, `/incidents`, `/memory`, `/governor/status` read `state.store` without the owner-scoped repository, so they 404 on Surreal-only swarms and `/incidents` answered for any known swarm id | `routes/workforce.rs` | **fixed** (2026-10-30): all four prove ownership through the owner-scoped repository first; `/leader` and `/governor/status` now read it entirely, while `/incidents` and `/memory` still read the SQLite compatibility rows after the ownership check (storage migration item) |
| 0.9 | Per-run `is_plan_mode`, replay `checkpoint`/`metadata`, `preferred_subagent_*` and subagent ceilings are now refused by name but not implemented | `lib.rs` `requested_run_settings` | open (`verified`) |

## Tier 1 - a feature with no runtime (routes only)

| # | Gap | Where | Blocked by |
|---|---|---|---|
| 1.1 | No inbound poller for Telegram/Discord/Slack: a chat that cannot call a webhook never reaches the agent | `phoenix-channels` | 2.1 |
| 1.2 | No outbox drain loop outside the webhook reply path (retries never run for other producers) | `phoenix-channels::manager` | 2.1 |
| 1.3 | Swarm supervision is a manual tick or a scheduled job, never an in-process loop | `POST /api/swarms/{id}/step`, `/supervise` | none (design choice) |
| 1.4 | APEX executive is a scheduler-driven sweep, not a continuously running executive | `POST /api/apex/executive/sweep` | none (design choice) |
| 1.5 | Thread replay/regenerate has no checkpoint fork on the run path | `lib.rs`, `phoenix-checkpoint` | 3.6 |

## Tier 2 - storage and ownership prerequisites

A ported durable feature must write to the selected primary engine. These are the
places where the runtime still owns state Phoenix's primary store cannot see.

| # | Gap | Where | Consequence |
|---|---|---|---|
| 2.1 | Channel bindings and the delivery outbox are SQLite `Store` tables | `phoenix-channels::manager` | blocks 1.1/1.2; a SurrealDB installation keeps channel state outside its database |
| 2.2 | War rooms are installation-local (`owner_id = "local"`), with no per-user access control | `routes/war_rooms.rs` | multi-user installs share rooms |
| 2.3 | Direct `MemoryRepository` consumers outside the memory service still need the redactor/ownership audit | `phoenix-memory`, callers | credential-shaped text could reach a non-redacting path |
| 2.4 | Group/company ownership migration is partial (claims, scheduling, task transitions) | `routes/groups*.rs`, `companies.rs` | cross-owner operations possible via legacy paths |

## Tier 3 - deep behavioral ports

| # | Gap | Where | Note |
|---|---|---|---|
| 3.1 | Subagent batch: Alpha's hierarchical executor; claim-to-run crash window | `routes/subagent_batches.rs` | batch lifecycle is otherwise complete |
| 3.2 | Completion contracts: host dispatch execution, check integrations | `routes/parity/completion.rs` | state machine present |
| 3.3 | Peer network: claim/recovery, mDNS interop, card signing, legacy bearer conversion | `routes/parity/peer_*.rs` | transport present |
| 3.4 | Providers: OAuth-only auth, arbitrary protocols, free-gateway router, vault-ref resolution in runtime consumers | `routes/models.rs`, `routes/parity/surfaces.rs` | request-scoped execution works for API-key providers |
| 3.5 | Multimodal: wake word, local Whisper/RapidOCR/Tesseract fallback chains | `routes/multimodal_voice.rs` | push-to-talk and configured STT work |
| 3.6 | Checkpoint fork/restore on the run path (replay) | `phoenix-checkpoint`, `lib.rs` | prerequisite for 1.5 |
| 3.7 | Projects: meta-compiler compile, self-config infer/tune, RSI generation are state-only | `routes/parity/projects.rs` | durable records and history exist |
| 3.8 | Harness lab: Alpha's run/candidate/promotion lifecycle | `routes/parity/harness.rs` | experience library exists |
| 3.9 | Commands: native intent handlers, trusted approval/resume dispatch | `routes/commands.rs`, `command_handlers.rs` | catalog and prompt-backed execution work |
| 3.10 | Arena behavioral port | `routes/arena.rs`, `parity/arena_ext.rs` | durable run/config/profile paths exist |
| 3.11 | Per-run plan mode, subagent ceilings, preferred-subagent selectors | `lib.rs`, `phoenix-agent` | refused explicitly today |
| 3.12 | Gro/voice conversation surface, canvas, computer-use parity | not audited | `reported`, not verified in this pass |

---

## Suggested order

1. **Tier 0 open items** - they are defects on paths users already touch. 0.7 and
   0.8 are the two that can silently mislead today.
2. **2.1 -> 1.1 -> 1.2** - one vertical: channel bindings and outbox on SurrealDB,
   then the inbound loop and the delivery drain. This is the largest user-visible
   capability that is currently unreachable.
3. **1.5 with 3.6** - replay, because the composer already sends the fields.
4. **Tier 3 by operator value**: 3.11 (cheap, already stubbed with refusals),
   3.4, 3.1, 3.2.

Each slice is expected to land with: owner-scoped repository use, explicit
refusals instead of silent defaults, focused source tests, and a row updated in
[`ALPHA_BACKEND_PARITY.md`](ALPHA_BACKEND_PARITY.md). Verification commands stay
in [`ALPHA_PARITY_VERIFICATION.md`](ALPHA_PARITY_VERIFICATION.md).
