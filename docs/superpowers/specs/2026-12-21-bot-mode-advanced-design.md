# Phoenix bot mode - advanced flagship design

- Date: 2026-12-21
- Status: draft for approval
- Scope: bot mode across backend, frontend, SurrealDB persistence, permissions, realtime and closed-loop verification
- Benchmarks: Hermes Agent (Nous Research) and OpenClaw feature inventories, researched 2026-12-21

## 1. Intent and why

Bot mode is Phoenix's flagship feature. The operator wants it to be the most
advanced agent bot mode available - more complete than Hermes Agent and
OpenClaw - fully automated for safe work, gated for risky work, connected end
to end through frontend, backend and the external SurrealDB store, live in
real time, and continuously verified by a closed loop that hunts, fixes and
re-tests its own defects.

The comparison with Hermes and OpenClaw shows the concept is not what is
missing. Phoenix already has a per-bot contract (identity, model config,
skills, memory scopes, MCP grants in code, sandbox policy types, learning
ledger, routines, rooms, DM inbox, subagents, swarms, projects, screen
takeover skeleton) and a nine-tab bot hub. What is missing is:

1. **Truth and wiring** - many surfaces are placeholders or stored-but-unread:
   `approval_mode`/guardrails have no Rust reader, the per-bot sandbox registry
   has no production caller, capability scopes are unmeasured, several routes
   return success without doing the work, bot learning is process-local, bot UI
   polls every 10 s instead of subscribing, and bot routines never fire.
2. **A real permission engine** - both benchmarks enforce a layered policy
   (modes, deny floor, per-tool rules, approval routing, operand binding,
   sandbox backends, role scopes). Phoenix has the records but not the engine.
3. **Agent depth** - skill versioning and registries, active memory recall,
   memory provenance and forgetting, nested delegation with worktree
   isolation, cron pipelines, hooks and event triggers.
4. **Surfaces** - bot realtime, channel bindings and routing, live screen
   stream, voice wiring, plugin/logs panels.

Two decisions were made by the operator before this design:

- **Autonomy boundary:** automate safe, reversible work; gate risky,
  irreversible or externally costly actions behind a configurable per-bot
  policy.
- **Build direction:** foundation first, then parity waves - make existing bot
  features true and proved before adding the benchmark features.

## 2. Goals

- G1: Every bot resource is owned, scoped and enforced on the backend, with a
  negative isolation test proving bot B cannot reach bot A's data.
- G2: One bot API authority, one per-bot policy resolver, one scheduler for
  routines, one realtime bot event stream, one persistent learning ledger.
- G3: A permission engine that implements the operator's boundary: safe work
  runs automatically; risky work is gated by an enforced policy with an
  auditable approval record.
- G4: The bot hub has no placeholder controls: every panel reads real data,
  every action does what it says, every absence says "not reported".
- G5: Bot-mode parity-or-better with Hermes and OpenClaw in agent depth
  (skills, memory, delegation, automation) and bot-facing surfaces (channels,
  realtime, screen, voice), with platform-only parity explicitly parked.
- G6: A closed loop: one queue, one state machine, independent verification,
  live re-verification on an authorized rebuild, and no open S1/S2 bot rows at
  exit.

## 3. Non-goals

- Mobile/desktop device-node mesh (iOS, Android, watch), PSTN telephony,
  encrypted multi-machine tunnels, and dozens of channel adapters. These are
  platform-level products, not bot-mode features; they are parked (see 12).
- Public marketplace hosting for skills/plugins (install-from-source can be
  in scope if an existing installer supports it).
- Redesigning the whole application or replacing the agent core loop.
- Any embedded database engine, ever.

## 4. Anti-goals

The project has failed even if it technically ships when:

- A bot resource is claimed per-bot but shares data with another bot.
- A permission is stored but not enforced, or enforced only in the UI.
- A panel shows an invented value, or a failure rendered as empty.
- A route returns success without performing its action.
- A test passes because it was weakened, skipped or replaced by a mock of the
  real external service.
