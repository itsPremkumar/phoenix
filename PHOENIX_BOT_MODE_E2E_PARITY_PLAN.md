# Phoenix bot mode - end-to-end parity plan (2026-12-19)

Status: ACTIVE. Closes the three gaps named in the Hermes comparison: (1) shipped and live-verified,
(2) contained sub-agents wired end to end, (3) self-improvement wired end to end.
Companions: `PHOENIX_BOT_MODE_AGENT_PARITY_PLAN.md` (feature wave), `PHOENIX_BOT_MODE_ADVANCED_PLAN.md`
(ownership contract), `PHOENIX_SWEEP_FINDINGS.md` (queue), `PHOENIX_LIVE_TEST_RESULTS.md` (ledger).

## 1. The three gaps, with evidence

| Gap | Hermes has | Phoenix status | What closes it |
|---|---|---|---|
| G-A Shipped and running | its learning loop, skill refinement, jobs and channels are deployed behavior | every fix is gated in the tree, but the running gateway is an older binary; live behavior unverified | section 3: one authorized rebuild+restart, then the live matrix and the isolation suite; queue closed only on live evidence |
| G-B Contained sub-agents | children are short-lived workers with an isolated context and tool set | `DelegationPolicy` + `BatchAdmission` exist and are gated, but the durable batch create route never calls admission; children inherit the parent tool surface | section 4: wire admission into the route, derive the child's tool set from the bot's own grants/policy, prove isolation |
| G-C Self-improvement end to end | extracts a successful pattern, generalizes it into a skill, tests variations, stores it, refines it on outcomes | `BotLearningLedger` (propose/evaluate/promote/rollback) is gated, but the routes only partly write it; a discarded evaluation write was LOG-5; the UI timeline has no real data | section 5: one route per state transition over the bot-keyed ledger, evaluate persists, promote refuses un-evaluated, rollback scoped, UI timeline fed |

## 2. Research basis (what to copy, what to keep)

- Hermes' loop (public descriptions): extract the pattern from a successful task -> generalize -> test
  against variations -> store as a skill -> refine on later outcomes (reinforce when it works, revise when
  it fails). Phoenix keeps the review boundary: a learned skill is a PROPOSAL until evaluated and promoted.
- Sub-agent isolation (Claude Agent SDK / ADK pattern, 2026): a child gets its own context window and its
  own tool set - "the isolation boundary: a subagent cannot read or pollute the parent context, and its
  narrower tool list limits blast radius". Phoenix: child context starts from the delegation message; the
  child tool set = the bot's granted tools minus the bot's delegation ceiling.
- Rust 2026: structured concurrency (JoinSet/CancellationToken) for child lifecycle; no new frameworks.

## 3. G-A: deploy and live verify (M6)

Precondition: the operator authorizes one rebuild+restart window. `crates/hosts/phoenix-cli` is currently
owned by another lane - this wave starts only when it is released.

