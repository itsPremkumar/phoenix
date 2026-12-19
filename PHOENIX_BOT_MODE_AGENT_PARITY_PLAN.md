# Phoenix bot mode - agent-parity advanced plan (2026-12-19)

Status: ACTIVE. Companion to `PHOENIX_BOT_MODE_ADVANCED_PLAN.md` (ownership contract and queue loop),
`PHOENIX_MASTER_ADVANCED_PLAN.md` (whole system), `PHOENIX_SWEEP_FINDINGS.md` (queue) and
`PHOENIX_LIVE_TEST_RESULTS.md` (ledger).

## 1. Purpose

Bot mode already owns its per-bot resources at the plugin layer (wave 1: memory scope, authored skills,
MCP grants, sandbox policy + tool enforcement, learning ledger, channel bindings, notification prefs,
bot-core honesty). This plan closes the gap to the best agent runtimes of 2026 by taking what they
actually prove, rejecting what conflicts with Phoenix's rules, and finishing the per-bot product:
host wiring, rooms, delegation, projects, the nine-tab UI, and the live isolation proof.

## 2. Research basis (what exists, what we take)

Sources: Goose (Block) docs/source discussions; OpenClaw architecture guides; Hermes Agent (Nous Research)
site and repo; the 2026 Rust-native agent framework survey (Rig, AutoAgents, OpenFANG, Anda, ADK-Rust).

| System | Pattern that works | What Phoenix takes | What Phoenix refuses |
|---|---|---|---|
| Goose | MCP-first extension bus; one tool interface for every extension; Rust core + thin clients | Everything a bot can do is an MCP-shaped tool behind one registry - already Phoenix's plugin model; keep grants per bot | Extension sprawl without per-agent permission boundaries (Goose has no bot-ownership layer) |
| OpenClaw | One Gateway as control plane; five layers Channel -> Account -> Agent -> Session -> Memory; N+M channel integration; multi-agent routing with isolated sessions; local-first config | The layered isolation model: bot = Agent, each bot has its own Session (canonical thread), Memory (scope), and channel Account bindings. Gateway stays the single REST/SSE surface | Config-as-one-JSON as the source of truth; Phoenix keeps SurrealDB + typed phoenix.toml |
| Hermes | Built-in learning loop; agent authors and refines its own skills; contained sub-agents (short-lived, isolated context + tools); scheduled jobs; channels | Self-authored skill workspace (done in wave 1), per-bot learning ledger (done), contained sub-agents with per-bot delegation policy, routines, channel identity | Unreviewed self-modification: every learning write stays a proposal until evaluated and promoted |
| Rust ecosystem 2026 | Tokio + JoinSet/CancellationToken for sub-agent lifecycle; actor model for multi-agent coordination; WASM isolation for untrusted tools | Structured cancellation for bot runs (existing), per-bot isolation enforced at the tool boundary (wave 1), no new unsafe/actor framework | New runtime frameworks: Phoenix's plugin host is the architecture |

## 3. Principles (non-negotiable, from AGENTS.md)

1. External SurrealDB only - never an embedded or in-memory store, in tests or runtime.
2. Plugin-only backend features: bot behavior lives in plugin crates; the host composes, routes, authorizes.
3. One source of truth per behavior; extend the canonical owner, never fork a parallel registry.
4. Every "per-bot" claim is proven by a NEGATIVE test: bot B must not see bot A's resource.
5. Honest states: absent is not-reported, failures stay failures, unrun is BLOCKED - never PASS.
6. No lint suppression, no weakened tests, no compiler bypass, no new unsafe.
7. One owner per file; Cargo serialized (`CARGO_TARGET_DIR=C:\phx-t`, `CARGO_INCREMENTAL=0`, `-j 1`);
   isolated DB tests only through `powershell/tests/Run-IsolatedDbTests.ps1`.

## 4. The per-bot contract, extended (target state)

| Resource | Key | Isolation proof | Wave-1 state |
|---|---|---|---|
| Profile, avatar, role | bot id | PATCH field -> reload -> list read | host rows pending (BOT-4) |
| Model + model-config | bot id | bad model/key refused with issues | host rows pending (BOT-6/7) |
| Provider key REFERENCE | bot id | A's ref never resolves for B | NOT STARTED (host routes 501) |
| Skills: selection + authored | bot id | A's authored skill absent for B | plugin layer gated |
| Memory scope | bot scope | codeword ALPHA: A knows, B does not, A recalls | fixed at HEAD; lead gate pending |
| MCP grants | bot id | server granted to A absent for B | plugin layer gated; composition wiring pending |
| Sandbox policy | bot id | B refused where A allowed | model + tool gates gated; registry wiring pending |
| Channel bindings | bot id | two bots, two channels, no cross-delivery | plugin gated; host V-10 gated; V-17 in flight |
| Learning ledger | bot id | A's proposal absent in B; rollback only A | plugin gated; route wiring pending |
| Delegation policy | bot id | A's children cap refuses B's overflow | NOT STARTED |
| Notification prefs | bot id | A muted does not mute B | contract+plugin gated; host route pending |
| Home project | bot + project | A's default project not used by B | NOT STARTED |
| Canonical thread | bot id | each bot's chat is its own | exists |
| Routines / inbox / DM | bot id | per-bot reads | exists (rows pending) |