- The only proof is source reading; no gate, no isolated store run, no live
  re-verification.

## 5. Constraints (repository rules)

- External SurrealDB is the only durable store. No embedded storage features,
  no `mem://` or local-file endpoints, ever.
- Plugin-only backend feature architecture: bot behavior lives in plugin
  crates behind the plugin host and SDK contracts; the host composes,
  configures, authorizes and routes. Extend the canonical SDK/host contract
  before adding a parallel mechanism.
- Strict Rust gates: workspace `cargo check --all-targets`, Clippy
  `-D warnings`, rustdoc `-D warnings`, CLI `--no-default-features`. No
  `#[allow]`/`#[expect]`, no `unsafe`, no weakened tests. `CARGO_TARGET_DIR`
  short and space-free (`C:\phx-t`), `-j 1`, one Cargo command at a time.
- DB-backed tests run only through `powershell/tests/Run-IsolatedDbTests.ps1`
  against the isolated store (`127.0.0.1:18000`); never the live store.
- The checkout is shared with other lanes: preserve uncommitted work, one
  owner per file, no commits or pushes without explicit authorization, and
  implementation in a clean worktree at HEAD.
- `phoenix.toml`, `.env` and `operator.toml` are operator-owned: propose
  patches, never edit.
- Destructive or externally visible actions (rebuild + restart the installed
  service) happen only with explicit authorization.

## 6. Where we are (evidence baseline)

From the four recon reports of 2026-12-21 on HEAD `a540789e`:

- **Backend** (`crates/plugins/work/phoenix-bot`, host `/api/bots`):
  profile/lifecycle/model-config/skills/memory/routines/inbox/chat/learning/
  roster/kill-switch are routed and mostly stored. Two parallel bot HTTP
  surfaces exist (host and plugin), ownership scoping is inconsistent, the
  plugin router has no principal extractor, and `clone-engine`, `route-task`,
  `record-task`, `workflow`, `handoff`, `soul/backfill`, `generate-org` return
  success-shaped JSON without the claimed effect. Learning lives in a
  process-local `Mutex<HubState>`.
- **Frontend**: all nine tabs exist and are wired for many APIs, but sandbox
  policy, channel bindings and learning ledger rows are hardcoded `null`,
  swarm membership is never read, the plugins catalog is hardcoded empty, the
  logs viewer has no route, the screen panel shows only a URL string, and
  there is no bot realtime subscription - only a 10 s org-event poll.
- **Infrastructure**: `ApprovalStore` + `/api/approvals` + approval UI exist;
  `approval_mode`/guardrails are stored but unread; `BotSandboxPolicies`
  exists but has no production caller; `CapabilityScope` is unmeasured;
  per-bot delegation policy is not started; RBAC covers human principals, not
  bots; bot routines and the scheduler are separate stores with no trigger
  loop; there is no bot-scoped SSE; the kill switch is fleet-global at
  admission only; budget is per run.
- **Docs**: 22 BOT findings with none closed, five S2; memory isolation
  unproven live; three competing milestone schemes; the running gateway is an
  older binary, so live claims need one authorized rebuild first.
- **Isolation suite**: memory scopes and authored skills are already proven
  against the isolated external store by `bot_isolation_suite.rs`; sandbox,
  MCP grant, channel and learning isolation have no live suite yet.

## 7. Benchmark summary (what Hermes and OpenClaw have)

Hermes Agent: agents as fully isolated homes; one permanent Bot Chat; group
chats of 2-6 agents with held members; agent-to-agent DMs including across
machines; closed self-improvement loop (post-turn memory/skill review); `/learn`
from arbitrary sources; multi-registry Skills Hub; memory-provider plugins;
nested delegation with git-worktree isolation; persistent code-execution
kernel; cron pipeline engine (`context_from`, continuity, script-only,
`wakeAgent`, webhooks); four hook systems; checkpoints and rollback; per-agent
Screen with takeover; wake word and live voice engines; smart/manual/off
approvals with a hardline blocklist, deny globs and per-tool policy.

