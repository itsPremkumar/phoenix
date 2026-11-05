# Phoenix Superagent — Advanced Features Implementation Plan

**Status:** detailed implementation plan for the `phoenix.superagent` capability family.
**Authority:** architecture rules in `AGENTS.md`; crate organization and seam rules in
`PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` (V1) and `EVERYTHING_PLUGIN_ARCHITECTURE_V2.md` (V2).
**Design lineage:** DeepSeek `dsh-superagent-prototype` — its proven mechanics (two-layer Eval,
Mandates, shadow mode, worker slots, durable outbox, session-per-ticket) are adopted and
generalized; its two hard limits (one repo, one host platform) are removed.

---

## 1. Mission and definition

The Phoenix superagent is an **autonomous engineering teammate**: it watches the team's sources
(repos, chats, trackers, calendars, CI), turns authorized requests into durable work, executes the
work in isolated sandboxes with its own agent sessions, and reports back into the conversation
where the request was made — while consuming **as little human attention as possible**.

Core operating principle (inherited from dsh-superagent, adopted verbatim):

> **Take as little human attention as possible, and give as much value as possible.**
> Act only when asked or when a written rule allows. Speak only when a person must act or can
> use a result. Stop by impact, not by effort. Report honestly.

The superagent is **not** a second agent loop and **not** a second storage owner. It is a
*coordinator capability*: it consumes `agent.runtime`, `models.adapter`, `storage.primary`,
`scheduler.jobs`, tools, memory, and delegation services, and owns only its own domain records
(triggers, evals, tickets, mandates, effects, receipts).

---

## 2. Where `phoenix.superagent` stands today (evidence)

| Already working | Evidence |
|---|---|
| Plugin identity + manifest (`phoenix.superagent`, category `orchestration/superagent`, capabilities incl. `git.worktree.isolation`) | `crates/plugins/proactive/phoenix-superagent/src/lib.rs` |
| Coordinator service + autopilot loop, host-constructed | `phoenix-cli/src/server/serve.rs:313-346` |
| SurrealDB persistence (own repository wrapping the raw engine) | `phoenix-superagent/src/storage/repository.rs` |
| 4 registered PhoenixTools | `activate()` via `context.register_tool` |
| HTTP panel under the plugin route seam | `/api/plugins/phoenix.superagent/v1` |
| 2-second pass loop on `context.spawn_task` + cancellation | `activate()` |

**Known gaps** (each becomes a feature below): no deterministic admission gate, no mandate model,
no shadow mode, tickets end when the worker says done (no artifact-close rule), storage bypasses
the central schema owner (G3 violation in V2), no source/channel abstraction (GitHub only, wired
by hand), no outbox/receipts, no worker-slot accounting, no eval deadline discipline, no
retrospective memory, no eval harness for prompt/policy changes.

---

## 3. Architecture placement (V1 + V2 compliant)

- **Plugin family split** (per V1 §2 catalog): `superagent.coordinator` (intake→eval→ticket),
  `superagent.autopilot` (bounded autonomous operating policy), `superagent.integrations.*`
  (per-source/channel adapters). Ship as **one crate with three plugin IDs** first (V1 §3:
  modules until independent lifecycle is proven), split physically only when config/grants diverge.
- **No direct engine storage**: superagent consumes repositories as trait objects resolved via
  `ctx.repository::<dyn …>()` (V2 Delta 1); its tables are declared as **SchemaContributions**
  applied by the central storage owner (V2 §5.4) — its `schema.rs`/`storage/repository.rs`
  raw-engine wrapper is retired in Phase R2 (G3).
- **All autonomy budgets are host-enforced** (V1 §2.6): step/time/cost caps, approvals, sandbox
  egress live in host security. Superagent *requests* grants; it never grants itself authority.
- **Durable facts** go through superagent's SurrealDB repositories + `phoenix-events`; the
  in-process event bus is coordination only (AGENTS.md).

---

## 4. Feature catalog (master table)

Effort: S < 1 week · M 1–2 weeks · L 2–4 weeks (one engineer, existing tests green).
Priority: **P0** = required for superagent v1 autonomy · **P1** = required for production trust ·
**P2** = differentiating intelligence.

