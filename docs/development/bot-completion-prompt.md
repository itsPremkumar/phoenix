# Phoenix bot subsystem - full completion prompt

Hand this file to an implementation agent. It is self-contained: rules, scope,
phases, gates and acceptance criteria. Do not skip the baseline phase.

## Mission

Complete the Phoenix **bot subsystem** end to end in this repository so that a
forged bot is a first-class, autonomous team member: it has durable identity and
a canonical chat thread, it receives dispatched work from group rooms and
mentions, it executes turns through the managed runner, it answers back into the
same room, and every bot surface (profile, chats, work, organization, settings,
inbox, routines) reports real state without contradictions.

## Repository rules (non-negotiable)

- Read `AGENTS.md` first. Wire everything through the existing plugin host and
  SDK contracts; no feature logic in the host.
- Never suppress a compiler or Clippy diagnostic, never weaken a test, never add
  `unsafe` to work around an ordinary error, never replace a real integration
  test with a mock.
- This checkout is shared: other agents may have uncommitted edits. Preserve
  them. Never stage a file that contains someone else's changes.
- Rust gates run one at a time through the shared Cargo slot:
  `powershell -NoProfile -File "$env:TEMP\opencode\with-cargo-slot.ps1" "<cargo command> -j 1"`
  with `CARGO_TARGET_DIR=C:\phx-t`.
- DB-backed tests use the isolated external SurrealDB store
  (`powershell/tests/Run-IsolatedDbTests.ps1`), never the live store.
- Frontend gates: from `frontend/` run `bun run typecheck` and
  `node --test tests/unit/<file>.test.mjs`.
- Report exact commands, exit codes and test counts. A check you did not run is
  UNVERIFIED, never PASSED.

## Known baseline facts (from the current tree)

- Project crew membership round-trips correctly (`POST /api/projects/{id}/agents`
  -> `presence` count matches) after the SCHEMAFULL `sequence` fix.
- Group rooms resolve by display name and immutable `grp_...` id.
- A group-room @mention produces only a "SYSTEM ACK" row: no run is created.
  The ACK no longer consumes the real reply admission.
- Bots have **no canonical chat thread** ("Canonical thread id: not reported"),
  which is the likely root of the missing dispatch.
- The bot profile page renders 5 tabs with 0 console errors, but Settings
  renders ~8,778 lines at once and several stat/copy contradictions exist.

## Phase 0 - Baseline and inventory (no code changes)

1. Map the bot lifecycle in code: forge/create -> config -> thread -> dispatch ->
   run -> reply -> memory -> routines -> inbox -> profile UI. Name the owning
   crate and file for every step.
2. Enumerate every bot route in `qa/endpoint-manifest.json` and every bot view in
   `frontend/src/lib/workspace-view.ts` / `frontend/src/components/bots/**`.
3. Reproduce the current failures and record them: room mention creates no run;
   canonical thread missing; profile stat contradictions.
4. Write the reproduction list into your first progress message.

## Phase 1 - Bot identity and lifecycle

For every bot creation path (`POST /api/bots`, `/bot:create`, forge tool):

- Create, transactionally: the profile row, a **canonical chat thread**, an
  inbox, default model resolution, soul/description, toolsets, skills,
  capabilities, heartbeat state.
- The canonical thread id must be reported by `GET /api/bots/{name}` and shown
  in the profile Chats tab instead of "not reported".
- Idempotent: forging the same name twice returns a typed conflict, never a
  half-written bot.
- Typed validation errors (name charset, length, duplicate, unknown model).
- Deleting a bot retires its thread, inbox, routines and room memberships.

Acceptance: create a bot with the same prompt twice -> exactly one bot, one
canonical thread; delete -> no orphan rows (verify through the API after reload).

## Phase 2 - Dispatch and replies (the core gap)

Implement the room-turn dispatch contract, plugin-owned:

1. A mention in a mention-mode room enqueues a **durable** inbox item for each
   targeted bot (bot identity, room, message id, admission key from the real
   reply namespace - never the ACK's).
2. The managed runner executes one turn per item with the bot's identity, model,
   soul, toolsets and budget, and posts the answer back into the same room.
3. Exactly-once: a duplicate mention, a retried dispatch or a reconnect must not
   produce two replies. The ACK message stays as today.
4. Failure handling: provider failure -> the run records a typed failure and the
   room shows it; no silent stalls, no infinite retries.
5. Respect `max_concurrent_speakers`, room mode (`mention` vs others) and bot
   pause state.
6. Every dispatch decision is logged with the run id.

Acceptance: with 2 bots in a room, one mention produces 2 runs and 2 replies;
re-sending the same mention id produces 0 extra; a dead provider shows a typed
error in the room; the run list shows both runs with the bot attribution.

## Phase 3 - Bot runtime

- Model resolution: bot model, else default, else free router; record what ran.
- Budget and concurrency: enforce `budget`, `max_concurrency`; a capped run
  stops with a typed budget error.
- Pause/resume: a paused bot takes no work; its inbox holds.
- Heartbeat: `last_heartbeat_at` updates during a turn; stale heartbeat is
  reported honestly in the fleet view.
- Failure classes: map provider/storage/tool failures to the existing classes.

## Phase 4 - Bot surfaces (UI)

- **Back navigation** to the roster and a breadcrumb.
- **Honest stats**: no `0%` success when nothing ran (use unknown); no "0" with a
  different count underneath without labels; unread labelled plainly.
- **Header chips** grouped: status | role | department; verification explained.
- **Chats tab**: canonical thread id and its conversation.
- **Work tab**: routines, board tasks (assigned vs board totals labelled), projects.
- **Organization tab**: employment, position, group rooms; readable labels.
- **Settings tab**: progressive disclosure - every panel reachable, unconfigured
  sections collapsed to one honest line, and the tab text well under 30k chars
  when nothing is configured. Internal jargon removed ("The Gateway reported no
  stored sections...").
- No bot page may ever contradict another: the profile, the API and the DB row
  must agree on name, role, department, state, model and thread.

## Phase 5 - Collaboration surfaces

- Project crew add/remove round-trips; the project room exists at >= 2 crew.
- Room members add/remove and the member count agree with the rows.
- A bot's workspace rail lists only its own projects and conversations.
- Two tabs see room messages, board changes and crew changes in real time.

## Phase 6 - Verification

Run and report, in this order:

1. `cargo check -p <each touched crate> -j 1` (slot)
2. `cargo test -p <each touched crate> --lib -j 1` (slot) - assert counts, not "0 failures" from a filter that matched nothing
3. Isolated-DB integration tests for every repository you touched
4. Frontend `bun run typecheck` and the related unit test files
5. Live browser matrix: forge a bot, chat with it, add it to a project, create the room, mention it, read the reply, move a board card, edit a bot setting, reload every step and confirm persistence
6. Log check: zero new ERROR lines in `.phoenix/logs/serve-*.err.log` during the matrix

## Deliverables

- Commits, each gated, staged only for your own files.
- A short handoff: what changed, exact gate commands and counts, what remains
  unverified, and the next action.

## Severity / exit criteria

- S1 blocks a surface -> fix before continuing that surface.
- S2 wrong data/behavior -> fix in the loop.
- S3 cosmetic -> fix after the surface is green.
- A surface is green only when every S1/S2 is closed, every FAIL was re-run and
  passed, and UI + API + DB + logs agree on the happy path.

## Non-goals

- No new model providers, no policy changes (shell stays disabled unless the
  operator changes `phoenix.toml`), no embedded database, no redesign of the UI.