OpenClaw: one Gateway with ~33 channels and bindings-based multi-agent
routing; device node mesh; operator scopes and named roles; session permission
modes (read-only/guarded/workspace/full) with an LLM auto-reviewer;
operand-bound exec approvals; five sandbox backends plus a gated elevated
escape hatch; Code Mode; Skill Workshop with versions and undo; layered memory
with Active Memory and Memory Wiki; subagents plus ACP harnesses; Lobster
workflow DSL; full voice stack; identity and encrypted remote access; session
dashboards.

The gap matrix with Phoenix status is in section 13.

## 8. Approaches considered

**A. Foundation first, then parity waves (chosen).** Wave 1 makes existing bot
features true and proved; Wave 2 builds the permission engine; Wave 3 adds
agent depth; Wave 4 covers surfaces. Every new feature lands on a base with
negative isolation proofs, so "advanced" is verifiable instead of claimed.
Cost: the visible benchmark features arrive later.

**B. Parity first.** Build the marquee features now and fix wiring later.
Rejected because new features would inherit unenforced permissions and
unproven isolation; the bugs compound and every new surface would need
re-verification anyway.

**C. Maximal all-at-once.** Everything, including platform-level items, in
parallel lanes immediately. Rejected because mobile nodes, telephony and
channel breadth need hardware and accounts that do not exist here, and would
starve the flagship bot-mode work. Those items are parked, not deleted.

## 9. The design

Six waves. Each wave is independently reviewable and keeps the isolation
suite green. A wave may be split into parallel lanes, but never merged
unverified.

### Wave 0 - Baseline, queue reconciliation, harness

- Reconcile the three milestone schemes and the scattered queue into one
  authoritative bot queue file with one state machine
  (`open -> claimed -> fixing -> gated -> verifying -> closed`, two failed
  attempts -> escalate). Historical IDs are preserved; docs that contradict
  are marked superseded, not deleted.
- Re-run the current gates and record the exact commands, exit codes and
  counts. Confirm the running gateway revision before any live claim.
- Freeze the bot test matrix: for every resource, positive and negative
  isolation cases, realtime case, persistence case, error path.

### Wave 1 - Bot contract truth

- **One bot API authority:** `phoenix.bot.core` becomes the bot resource
  authority. Host `/api/bots` handlers delegate to the plugin service; the
  frontend migrates to the plugin surface; duplicate handlers are removed
  only after the migration is verified. No parallel registry.
- **Ownership scoping:** every bot route resolves a `Principal` and scopes
  reads/writes. The plugin router gains the principal extractor. Mutations
  record the real principal, never a literal `"operator"`. Cross-principal
  negative test required.
- **No fake success:** every route either performs and persists its action or
  returns a typed refusal. `clone-engine`, `route-task`, `record-task`,
  `workflow`, `handoff`, `soul/backfill`, `generate-org` are implemented or
  removed.
- **Honest UI:** wire sandbox policy, channel bindings, learning ledger,
  swarm membership, plugins catalog and logs to real routes, or state "not
  reported"; delete dead code (`ActiveBotPicker`); replace swallowed errors
  with typed surfaced errors; remove unchecked casts.
- **Learning persistence:** move the learning hub state to SurrealDB
  repositories through the plugin boundary; proposals, revisions and timeline
  survive restart and stay isolated per bot.
- Acceptance: the nine-tab hub reads only real data; restart keeps the
  learning ledger; a second principal sees nothing of the first; every
  previously fake route is either real or gone.

### Wave 2 - Enforcement and the permission engine

- **One policy resolver:** compose operator defaults, bot settings
  (`approval_mode`, guardrails, capabilities, MCP grants, sandbox policy,
  delegation policy, budget) and an allowed per-turn override into an
  effective policy. Persist the resolved policy (with revisions) on each run
  and expose it read-only in the UI.