| # | Feature | Tier | P | Effort | Primary crates touched |
|---|---|---|---|---|---|
| A1 | Deterministic admission gate (allowed lists, bot lists, mention/direct) | Auth | P0 | M | superagent, contracts/goal of sources |
| A2 | 3-cell admission table per source scope | Auth | P0 | S | superagent |
| A3 | Two-layer Eval: gate → LLM assessment with forced rule verdicts | Auth | P0 | L | superagent, models, agent |
| A4 | Mandate model (immutable, basis, scope, matched rules) + revalidation | Auth | P0 | M | superagent, storage |
| A5 | Shadow mode: `off → observe → auto`, per-rule; "would accept" audits | Auth | P0 | S | superagent, storage |
| A6 | Capability tokens on mandates (fs/net/shell/scm/secrets/budget) | Auth | P1 | L | security, sandbox, tools, superagent |
| A7 | `person/approval` stage for merge/deploy/spend rights | Auth | P1 | M | superagent, governance, api |
| B1 | Ticket lifecycle + stage machine + artifact-close rule | Work | P0 | M | superagent |
| B2 | Subscription fan-out, follow-up ownership, handback | Work | P0 | M | superagent, channels |
| B3 | Session-per-ticket + git-worktree isolation + prepare command | Work | P0 | M | superagent, environments, agent |
| B4 | Worker slots with human-priority lane (+1 wake oversubscription) | Work | P0 | S | superagent |
| B5 | Never-block intake: 5 s foreground budgets, background jobs wake worker, 30-min cap, handoff frees slot | Work | P0 | M | agent-runtime, superagent |
| B6 | Report taxonomy + structured attention contract | Work | P0 | S | superagent, agent tools |
| B7 | PR claim/observe rules + CI fingerprint triggers | Work | P1 | M | superagent.integrations.github |
| B8 | Auto-merge policy + reviewer-credit + bot-reviewer round budget | Work | P1 | M | superagent, tools/github |
| C1 | Durable effect queue (coalescing, ordering, backoff, health) | Dura | P0 | L | superagent, storage |
| C2 | Durable outbox with receipts (per-conversation ordering, withdrawal, drop reasons) | Dura | P0 | M | superagent, channels |
| C3 | Deterministic content-hash idempotency (blake3 IDs everywhere) | Dura | P0 | S | superagent, core |
| C4 | Eval deadline deferral + pause-shift + requeue×2 → unavailable | Dura | P0 | S | superagent |
| C5 | Restart recovery: interrupted assignments, oldest-first, recovery notes, inbox dedupe | Dura | P1 | M | superagent, agent-runtime |
| C6 | Hash-chained audit + CHANGEFEED event journal | Dura | P1 | M | events, storage |
| D1 | Source/Channel SPI (Trigger, Thread, scope, threadContext, policyPart) | Src | P0 | L | superagent, channels, gateway |
| D2 | First-party sources: GitHub (full), webhook, cron, fs-watch, CI, Slack/Discord, email | Src | P1 | L each* | integrations |
| D3 | Multi-project scoping (workspace → projects → sources) | Src | P1 | M | projects, superagent |
| D4 | Provenance trust tiers + bounded assessment windows (5+5, images, expandable stubs) | Src | P0 | M | superagent, multimodal |
| E1 | Role-model routing (router vs worker models) + budget retries + per-ticket cost | Intel | P0 | S | models, superagent |
| E2 | Retrospective memory + vector recall (HNSW) + GraphRAG context for assessments | Intel | P1 | M | memory, graph-engine |
| E3 | Eval harness: shadow replay of history; prompt/policy regression gates | Intel | P1 | L | evals, superagent |
| E4 | Decision reuse ring + epistemic beliefs for routing consistency | Intel | P2 | M | decisions, epistemic |
| E5 | Delegation ladder: subagent → swarm → workforce council review for large tickets | Intel | P2 | L | delegation, workforce |

\* D2 effort is per source; GitHub first (most is ported logic from dsh patterns), then webhook+cron+fs-watch (cheap, high value), then chat channels.

---

## 5. Detailed designs

### 5.A Authorization core — "the gate is code, the judgement is the model"

#### A1+A2 — Deterministic gate and the admission table