Steps (each recorded with command + exit code in the ledger):
1. **Preflight**: queue read; `git status`; running PID and binary path; `/api/health`; external store `ws://127.0.0.1:8000` reachable; isolated test store available.
2. **Stable tree gate**: the full Rust gate set on the revision to ship (`cargo check`, `cargo rustc -D warnings`, `cargo clippy -D warnings`, `cargo doc -D warnings`, one command at a time, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`).
3. **Rebuild**: `cargo build --locked -p phoenix-cli --bin phoenix -j 1`.
4. **Restart** the gateway on the new binary (owned, supervised), capture startup logs: zero ERROR, migrations applied.
5. **Live matrix**: every queue row in state `gated` re-run through the normal client (browser/API), original scenario + a changed variant, layers L1-L4 (L6 for realtime rows). A row is closed only when the layers agree.
6. **Isolation suite live** (section 6): the codeword protocol for every owned resource at every scope variant.
7. **Close the queue**: `gated -> closed` per row with the live evidence; any mismatch -> `regressed`.
8. **Rollback**: keep the previous binary; if a live case regresses, restore it and mark `regressed` with both revisions.

Exit criterion: no bot-mode S1/S2 row is `open`/`fixing`/`gated` without a live re-check, and the isolation suite passes for bot, `project:<id>` and `shared:<name>`.

## 4. G-B: contained sub-agents, wired end to end

Design (extends D1's `delegation_policy`):
- The durable batch create route (in `phoenix-api-governance`) resolves the bot's `DelegationPolicy` from the bot record, builds `BatchAdmission` with the active child count and the requested children/budget, and REFUSES with the typed `DelegationRefusal` (HTTP 409/422 naming the cap, active count and full requested count) before any row or worker is created.
- A terminal batch is checked before any policy limit; a cancelled/failed batch never re-admits.
- The child's tool surface is contained: it is the bot's granted tool set (MCP grants, sandbox policy, skills selection) minus anything above the bot's delegation ceiling; a child never inherits a tool the parent bot was not granted. Record the child's effective tool list in the batch item row for audit.
- The child context is a fresh window seeded with the delegation message plus the bot's preset, never the parent conversation (the existing preset path).

Tests (RED first):
- a bot at its cap is refused by the ROUTE with the typed error (not only by the module);
- bot B with a different policy is admitted in the same run;
- a cancelled batch cannot be created again (409 terminal);
- a child's tool list never contains a tool withheld from its parent bot (cross-bot negative: A's MCP grant is not in B's child);
- a refused admission creates no batch row and spawns no worker.

Paths: `crates/hosts/phoenix-api-governance/**` (route), `crates/plugins/delegation/phoenix-orchestrator/**` (if the admission API needs extending), `crates/platform/storage/phoenix-storage-work-repos` batch repository ONLY when released by its owner.

## 5. G-C: self-improvement end to end

Design (over the gated `BotLearningLedger`, which partitions proposals/revisions by bot id):
- **propose**: create a proposal for a bot (name, body, evidence, confidence, salience) -> stored in that bot's partition only.
- **evaluate**: write the verdict to the proposal (evaluated state, score, reasons). A failed write is an ERROR, never a 200 (LOG-5's class).
- **promote**: refuses an un-evaluated proposal with a clear typed message; on success creates a revision and makes it active for THAT bot only.
- **rollback**: names the bot and the revision; only that bot's active revision changes.
- **observability**: every transition appends to the bot's ledger timeline (actor, time, state, outcome) so the Learning tab can render it.
- **UI**: the Learning tab's timeline shows the real rows with state chips, evidence, applied/rolled-back outcome; a failed read stays a failure with a retry; an empty ledger says so with the source named.

Tests (RED first), each negative first:
- A's proposal never appears in B's list/ledger; promote of A's proposal never creates a revision for B; rollback of A leaves B's active revision unchanged.
- promote before evaluate -> typed refusal; evaluate then promote -> one revision; rollback -> previous active restored.
- a failed evaluate write returns an error status (never a silent 200).

Paths: `crates/hosts/phoenix-api-evolution/**` (routes), `crates/plugins/learning/phoenix-learning/**` (ledger), `frontend/src/components/bots/**` Learning tab ONLY when its wave releases.

## 6. The isolation suite (the proof for all of the above)

Harness: two disjoint bots (A, B) + a control, one unique codeword `ALPHA-<epoch>`.
Per owned resource (memory, skills, learning, MCP grants, sandbox, channels):
1. Set the resource for A with the codeword.
2. Ask B -> it MUST NOT see it (negative).
3. Ask A -> it MUST recall it (positive; a negative-only suite passes when everything is broken).
4. Reload (fresh read from the store) -> repeat 2-3.
5. Repeat for the `bot`, `project:<id>` and `shared:<name>` memory scope variants.
A resource row is PASS only when every step agrees on L1-L4; otherwise FAIL with the exact step.

## 7. Waves and lanes

| Wave | Lane | Exclusive paths | Gate |
|---|---|---|---|
| P1 (now) | E1 batch admission | phoenix-api-governance | `cargo check -p phoenix-api-governance --all-targets -j 1` + isolated route tests |
| P1 | E2 learning routes | phoenix-api-evolution | `cargo check -p phoenix-api-evolution --all-targets -j 1` + isolated proposal tests |
| P1 | E3 host wiring (F1) | company_workforce.rs (phoenix-api-company-workforce) | `cargo check -p phoenix-api-company-workforce --all-targets -j 1` + bot route tests |
| P2 | E4 deploy + live verify | phoenix-cli (when released) + the running gateway | the full gate set + live matrix |
| P2 | E5 isolation suite live | read-only test driver | every codeword row PASS |
| P3 | E6 Learning tab UI | frontend Learning tab files (when released) | `bun run typecheck` + unit |

Rules: one owner per file; a lane needing another's file stops and reports; Cargo serialized; browser only for the lead; max 8 fixers.

## 8. Milestones

- EP0 plan filed; P1 lanes running (2026-12-19).
- EP1 batch admission enforced by the route (tests green).
- EP2 learning transitions wired end to end (tests green).
- EP3 host wiring: the bot's own grants/policy reach its tools.
- EP4 deploy: new binary running; live matrix re-run; isolation suite PASS.
- EP5 queue empty of bot-mode S1/S2; ledger has exact counts and exit codes.

## 9. Risks

| Risk | Mitigation |
|---|---|
| Shared checkout churn / HEAD moving | one owner per file; re-gate on the integrated revision; BLOCKED never PASSED |
| Target-dir corruption under many lanes | serialize, retry on a healthy dir, never count a corrupted run |
| Deploy window not authorized | EP4 stays BLOCKED until the operator authorizes one rebuild+restart |
| Live re-verify turns rows red | keep the previous binary; mark `regressed` with both revisions |
| Cross-lane route ownership | the plan's lane table is the arbitration; a lane reports instead of editing |

## 10. Close-out backlog (the residual pending list)

Each row is a lane with exclusive paths, a RED-first check and a gate. Dependencies are the column order.

| # | Item | Depends on | Lane scope (exclusive paths) | Acceptance / gate |
|---|---|---|---|---|
| C1 | Lead re-gates that tree churn blocked: B9 memory substrate, T1 batch terminal, G1 V-26, H1 home project, memory final gate (MEMM-1/5) | a healthy `C:\phx-t` | verifier V3 (read-only) + lead re-runs | each gate re-run with exact exit code; BLOCKED stays BLOCKED until it runs; queue rows move only on evidence |
| C2 | V-17 host half: ChannelPrincipal carries the chat identity | B11's plugin contract | `crates/hosts/phoenix-api/src/routes/integrations/channels.rs` | principal built with `message.chat_id`; chat-only allowlist refused for a sender without chat identity; targeted host test |
| C3 | Provider-key REFERENCE per bot (never an inline secret) | host route owner releases `admin_config.rs` | `crates/hosts/phoenix-api/src/routes/admin_config.rs` + the bot metadata read | a bot stores a provider+key REF; A's ref never resolves for B; the secret itself is never returned; unknown provider -> typed 422 |
| C4 | Bot profile rows BOT-1/2/4/7/8/9/10/11/14/15/18..22 | `company_workforce.rs` released by E3 | `crates/hosts/phoenix-api-company-workforce/**` + the bot frontend readers when released | one RED test per row; route shapes match the client; reload persists; counts equal rows |
| C5 | Home project wiring into the bot record + Settings UI | H1 gated + the bot record owner | bot record field (storage/swarm repo when released) + `frontend/src/components/bots/settings/**` | a bot's home project is returned by its profile read; switching is explicit; B never sees A's; Settings renders the real value with source |
| C6 | Deploy + live isolation proof | operator authorizes one rebuild+restart; `phoenix-cli` released | section 3 of this plan | new binary running; live matrix re-run; codeword suite PASS for bot/project/shared; queue has no open bot S1/S2 |

Sequencing: C1 runs continuously (whenever the target dir is healthy); C2 after B11; C3 and C4 in parallel once their files are released; C5 after H1; C6 last, as the single authorized deploy window.

Exit: every row is gated with a lead-run command and exit code, or is BLOCKED with the exact reason and owner. No row is closed from a lane report alone.