- **Enforcement at the tool boundary:** sandbox `authorize` on every tool call
  through the production `BotSandboxPolicies` registry; capability ceiling
  filters discovery and dispatch; MCP grants filter bound tools; refusals are
  typed errors with the reason.
- **Approval engine:** read the bot's `approval_mode` (`smart|manual|off`);
  implement a non-overridable hardline deny floor, user deny globs, per-tool
  allow/ask/deny, headless deny defaults for cron/webhook/unattended turns,
  approver routing, approval expiry and operand binding (exact command, cwd,
  environment hash, content-hashed file operands). `smart` uses the configured
  aux model through the model router - never a hardcoded provider.
- **Budget and stop:** per-bot daily spend cap enforced across chat, routine
  and room turns; kill switch per bot and mid-run cancellation hook; pause is
  honored by rooms, routines and subagents.
- **Bot roles:** bot actions carry the bot's own principal/scope so RBAC is
  not bypassed by acting "as the operator".
- Acceptance: a shell command outside the policy is refused with a typed
  error; the effective policy equals the saved one; an approval is valid only
  for the exact operation; a paused bot starts no work; the daily cap stops a
  runaway loop.

### Wave 3 - Agent depth

- **Skills:** versioned authored skills with history/undo, dependency gating
  (`requires` binaries/env/config), write-approval staging through the
  learning ledger, and install-from-source if an existing installer supports
  it. No speculative registry abstraction.
- **Memory:** provenance classes and forgetting, active recall sub-agent for
  hard past-referencing questions, pre-compaction memory flush, and
  memory/skill write approvals. External memory-provider slots only when a
  real provider is implemented.
- **Delegation:** per-bot delegation policy (can delegate, max children,
  max depth, budget) enforced at spawn; child tool set = parent grants minus
  the delegation ceiling; worktree isolation per child where the existing git
  worktree support allows it; cascade stop.
- **Automation:** bot routines become real scheduled jobs (one trigger
  authority), with idempotency keys, delivery to bot chat/inbox/channel,
  pause/resume, and exactly-once behavior under retry. Add `context_from`
  chaining, continuity, script-only jobs and webhook/event triggers where the
  scheduler supports them without a second authority.

### Wave 4 - Surfaces and realtime

- **Bot realtime:** one bot event stream (per bot and fleet) fed by the
  existing live hub; the frontend subscribes with reconnect and falls back to
  polling; pause/kill-switch changes push. Realtime assertion in the suite.
- **Channels:** per-bot channel bindings persisted and routed (a bot answers as
  itself on its bound channels); bind/unbind and delivery state in the UI.
  Channel adapter breadth is parked.
- **Screen:** live screen stream in the bot panel when a stream endpoint
  exists; otherwise the panel states exactly what is unavailable instead of
  promising a stream. Takeover/handback state recorded with timestamp and
  holder.
- **Voice:** wire the existing voice settings to the real TTS/STT routes that
  exist; anything without a route is marked not available. Full live voice
  stack is parked.
- **Observability:** bot logs route, activity timeline (profile, routines,
  skills, permissions changes with actor and time), and a bot security audit
  view.

### Wave 5 - Closed loop and exit

- Extend `bot_isolation_suite` to every owned resource: memory (all scope
  variants), skills, learning, MCP grants, sandbox policy, channel bindings,
  routines, delegation. Positive and negative directions, against the isolated
  store.
- Add realtime, persistence-after-restart and error-path cases to the bot
  matrix.
- One authorized rebuild + restart of the installed service, then live
  re-verification of every original FAIL (L1-L4), and one full product journey
  through the normal client. If the operator does not authorize the rebuild
  in this program, the exit is code-complete with live verification recorded
  as pending - no live claim is made.
- Exit when: no open S1/S2 bot rows; every FAIL re-run and passed; isolation
  suite green for every resource; no untested bot tab; all gates green; the
  live ledger updated with exact counts.