**Intent.** Whether work may *start* is decided by code, never by a model. The gate maps an
incoming Trigger to an admission strength: `Explicit` / `Inferred` / `NotAdmitted{reason}`.

```rust
// superagent/src/gate.rs
pub enum Admission {
    Explicit { basis: Basis },                    // allowed sender addressed the agent, or explicit cell
    Inferred { basis: Basis, rules: Vec<RuleId> },// candidate for assessment; never auto-accepts outside `auto`
    NotAdmitted { code: GateCode },               // not_human | not_a_member | admission_ignored | no_mention | source_off
}
pub struct Gate<'p> { policy: &'p PolicySnapshot, scope: &'p dyn SourceScope }
```

Rules (ported from dsh, generalized to Phoenix sources):
1. Bots (`actor_is_bot`, from each source's bot list) can only ever produce `Inferred`, and only
   when the source config lists them; they can never accept, stop, or approve.
2. A sender on the source's **allowed list** who **addresses** the agent (mention / direct message
   / assigned) → `Explicit`, in every accept mode.
3. Everyone else consults the source's **3-cell admission table** keyed by
   `(listed?, addressed?)`: `listedUnaddressed` (`inferred|ignore`), `unlistedAddressed`
   (`explicit|inferred|ignore`), `unlistedUnaddressed` (`inferred|ignore`) — defaults
   `inferred / ignore / ignore`. Setting `unlistedAddressed = explicit` turns a support channel
   into "anyone may request by mentioning".
4. **Follow-up override:** a human message on a Thread that has live Tickets gets follow-up
   strength (explicit if listed, else inferred) — conversations continue without re-mentioning.