## 5. Feature program (ordered by dependency)

### F1. Host wiring of the gated plugin capabilities (unblocks everything)
- Pass the per-bot MCP grant set into bot tool composition; pass `BotSandboxPolicies` into `ToolRegistry`
  (`with_bot_sandbox` exists now, no caller); mount the learning-ledger routes on the bot-keyed ledger;
  expose bot Memory-tab routes on the substrate reads; add the notification preferences route.
- Acceptance: a bot's tool list is filtered by its grants; a shell command outside its sandbox policy is
  refused through the real HTTP surface; A's learning rows never appear on B's route.
- Tests: cross-bot negative per route (L2 API read-back, L3 DB read-back).

### F2. Rooms & collaboration (plan 3.9)
- ACK rows are compact system notices, not messages; exactly one reply per mention under retry/reconnect;
  a paused bot takes no work and says so; room roster shows busy state and last reply; @role/@everyone preview.
- Paths: `phoenix-groupchat`, `phoenix-messages` (both free).
- Acceptance: mention -> one run, one reply; duplicate mention/reconnect -> still one; paused -> no run.

### F3. Delegation & swarms (plan 3.10)
- Per-bot delegation policy: can delegate, max children, budget; enforced at batch admission with a typed
  refusal; preset picker explains limits; a cancelled batch cannot be resurrected by retry.
- Paths: `phoenix-orchestrator` + batch repository (coordinate ownership).
- Acceptance: a bot cannot exceed its policy; cancelled stays cancelled.

### F4. Projects (plan 3.11)
- Optional home project per bot (default folder/instructions), explicit switching, no breakage of shared crews.
- Paths: `phoenix-projects` + bot record field (host wiring in F1's lane).

### F5. Identity & runtime (plan 3.1/3.2)
- Role picker with taxonomy hints, persona templates, identity card; per-bot provider key REFERENCE
  (never inline) with a provider picker; budget meter from usage totals.
- Paths: `company_workforce.rs`, `RuntimeConfigSection.tsx` (owned by other lanes right now - schedule).

### F6. The nine-tab bot UI (plan 4.1) - frontend
- Overview (identity card, runtime, AT A GLANCE tiles measured-or-not-reported, ownership card),
  Chats, Work, Organization, Access, Memory, Skills, Learning, Settings.
- Each tab a real tablist/tabpanel pair; each panel names its source; no dead controls; ConfirmDialog
  for destructive actions with pending state; counts equal rows or are marked as a cap.
- Paths: `frontend/src/components/bots/**`, `frontend/src/lib/bot-detail.ts`.
- Gates: `bun run typecheck` + the bots unit suites.

### F7. Gallery, chat header, workspace rail (plan 4.2-4.4)
- Honest health summary from rows; pinned bot + model in the header; @ palette separating "tag a bot"
  from "switch this chat's agent"; rail lists only that bot's threads/projects.

### F8. The isolation suite, live (the flagship proof)
- Two disjoint bots + a control; codeword `ALPHA-<epoch>`: A remembers -> B asked and must not know ->
  A recalls -> reload -> repeat for `bot`, `project:<id>` and `shared:<name>` scopes; repeat per resource
  (memory, skills, learning, MCP grants, sandbox).
- Runs at L1-L4 on the deployed binary; a row is PASS only with all layers agreeing.

### F9. Deploy and re-verify (M6)
- One authorized rebuild (`cargo build --locked -p phoenix-cli --bin phoenix -j 1`) + gateway restart, then
  re-run every gated row live and close the queue.

## 6. Parallel wave allocation

| Wave | Lanes | Paths (exclusive) |
|---|---|---|
| W1 (now) | U1 nine-tab UI; G1 rooms admission; D1 delegation policy | `frontend/src/components/bots/**` + `frontend/src/lib/bot-detail.ts`; `phoenix-groupchat` + `phoenix-messages`; `phoenix-orchestrator` |
| W2 | host wiring F1; home project F4 | company_workforce.rs + bot composition after W1 settles; `phoenix-projects` |
| W3 | identity/runtime F5; gallery/header/rail F7 | after the frontend lane and Host lanes release their files |
| W4 | isolation suite F8 (verifier, read-only) + deploy F9 (operator-authorized) | - |

Rules: one owner per file; a lane needing another's file stops and reports; Cargo serializes all Rust;
browser belongs to the lead; max 8 fixers.

## 7. Milestones

- AP0 plan filed + W1 lanes running (2026-12-19).
- AP1 host wiring F1 gated (the per-bot capabilities reachable through the API).
- AP2 rooms + delegation + projects gated.
- AP3 nine-tab UI green (typecheck + unit) with every panel honest.
- AP4 isolation suite live proof on the deployed binary.
- AP5 queue empty of bot-mode S1/S2; ledger updated with exact counts.

## 8. Risks

| Risk | Mitigation |
|---|---|
| Host files owned by other lanes | W1 avoids them; F1 runs after the shared tree settles |
| UI regressions | full frontend suite + verifier + live tabs |
| Isolation unproven | the codeword negative test gates every "per-bot" claim |
| Cargo saturation | serialize, `-j 1`, one command at a time |
| Stale running binary | one authorized rebuild+restart in F9 |
| Scope creep from other agents' features | the ownership contract table decides what a bot owns; anything else stays shared |