## 10. Key design decisions

- **D1 - One authority per concern.** Bot resources: `phoenix.bot.core`.
  Triggers: the canonical scheduler. Learning: one persistent ledger.
  Realtime: one bot event stream. Policy: one resolver. No parallel
  registries.
- **D2 - Enforce at the boundary, not the UI.** Every permission is checked
  where the tool or storage operation happens; the UI only displays and
  requests.
- **D3 - Resolved policy is data.** The effective policy for a run is
  persisted with revision IDs so a later review can answer "what was allowed
  and why".
- **D4 - Negative tests gate every "per-bot" claim.** A positive test alone
  never closes an isolation row.
- **D5 - Honest surfaces.** Measured or "not reported"; failures stay
  failures. No invented values, no dead controls.
- **D6 - Reuse before building.** Existing approval store, hooks, sandbox
  types, scheduler, live hub and model router are extended, not duplicated.
- **D7 - Park platform projects explicitly.** Device nodes, telephony,
  channel breadth, tunnels and marketplace hosting are listed in section 12
  and can be picked up later as separate projects.
- **D8 - Shared-checkout discipline.** Implementation in a clean worktree at
  HEAD; exclusive write paths per lane; Cargo serialized; the isolated store
  reserved for one coordinated run at a time; no commits or pushes without
  authorization.
- **D9 - Precedence is narrowing-only.** The operator ceiling is the outer
  bound; bot settings and an allowed per-turn override can only narrow it,
  never widen it. An absent layer inherits the operator default; unknown
  values fail closed.
- **D10 - Hardline floor is always on.** A fixed, reviewed deny floor in code
  plus operator deny globs applies in every approval mode, including `off`.
  The `off` UI copy changes to say exactly that.
- **D11 - Bot identity stays owner-scoped.** A bot remains a row owned by a
  human principal; each run records the bot actor. No new principal kind is
  introduced in this program unless Wave 2 proves it necessary.
- **D12 - Daily spend cap.** Reuse the bot budget record with a daily
  dimension, enforced at turn admission across chat, rooms, routines and
  subagents. Reaching it refuses new turns and pauses routines; it never
  kills a running turn.
- **D13 - Exit bar.** The authoritative queue is the one reconciled in
  Wave 1. A bot row is any row whose surface is bot mode (BOT-*, BI-*, and
  bot-tagged rows of other prefixes). Exit requires no open S1/S2, and every
  S3 closed or explicitly deferred by the operator.
- **D14 - Committed scope.** Waves 1-5 are this program. Wave 6 rows are
  separate platform projects (section 13.1) and never block bot mode.

## 11. Execution model

- Work in a clean worktree at HEAD (never touching other lanes' uncommitted
  files). No commit without explicit authorization.
- Parallel lanes with exclusive write paths, each with a case ID, base
  revision, acceptance checks and a handoff. One integrator owns shared
  contracts, migrations and lockfiles. Max 8 concurrent fixers.
- One Cargo command at a time (`-j 1`, `CARGO_TARGET_DIR=C:\phx-t`). The
  isolated SurrealDB store is reserved for one coordinated run at a time.
- Every lane's result is reviewed as a diff and its affected consumers are
  re-run on the integrated revision before it counts.
- The lead (this session) owns browser/live verification and the final
  isolation run.

## 12. Parked (explicitly out of scope now)

Device-node mesh (iOS/Android/watch/desktop nodes, camera, SMS, contacts,
location), PSTN/Twilio telephony, additional channel adapters beyond the
existing ones, encrypted multi-machine identity/tunnels, public marketplace
hosting, mobile apps, and OpenClaw/Hermes-style full platform parity outside
bot mode. Each can become its own project later.

## 13. Gap matrix (annex, status at HEAD a540789e)

Legend: EXISTS = present and wired; PARTIAL = present but not wired, not
enforced or placeholder; MISSING = absent; UNVERIFIED = recon did not reach it.