**SurrealDB** (central schema, superagent's SchemaContribution):
```surql
DEFINE TABLE superagent_source SCHEMAFULL;      -- per source instance: allowed list, bots, cells, mode
DEFINE TABLE superagent_policy_version SCHEMAFULL;  -- hash(rules + modes + source parts), immutable rows
```

**Acceptance.** Table-driven unit tests: every cell × listed × addressed × bot × mode combination
(≈40 cases) with pinned outcomes; property test that no bot path yields `Explicit`.

#### A3 — Two-layer Eval with forced rule verdicts

**Intent.** `Inferred` candidates are judged by the router model, but the model must answer every
question, every time, in a schema that cannot grant authority.

Mechanics (dsh-proven):
- One Thread runs **at most one Eval at a time**; triggers arriving mid-Eval batch into the next.
- Batch strength = strongest admissible member; batch ID embeds thread + policy version + members.
- Assessment runs **in the router agent session** as a tool window (`superagent_eval` /
  `superagent_eval_read` / `superagent_eval_decide`), not a separate LLM call chain — it reuses
  Phoenix's tool governance.
- The assessment schema requires: exactly **one verdict per enabled rule**, `direction`
  (`implementation_requested`, `target_basis`, `requires_design_decision` + evidence),
  `intent_evidence`, scope ≤ 1500 chars, worktree name, acknowledgement ≤ 100 words. Missing or
  extra rule verdicts = schema failure = `unavailable`, never a guess.
- Accept requires: direction settled, ≥ 1 matched enabled rule, intent evidence. Otherwise `ignore`
  with reason codes (`directionUnsettled`, `noRuleMatched`, `ignoredFromCard`…).

**Acceptance.** Schema round-trip tests; "model cannot accept with zero matched rules" negative
tests; decision record contains matched rules + policy version.

#### A4 — Mandates (immutable authorization) + revalidation

**Intent.** Everything the execution phase may do traces to an immutable grant made at accept time.

```rust
pub struct Mandate {
    pub version: PolicyVersion,          // hash at accept time
    pub strength: Strength,              // Explicit | Inferred
    pub basis: Basis,                    // Addressed | FollowUp | Admission{row} | Bot
    pub scope: Scope,                    // what the work may touch (human-readable + structured)
    pub rules: Vec<RuleId>,              // matched rules; their instructions ride with the ticket
    pub actor: ActorRef,                 // source-local identity, never mapped across sources
    pub capabilities: Capabilities,      // A6
}
```

Lifecycle rules (dsh-exact): only three operations change a Mandate — **accept creates** it, a
**person's stop withdraws** it, **failed revalidation revokes** it. An ended Ticket keeps its
Mandate; a human message on its thread **resumes** the work with no new Eval — after
**revalidation**: source still listens; inferred needs `auto` + rules still enabled; admission
basis needs the cell to still grant ≥ original strength (de-listing a sender revokes); bots must
remain listed. Policy version = hash(rules, accept modes, source parts) — model/router/concurrency
changes never invalidate in-flight work.

**Acceptance.** Revalidation matrix tests (basis × policy-change kind → resume/deny); "policy
change never cancels a live ticket, only notifies" test.

#### A5 — Shadow mode (the rollout mechanism)

**Intent.** Every autonomous behavior ships dark first. Accept mode is **per rule** (finer than
dsh's global mode): `off | observe | auto`.

- `observe`: the full assessment runs and records a Decision `ignore{audit: would_accept, reason:
  observed}` — the panel's superagent view shows a "would-have-done" feed. This is the team's
  trust-building loop: review what the agent *would* have done before enabling `auto`.
- `auto`: positive assessment accepts for that rule only.
- Promotion criteria (displayed per rule in the panel): ≥ N observations, precision ≥ X% against
  human overrides, zero safety-relevant misses — thresholds are operator config, defaults
  conservative.

**Acceptance.** Mode flips never restart the service (hot settings); observe records are
queryable and feed E3.

#### A6 — Capability tokens (Phoenix's advance beyond dsh)

**Intent.** A Mandate carries machine-checkable authority; the model can only ever *narrow* it.

```rust
pub struct Capabilities {
    fs:      Vec<PathSpec>,     // globs inside the ticket workdir, read/write/create
    net:     Vec<HostSpec>,     // egress allowlist; deny-by-default (phoenix-security egress)
    shell:   ShellPolicy,       // allowlist/blocklist; no credential env passthrough
    scm:     ScmRights,         // open_pr, comment, merge: MergePolicy
    secrets: Vec<SecretRef>,    // named refs resolved at use-time from the OS keyring; never bytes
    budget:  Budget,            // max turns, tokens, wall-clock, tool spend per ticket
}
```

Assessment *proposes* a capability set; the gate **clamps** it to the policy maximum
(`Capabilities::clamp(proposed, policy_max)`). Enforcement is two-sided: the tool layer checks
before each call, and the sandbox (`phoenix-security` path jails / egress / `phoenix-sandbox`
backends) enforces underneath. Every exercise writes `capability.exercised` to the audit stream.
Merge/deploy/spend rights can be flagged `requires_approval` → stage A7.

**Acceptance.** Capability-escape suite: path escape, egress probe, secret echo, self-grant via
message text — all blocked + audited.

#### A7 — The `person/approval` stage

**Intent.** Rights too dangerous for `auto` (merge, deploy, spend over budget) become a first-class
ticket stage instead of a chat question. Ticket stage machine gains `person/approval`; the panel
and any channel can approve/deny; approval is a durable Decision, not a message. Deny = ticket ends
`stopped` with reason; approve = capability unlocked for that ticket only.

### 5.B Work engine

#### B1 — Ticket lifecycle, stages, and the artifact-close rule

Stages (first match wins, dsh-exact + A7): `person/delivery → person/answer → person/review →
person/approval → person/blocked|failed → working/queued → idle → working`; outcomes
`completed | merged | closed | dropped | stopped | cancelled`.

**Artifact-close rule (the dsh insight Phoenix must adopt):** *a ticket is done when its artifacts
close, not when the worker feels done.* A ticket follows the PR(s) bound to it (claim rules in B7)
and ends `merged`/`closed` from the latest relevant close; `ready` without a PR ends `completed`;
`dropped` ends silently unless a rule asks otherwise. Merge/close emits exactly one chat notice
(stable receipt ID → idempotent).

#### B2 — Subscriptions, follow-up ownership, handback

Accept subscribes the ticket to its threads; later messages fan out as **context** (no new
authority, no gate). A human follow-up on the ticket's own thread belongs to its worker: the
worker handles in-scope, or **hands back once** with a reason → fresh Eval when no other ticket
owns it. The router may only **stop** work on a follow-up it doesn't own. Bots/CI never wake ended
tickets; a person's message resumes under the same Mandate (after A4 revalidation). Ended tickets
release *unread* follow-ups back to Eval — "unread" is tracked as delivered-vs-taken-into-model-
history (B5), so a restart can't lose or double-deliver a person's message.

#### B3 — Session-per-ticket + worktree isolation

One agent session (`superagent-worker-<ticket>`) + one directory per ticket, built by a
**prepare command** (typical: `git worktree add`) with a 10-minute budget; prepare failure fails
the ticket rather than auto-retrying into a dirty directory. Uses Phoenix `environments`
(local/Docker/SSH) — the sandbox profile is part of the Mandate's Capabilities. Branch naming:
`agent/<ticket-short-name>` (matches the existing `git.worktree.isolation` capability).

#### B4 — Worker slots with the human-priority lane

`max_workers` (default 3, bounds 1–16). Slot held from launch through turn and background work.
**A wake for a person's message may use one slot beyond max and preempts launches** — people never
queue behind new work. Reservation is synchronous before any `await` (no last-slot races).
CI/bot inputs wait for normal slots. Panel shows `running/max, queued, idle`.

#### B5 — Never-block intake

Worker and router sessions run with **5 s foreground budgets** — long commands become background
jobs whose completion *wakes* the worker; post-turn background work caps at **30 min** (jobs
killed with an explanatory note; subagents may continue); **handoff to a person frees the slot
immediately** (review servers may keep running, exempt, never waking the worker). The router
additionally refuses `sleep`, >30 s timeouts, >5 s job waits — a waiting step delays candidate
delivery, so it is a tool-layer refusal, not a prompt hope.

#### B6 — Report taxonomy + the attention contract

`progress | waiting | ready | blocked | failed | dropped` as structured reports. A worker pings a
human **only** through a structured `attention` question (`human_action` + `question_for_trigger_id`),
delivered by the router promptly; ordinary progress stays internal; replacing a question withdraws
the pending IM (outbox withdrawal). IM word limits are hard ceilings. Honest reporting: drafts are
`blocked`, never dressed as `ready`.

#### B7 — PR claim/observe rules + CI fingerprint triggers

- A PR belongs to a ticket if it is the origin PR, or an agent-authored PR whose branch's last
  segment equals the ticket's short name; one PR binds to at most one open ticket.
- Reconcile polled PR state: merged/closed → drive B1 outcomes; reopened → re-bind.
- **CI triggers fire on fingerprint change only**: snapshot of failing check-runs + statuses is
  hashed; a change after baseline emits a trigger; recovery reports once when all pass. No
  flake-spam.

#### B8 — Auto-merge policy (prompt-owned, host-audited)

The agent **never merges under its own account** (GitHub attributes the merge to the enabler).
Auto-merge only via a named second merge CLI account, only when: ready, required approvals cover
head commit, additions+deletions < 200 lines, and the ticket's rules allow; withdraw before
pushing revisions. **Bot-reviewer budget:** ≤ 3 review rounds per automated reviewer per PR
across workers/restarts, recorded in reports. Reviewer credit via Co-authored-by trailers.
These live in the team prompt section; the host audits merges through `capability.exercised`.

### 5.C Durability & delivery

#### C1 — Durable effect queue

All post-decision work (relays, launches, deliveries, notices, replies, polls) is **stored first,
executed after commit** (SurrealDB transaction → effect row → worker). Semantics ported from dsh:
upsert-coalescing per `(kind, key)` preserving queue order; per-kind concurrency; exponential
backoff (2 s→60 s; replies 5 s→300 s); `Later` defers without counting a failure; ordered kinds
hold back their kind; health error after 3 consecutive failures (surfaced on the overview).
Shutdown preserves pending rows. Implemented on SurrealDB with atomic claims
(`UPDATE ... WHERE status = 'pending' AND due <= time::now() LIMIT 1` style claims matching the
scheduler's at-most-once lease machinery).

#### C2 — Durable outbox with receipts

Every outbound message gets a **receipt** (`pending | sent | dropped{reason}`), first-writer-wins
by deterministic ID (C3). Per-conversation ordering: a ticket's ack precedes its result; a message
waits behind an earlier pending one until that fails 3×. Permanent drop **only** when the channel
is provably gone (deleted issue, recalled message); source-off = wait. Withdrawal cancels the
queued effect (used by question replacement). This is what makes "the agent never spams and never
loses a reply" true under crashes.

#### C3 — Deterministic idempotency

`id = blake3(domain || kind || native_id || canonical_time)[..32hex]` for triggers, acks,
notices, receipts, effect keys, eval/decision IDs. Retry-safe by algebra. Live-event + history
backfill + topic poll of the same message produce **one** trigger (dsh's Feishu dedupe trick,
generalized to every source).

#### C4 — Deadline discipline

Eval deadline starts **when the candidate actually reaches the router session** (never while
queued); processing pause shifts deadlines by the pause length; an undelivered candidate never
expires; an expired Eval requeues (×2) then records `unavailable` + health error; policy change
discards running Evals and requeues under the new version.

#### C5 — Restart recovery

Startup: interrupted-busy assignments restart **oldest-first** with a recovery note ("check
directory, git history, GitHub before repeating any outside action"); pending launches requeue
(unless waiting for a person); duplicate messages still sitting in a worker session inbox are
removed before the new first message; later assignments receive delta-messages only. Sessions,
directories, subscriptions, read-tracking all survive (they're in SurrealDB, which is the point
of C1–C3).

#### C6 — Audit chain + change feeds

Domain events append to `phoenix-events` with a **hash chain** (each row: prev_hash) —
tamper-evident "who authorized what, who exercised which capability". Storage CHANGEFEED tables
(already used by storage-surrealdb) feed the panel and external consumers without polling.

### 5.D Sources & channels

#### D1 — Source/Channel SPI (the "not only GitHub" unlock)

New contract traits (lives with `superagent` contracts; channels reuse `phoenix-channels`):

```rust
#[async_trait]
pub trait WorkSource: Send + Sync {
    fn scope(&self, cfg: &SourceCfg) -> ScopeRule;            // → admission-table row
    async fn poll(&self, cx: SourceCtx) -> PollResult;         // Triggers + cursor advance (cursor owned via host KV)
    fn thread_of(&self, t: &Trigger) -> ThreadKey;
    fn thread_context(&self) -> Option<ThreadContextReader>;   // bounded windows for A3
    fn policy_part(&self) -> Option<SourcePolicyPart>;         // allowed list, bots, cells, roster sync
    fn environment(&self) -> Vec<(String, String, String)>;    // exec env vars (key, value, description)
}
#[async_trait]
pub trait WorkChannel: Send + Sync {
    async fn send(&self, msg: Outbound<'_>) -> SendResult;     // Sent | Gone | Waiting — idempotent by receipt id
    fn deep_link(&self, dest: &Dest) -> Option<Url>;
}
```

Each source is a plugin module under `superagent.integrations.<id>` with its own config schema,
health entries, and read cursors in host KV. Registry validates instances; a stored config that
fails validation disables that instance (never crashes the host).

#### D2 — First-party sources (priority order)

1. **GitHub (full)** — notifications polling with cursors + retry map; repo streams (ETag/304);
   PR/CI/branch-CI fingerprint triggers (B7); comment/review/inline triggers; idempotent comment
   posting via embedded markers; bot detection. Bulk of the logic is ported dsh behavior.
2. **Webhook** (signed, replay-protected, generic inbound) + **Cron** (time-based rules → triggers;
   closes dsh's "waiting conditions belong to Sources" hole) + **fs-watch** — cheap, huge reach.
3. **Slack/Discord** via the existing `phoenix-channels` transport; threads map to Threads;
   allowlists + pairing + rate limits are host policy.
4. **Email** (IMAP IDLE in, SMTP out), **CI-generic** (webhook payloads → fingerprints).

#### D3 — Multi-project scoping

A superagent instance serves many projects: `Workspace → Projects (phoenix-projects) → Sources →
Threads`. Policies, rules, allowed lists, prompt sets, and execution roots are **per project**;
the router sees a project-tagged candidate card. Tickets, effects, and receipts carry
`workspace` + `project` keys (schema columns from day one — retrofitting scoping later is the
expensive mistake to avoid).

#### D4 — Provenance tiers + bounded assessment windows

Every text block entering a Trigger carries `trust: Trusted(team) | External | Machine(bot) | Quoted`.
Assessment context: first 5 messages + 5 around the trigger (400 chars; 1,200 for the two
nearest), 50-char expandable stubs, trigger text ≤ 4,000 chars, ≤ 8 related tickets, **images
supported** (via `phoenix-multimodal`), repo file reads — all under a page/time budget.
Untrusted blocks render as quoted material and **cannot reference tools/policy/capabilities** —
injection defense is structural.

### 5.E Intelligence & self-improvement (Phoenix's differentiators)

#### E1 — Role-model routing + cost accounting
Router (assessments/routing) and worker (execution) models configured separately with fallback
chains and budgets (uses `phoenix-models` circuit breaker). Transient failures (408/429/5xx,
connection resets) retry 3× at 15/30/60 s; budget-exceeded surfaces on a `models` health entry —
the agent is never silently stuck. Per-ticket/per-role/per-day cost lands in the usage repository.

#### E2 — Retrospectives + memory + graph context
On ticket close, a **retrospective** record is written (what was asked, done, blocked, what the
human changed) into memory (canonical records in SurrealDB; embeddings rebuildable — HNSW via
`memory_vector`). Future assessments receive recalled precedents ("this repo fixed a similar
report in #123 by…") as **read-only context, never authority**. GraphRAG (`phoenix-graph-engine`)
supplies code-entity context for "where would this change land" questions inside the assessment
window budget.

#### E3 — Eval harness (regression-gate your agent)
Replay stored trigger threads against candidate prompts/policies **in observe mode**; score
against recorded human decisions/overrides (A5's audit feed). A prompt or policy change that
regresses recorded evals fails promotion in CI. Shadow analytics dashboard: acceptance precision
per rule, noise per day, would-have-done vs actually-done drift.

#### E4 — Consistency via decision reuse + epistemics
`phoenix-decisions`' exact-decision reuse ring caches deterministic routing verdicts for identical
(trigger-kind, thread-shape, policy-version) keys; `phoenix-epistemic` tracks per-rule beliefs
("rules about deploy scripts keep being overridden by humans") and surfaces them as rule-tuning
suggestions — proposals only, never auto-applied.

#### E5 — Delegation ladder for big tickets
Ticket budget exceeded or scope wide → the coordinator decomposes via `delegation.subagents`
(bounded child runs), heavy parallel work via `phoenix-swarm` (fenced leases, blackboard), and
**review** of large diffs via a `workforce` council pattern. The superagent owns none of their
state (V1 boundary: no duplicate run/lease/roster records).

---

## 6. SurrealDB schema additions (declared centrally, via SchemaContribution)

All tables `SCHEMAFULL`, prefixed `superagent_`, owner-scoped, with `workspace`+`project` keys,
CHANGEFEED where noted, and **no SurrealQL outside the storage crate** (V2 G3):

| Table | Holds | Notes |
|---|---|---|
| `superagent_trigger` | immutable events + `trust` + disposition fields | idempotent PK |
| `superagent_thread` | subscriptions (also as `RELATE superagent_thread->subscribes->superagent_ticket`), pending queue, running eval, poll error | RELATE edges make fan-out a 1-hop query |
| `superagent_eval` | batch, basis, deadline, delivered-at, expiry count | |
| `superagent_decision` | outcome, reasons, mandate ref, `audit.would_accept` | |
| `superagent_ticket` | stage (computed), mandate JSON, capabilities JSON, follows, attention, channels | HNSW-free; vector lives in `memory_vector` |
| `superagent_assignment` | state, session id, directory, report, delivery error | |
| `superagent_effect` | kind/key coalescing queue, attempts, due, lease | C1 |
| `superagent_outbox` | receipts, ordering seq, drop reason | C2 |
| `superagent_retrospective` | E2 records | CHANGEFEED → memory indexing |

Migration policy per AGENTS.md: append-only schema file, idempotent `apply_schema`, every new
serde field `#[serde(default)]`.

---

## 7. Plugin, manifest, and tool changes

- Manifest gains declared deps: `agent.runtime`, `models.adapter`, `storage.primary`,
  `scheduler.jobs` (machine-checkable per V1 §2.2) — replacing "no dependencies declared".
- New router tools: `superagent_route` (batched 1–20 decisions), `superagent_eval`,
  `superagent_eval_read`, `superagent_eval_decide`, `superagent_ticket_retry|status|note`,
  `superagent_trigger_requeue`, `superagent_reply`, `superagent_thread_unsubscribe`,
  `superagent_memory_search`. Worker tools: `superagent_ack`, `superagent_report`,
  `superagent_thread_unrelated|follow`, `superagent_trigger_handback` — all through the central
  tool policy path with per-tool grants.
- Model-surface budget test (ported discipline): everything the router/worker reads fits a
  per-role size budget; drift fails CI.
- Panel additions under the existing `/api/plugins/phoenix.superagent/v1` route: needs-human
  first (approvals, answers, reviews), would-have-done feed (A5), per-rule promotion card,
  executor load, reply failures, capability ledger per ticket.

---

## 8. Rollout: how the superagent earns autonomy

```
Stage 0  GitHub source + tickets only via explicit @mention            (A1, B1–B6, C1–C4, D1, E1)
Stage 1  observe mode: full assessment, nothing accepted               (A2–A5, D4, C5–C6)
Stage 2  auto for copy/visual-style rules only, capabilities clamped   (A6, B7–B8, E2)
Stage 3  per-rule auto expansion driven by E3 eval harness evidence    (E3, D2 more sources, D3)
Stage 4  delegation ladder + decision reuse + epistemic tuning         (E4–E5)
```

**KPIs (panel, per rule/project):** would-accept precision, human-override rate, messages per
human action (noise budget), mean ticket cycle time, restart recovery success, capability-escape
count (must be 0).

---

## 9. Roadmap with acceptance gates

| Phase | Scope (feature IDs) | Exit gate |
|---|---|---|
| **R0 — Ratchets** | V2 Stage A: G1–G8 snapshot gates; fix dead deps + surrealdb version skew | CI enforces; zero behavior change |
| **R1 — Durable spine** | C1, C2, C3, B4 | kill -9 between every engine op in CI → no duplicate effect, no lost reply |
| **R2 — Gate + mandates** | A1–A5, C4, D4, B1, B6; retire superagent's own schema.rs → SchemaContribution (G3) | 40-case gate matrix green; observe-mode audits queryable; stage table row-by-row tests |
| **R3 — Execution** | B2, B3, B5, E1, D1(GitHub), B7 | e2e: `@agent fix #N` → worktree → PR → ack/result replies; restart mid-ticket resumes with recovery note |
| **R4 — Approval + capabilities** | A6, A7, B8, C6 | capability-escape suite all blocked + audited; merge policy enforced end-to-end |
| **R5 — Breadth** | D2 (webhook, cron, fs-watch, Slack/Discord), D3 | same trigger ID across live+history dedupes per source; multi-project isolation tests |
| **R6 — Intelligence** | E2, E3, E4, E5 | prompt change that regresses recorded evals fails CI; retrospective recall visible in one real assessment |

---

## 10. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Autonomy produces noise → team mutes the agent | A5 shadow-first, per-rule modes, KPI noise budget, prompt-not-more-messages rule |
| Model grants itself authority | A3 schema + A6 clamp + two-sided enforcement + G3/G2 gates; injection defense structural (D4) |
| Duplicate ownership with goals/proactive/delegation | V1 boundary table: superagent consumes services, owns only `superagent_*` records; ownership matrix before R2 |
| SurrealDB single-writer contention from new queues | reuse scheduler's at-most-once claim/lease machinery (C1); pass loop coalesces |
| Crash-consistency bugs | C3 idempotent IDs + R1 chaos suite; receipts make delivery at-most-once with visible state |
| Scope explosion | R-phases are independently shippable; nothing in P2 blocks P0 |

---

## 11. References

- `dsh-superagent-prototype-ANALYSIS.md` — full mechanics being ported (eval batching, slots, outbox values).
- `docs/EVERYTHING_PLUGIN_ARCHITECTURE_V2.md` — seams, provider roles, G1–G8 gates this plan compiles against.
- `docs/PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` — superagent family boundaries, boot lifecycle, seam map.
- `AGENTS.md` — safety, storage ownership, serde/migration rules this plan obeys.