| Area | Gap | Phoenix | Source |
|---|---|---|---|
| Identity | Bot bundle export/import; clone variants (config/skills/memory, never channels); provenance for bot-created bots | MISSING/PARTIAL | backend recon; Hermes profiles; OpenClaw multi-agent |
| Chat | Bot-scoped SSE; cross-machine peer DMs; forever-chat semantics; session modes; steering/queue modes; multi-user session roles | MISSING/UNVERIFIED | infra recon; Hermes bot-mode; OpenClaw sessions |
| Memory | Provider slot; active recall; provenance/forgetting; wiki; write approvals; pre-compaction flush; standing intents | MISSING | Hermes memory; OpenClaw memory |
| Skills | Registry install/update/publish; version history/undo; dependency gating; write approval; skill diet | PARTIAL/MISSING | Hermes skills; OpenClaw Skill Workshop |
| Tools/MCP | Bot-scoped MCP grant route/UI; MCP OAuth/elicitation; MCP server mode; tool search | PARTIAL/UNVERIFIED | backend recon; Hermes MCP; OpenClaw tool search |
| Delegation | Per-bot delegation policy; nesting depth; worktree isolation; ACP harnesses | PARTIAL/MISSING | infra recon; Hermes delegation; OpenClaw subagents |
| Automation | Routine trigger loop; cron pipelines; checkpoints/rollback; standing orders; event triggers | PARTIAL/MISSING | infra recon; Hermes cron; OpenClaw automations |
| Channels | Per-bot binding persistence/routing; channel breadth | PARTIAL/PARKED | backend recon; both inventories |
| Permissions | Enforce `approval_mode`; sandbox caller; capability measurement; deny floor; per-tool policy; smart reviewer; operand binding; bot roles; mid-run cancel; daily spend | PARTIAL | infra recon; Hermes security; OpenClaw scopes |
| UI | Sandbox/channel/learning rows; swarm membership; plugins catalog; logs route; screen stream; realtime; dead code; swallowed errors | PARTIAL | frontend recon |
| Voice/media | Voice settings wiring; wake word; live voice; media generation/understanding | UNVERIFIED/PARKED | both inventories |
| Platform | Device nodes; telephony; tunnels; marketplace | PARKED | both inventories |
| Quality | MCP/sandbox/channel/learning isolation; realtime test; live re-verify; single queue | MISSING/PARTIAL | docs digest; infra recon |

### 13.1 Disposition of every matrix row

Nothing is dropped. Every row is either scheduled in Waves 1-5 or listed under
Wave 6 as a separate platform project. This table is the answer to "will all
of it be implemented": all bot-mode-level rows are scheduled; the
platform-level rows are Wave 6, each its own project, and none blocks bot
mode.

| Wave | Rows it completes |
|---|---|
| W1 - contract truth | One bot API authority; principal ownership scoping; clone-engine real; fake-success verbs implemented or removed; persistent learning ledger; honest hub rows (sandbox/channel/learning/swarm/plugins/logs); frontend dead code, swallowed errors, unchecked casts; bot logs route. |
| W2 - enforcement + permission engine | Per-bot sandbox caller; capability measurement; bot MCP grant route/UI; approval modes read and enforced; hardline deny floor; deny globs; per-tool allow/ask/deny; headless deny defaults; approver routing; operand-bound approvals; approval surfaces and expiry; session permission modes (read-only/guarded/workspace/full); exec modes (deny/allowlist/ask/auto/full); memory and skill write approvals; bot roles/scopes; provenance approval for bot-created bots; mid-run kill; per-bot daily spend cap; elevated policy. |
| W3 - agent depth | Bot bundle export/import (extend the existing template export/import); clone credential/channel semantics; duplicate-name 409 and name reuse after delete; forever-chat and session modes; steering/queue modes; memory provider slot; active recall; memory provenance/forgetting; Memory Wiki; standing intents; pre-compaction flush; skill registry install; skill versions/undo/diet; dependency gating/allowlists/stacking/locking; `/learn`; MCP OAuth/elicitation/mTLS/tool costs; MCP server mode; tool search; per-bot delegation policy; nested spawn depth/announce chain; worktree isolation; routine trigger loop; cron pipelines; checkpoints/rollback; standing orders. |
| W4 - surfaces + realtime | Bot SSE; per-bot channel bindings/routing; live screen stream; voice settings wiring; activity timeline; security audit view; plugins catalog route. |
| W5 - closed loop + exit | MCP/sandbox/channel/learning/routine/delegation isolation suite; realtime assertion; restart persistence; live re-verify L1-L4 on an authorized rebuild; one queue authority; exit criteria. |
| W6 - platform parity (separate projects, parked) | Cross-machine peer DMs; multi-user session roles/presence; ACP harnesses; Lobster-style workflow DSL; channel breadth; full voice stack; media generation/understanding; device nodes (mobile/watch/desktop); dashboards/canvas widgets; multi-machine identity and encrypted tunnels; marketplace hosting; mobile apps. |

### 13.2 Verified corrections (2026-12-21, code recon)

These override the status guesses in the area matrix above. Nothing here
changes a wave assignment, only whether a row is build-new or wire-existing.

Already present (do not rebuild): MCP server mode (`phoenix mcp serve`);
general tool search; nested spawn depth (`Lineage.depth`,
`max_lineage_depth` default 3); git-worktree isolation for delegated
children; active-recall retriever pattern (`RetrievalMemory`); memory
provenance and forgetting; cron `context_from` chaining; workflow DSL with
approval gates (`GateSpec`/`HumanApprove`); heartbeat; steering, follow-up
and interrupt queue commands; per-server MCP tool filters and MCP tool
cost/spend limits; per-bot skill allowlists and versioned skill writes with
stale-version checks; Code Mode hidden tool catalogue; ACP server plus
Claude/Codex/OpenCode harnesses; TTS, STT, streaming voice WebSocket, live
voice provider contract; peer gateways (operator-level); bot screen frame
stream backend.

Partial (wire or extend): bot voice settings are stored but never read at
runtime; screen stream has no frontend consumer; orchestrator exists but no
explicit leaf role; per-spawn model override exists but no child model map;
session reset is only `/new`; `collect` queue mode absent; standing orders
are only operator mandates; skills have versioned writes but no history or
undo; dependency gating covers tools only; memory provider slot exists
without a config selector; pre-compaction hook exists without a flush;
ACP lacks Gemini/Cursor harnesses; multi-user is RBAC plus presence without
per-session roles.

Confirmed missing: MCP OAuth, sampling, elicitation and mTLS; announce
chain; incognito sessions; per-session participant roles; `wakeAgent`
pre-check and scheduler event triggers (host webhooks exist separately);
memory wiki; skill registry install, binary/env gating, locking and undo;
Code Mode persistent kernel; checkpoints and file rollback; video/music
generation; device nodes and device commands; canvas/dashboard widgets for
agents; VNC; Tailscale-style networking and encrypted tunnels.

## 14. What's left to the builder

- Exact crate/module placement for the policy resolver and the bot event
  stream within the existing plugin boundaries.
- The route-by-route migration list from host `/api/bots` to
  `phoenix.bot.core`, and which host routes remain as aliases.
- Which scheduler mechanism (scheduled jobs vs automation service) becomes
  the routines authority, and the routine-to-job projection schema.
- The exact approval key/operand binding implementation against the existing
  `ApprovalKey`.
- Migration files and repository methods for learning persistence, skill
  versions, memory provenance and channel bindings.
- The UI component breakdown per tab and the frontend test list.
- Exact gate commands, test filters and counts per wave, and the isolated
  store reservation schedule.
- The live re-verification runbook for the one authorized rebuild + restart.
