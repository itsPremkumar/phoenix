# IronClaw → Phoenix: Feature Plan (deduplicated against all worktrees)

**Upstream cloned:** `nearai/ironclaw` @ `b0b999d96781516ee05e6ba961d6f3ead900da96` (2026-09-10), release `v1.3.0` (2026-08-19).
Clone location: `C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\ironclaw` (68 crates, 34 migrations, 16 skills, 15 extension packages).

**Phoenix baseline:** `main` @ `1fc83c6` (merge of `feature/openclaw-2-parity` into `3d81401`).
28 crates, 32 migrations (`0001`–`0032`), `skills/` directory is **empty**, `apps/web/` is a single `index.html`, **no `.github/` directory at all** (no CI), `scripts/` has 2 files.

**Method:** every IronClaw capability was mapped to (a) Phoenix `main`, (b) every one of the 9 worktrees. Anything already built in `main` or claimed by an in-flight worktree is **excluded** from this plan. What remains is the IronClaw-only delta.

---

## Part 0 — Delivery status

This plan is being implemented on the branch `feature/ironclaw-parity`, in a worktree
cut from `main` at `1fc83c6`. Six of the eight waves have landed. The table is the
honest state: a wave is only "landed" when its code, its tests and the engineering
gates are green.

| Wave | Scope | State |
|---|---|---|
| 0 | Repository hygiene | **landed** — the committed syntax error in `phoenix-storage/src/store.rs` is fixed, so `main` compiles again |
| 1 | Office domain + skill activation | **landed** — the activation engine, the trust ladder, the sixteen bundled skills, the office crate, `memory_tree`/`memory_search`, the write-before-claim postcondition |
| 2 | Trust perimeter | **landed** — trust classes, the origin gate matrix, the approval lease, sealed evidence, actor binding, and the gate folded into the tool dispatch path |
| 4 | Cost, budgets, structured automations | **landed** — the shared cost table, daily budgets with warn/pause thresholds, the structured execution contract with its fail-closed preflight, the nothing-to-report sentinel |
| 7 | Engineering gates | **landed** — the boundary matrix, the composition budget, the panic ratchet, the affected-area planner, the source-level invariants, and the CI workflow |
| 3 | Extensions and channels | **landed at the contract level** — the manifest v3, the credential declarations, the channel surface contract. The runtimes and the adapters are not |
| 5 | Events, streams, trace | **landed at the log and stream level** — the durable log with replay-gap detection, the stream contract, the security audit trail, the coalescing sink. The trace credit ledger is not |
| 6 | Providers and routing | **landed at the routing level** — the complexity scorer, the tier selection, the per-user model preference. The new provider adapters are not |
| 8 | Product surfaces | **landed at the permissions level** — the per-user tool permission surface. The operator plane, the `/v1/responses` API and the artifact export formats are not |

### What is deliberately *not* built yet, and why

* **The WASM lane (F-22) and the container sandbox (F-64)** are the two most expensive
  items and the two most likely to be superseded. Both need a runtime, and a runtime
  with nothing to run is a cost with no product. They are deferred until the extension
  manifest (F-21) — which *has* landed — has an implementation behind it.
* **The channel adapters (F-23, F-66)** are deferred behind the *contract* rather than
  the adapters. Worktree 5 owns a Telegram adapter; building a second one here would
  duplicate it. The contract — the orthogonal `reply`/`delivery` axes, the one
  `ReplySink`, the ingress verification recipe — is the part worth owning, and it is
  what makes worktree 5's adapter rewriteable rather than throwaway.
* **The trace contribution capture (F-40)** is deferred with the event log, for the
  same reason: the credit ledger is only meaningful over a durable event log, and
  building the ledger first would mean inventing a log to fit it. The log has landed;
  the ledger is the next piece, not the first.
* **The new provider adapters (F-41)** are content, not architecture. Once the cost
  table and the routing exist, a provider is a configuration entry.

### The rule the landed waves follow

Every default is the restrictive one. An unclassified capability is **forbidden** at
every origin. A skill manifest cannot declare itself trusted. A manifest that breaks an
activation limit does not load. A contract that cannot be satisfied is refused at
creation rather than at 3am. A failure is never suppressed. A user override can only
narrow. The cost of forgetting to configure something is a refusal, not a hole.

### A note on the CI gates

The repository carried pre-existing formatting and lint debt before this work. The
formatting check and the workspace lint are therefore **advisory** in the workflow,
with the reason recorded in the file: a required check that fails on every pull request
trains people to ignore it. The gates that *are* enforced today are the ones that
describe the shape of the code rather than its style — the dependency boundaries, the
composition budget, the panic ratchet, the affected-area planner, the source-level
invariants — plus a strict clippy job over the crates this work added.

Formatting the crates this work touched took the workspace from 241 `rustfmt`
differences to 94. The debt is shrinking, and the advisory check becomes a required one
when it reaches zero.



---

## Part 1 — The twelve load-bearing IronClaw ideas

IronClaw is not "more features than Phoenix". It is **12 architectural ideas** Phoenix does not have, expressed at a much larger scale.

| # | IronClaw idea | Phoenix status |
|---|---|---|
| 1 | **Host-policy-only trust classes** — `FirstParty`/`System` are crate-private constructors; trust is a *ceiling*, never a grant; a trust change invalidates live grants synchronously | none. Phoenix has RBAC roles + `execpolicy` but no trust ladder |
| 2 | **Per-origin gate matrix** — the same capability can be `ungated` for a loop run and `forbidden` for a product action. A missing matrix entry **fails closed to Forbidden** | none. Phoenix `execpolicy` layers are *file-location* based, not *origin* based |
| 3 | **WASM tool lane on the WIT component model** — host capability ports, deny-all variants, staged credentials, fuel limiter | none (ADR-007 names it as future work) |
| 4 | **Unified channel model** — a channel is a *capability surface*; `reply` and `delivery` are orthogonal axes; one `ReplySink`; ingress verification recipes; egress path allowlists | none in `main`; worktree 5 has a Telegram adapter but not the contract |
| 5 | **The office / knowledge-work domain** — 16 skills over a shared file convention: commitments → signals → decisions → parked ideas → tech debt → delegation → review readiness | none. Phoenix ships **zero** bundled skills |
| 6 | **Skill activation as a scored, bounded, trust-gated system** — keywords / exclude-keywords / regex patterns / tags / `max_context_tokens`, with limits, a ReDoS budget, `Installed < Trusted` content exposure, and a `listing` vs `full` injection mode | none. Phoenix parses only `name`/`description`/`aliases` and injects every body |
| 7 | **Secrets encrypted at rest** — AES-256-GCM, per-secret HKDF derivation, **AAD bound to row identity**, OS keychain, credential placeholders | `phoenix-secrets` is *declarative plans only*. No encryption at rest |
| 8 | **Structured trigger execution contracts** — `goal` + `success_criteria[]` + `output_instructions` + `no_result_text` + policy, fail-closed preflight at creation | none. Phoenix `phoenix-automations` payloads are free-form |
| 9 | **`suppress_when_nothing_to_report`** — a deterministic sentinel; a run with nothing to say finishes *silently*, and the suppression is recorded with **no transport dispatch, even on replay** | none |
| 10 | **Event log with replay-gap detection + redaction-aware streams** — a monotonic `EventCursor`, `ReplayGap` forces a rebase instead of silent data loss | Phoenix has an audit stream and a tokio `EventBus`, but no durable ordered log with gap detection |
| 11 | **Trace contribution capture** — opt-in, reviewer leases, export grants, delayed-credit settlement with **negative ledger rows**, revocation propagation, physical-delete receipts | none |
| 12 | **Engineering gates as product features** — affected-area PR test planner, merge-queue production gate, per-crate composition budget, no-panics ratchet, mutation gate, hermetic runner, latency harness, tool-discovery benchmark, committed code graph | **none**. Phoenix has no CI whatsoever |

---

## Part 2 — Worktree ledger (the exclusion list)

Nine worktrees. Only **3 branches** carry work not in `main`.

| Worktree | Branch | HEAD | State | Features claimed → **EXCLUDED from this plan** |
|---|---|---|---|---|
| `…\phoenix` | `main` | `1fc83c6` | 1 dirty file (`phoenix-storage/src/store.rs`) | automations scheduler, declarative secrets, audit stream, provider capture, plugin registry, onboarding, interim output, `fs_find`/`fs_grep`/`view_image`/`update_plan`, failure taxonomy, council, taint/consequence, projection, TUI, board, guardian, OTLP, images, IDE context, app-server, MCP server+client, auth/PAT/ownership, `phoenix-evolution`, self-evolution + skill library + memory proposals |
| `phoenix-self-evolution` | `codex/phoenix-self-evolution` | `c06f417` | clean | measured skill-evolution optimizer, Pareto frontier, holdout gate, candidate registry, approve→promote→rollback, `SkillLibrary`, pending memory proposals |
| `phoenix-swarms-prime-integration` | detached | `29e3f11` | **dirty: 38 modified + 9 untracked** | model-assisted routing arbitration, routing decision telemetry, write-ahead tool invocation ledger, plan/swarm graph analysis, versioned skill revisions + bot skill proposals, bot toolset narrowing, transfer handoff transcript, startup recovery / run resume |
| `feature/agent-memory-system` | `feature/agent-memory-system` | `e3f4284` | dirty: 19 modified + 7 untracked | 24-type memory taxonomy, FTS5+vector RRF retrieval, affect model, forgetting curve, temporal KG, extractive summarizer, embedding providers, retrieval benchmark, memory health, consolidation proposals, dreaming pass, DB backup/restore, owner-scoped runs |
| `feature/openclaw-2-parity` | `feature/openclaw-2-parity` | `15ef2b0` | clean | **fully merged into `main`** — nothing to exclude |
| `feature/opencrabs-parity` | detached | `92b7336` | dirty: 3 modified | brain files (SOUL/USER/AGENTS/…), command catalog, tool tiering + `tool_search`, wall-clock + timezone cron, **channels (manager + Telegram + signed webhook)**, self-heal detectors, decision cache, epistemic belief store, feedback ledger, provider prompt-cache config |
| `feature/hermes-parity` | `feature/hermes-parity` | `53b3ec3` | dirty: 1 modified | learning loop (nudge/learn/curator/ledger/graph), toolsets, progressive tool disclosure, tool output spill, session search FTS5, two-layer compaction, context files, personalities, credential pool, auxiliary routing, model metadata, external plugin host/catalog, **7 eval harnesses**, execution environments (Docker/SSH/Singularity), at-most-once scheduler, goal loop, scheduled jobs, provider profiles, ACP, batch delegation, React web app, A2A expansion |
| `merge-alpha-and-parity` | `feature/alpha-feature-parity` | `3d81401` | dirty: 7 modified + 5 untracked | predictive RSI forecast + calibration, Kibitzer metacognitive supervision, seven execution modes, slash-command family registry, TUI command families |
| `parity-phases-6-9` | detached | `29e3f11` | clean | **stale** — already merged |
| `parity-phases-6-9-2` | `integration/parity-and-auth` | `ce77ca7` | dirty: 4 modified + 2 untracked | **obsolete** — 65k lines behind `main`; only `.cargo/config.toml` is novel |

### Named collisions to avoid

| Name | Owner | Phoenix must use instead |
|---|---|---|
| `phoenix-channels` | worktree 5 | `phoenix-extensions` (surface contract) — do **not** create `phoenix-channels` |
| `phoenix-cron` | worktree 5 | `phoenix-automations` (already in `main`) — extend, don't fork |
| `phoenix-evolution` | `main` **and** worktree 1 (two divergent copies) | `main`'s copy wins; worktree 1 must be rebased or dropped |
| `phoenix-skills` | `main` (library.rs) + worktree 1 + worktree 2 (skill revisions) | extend `main`'s `phoenix-skills`; the activation system is a **new module**, not a rewrite |
| `phoenix-tools/src/tool_search.rs` | worktree 5 **and** worktree 6 | one file only — pick one, delete the other |
| `phoenix-api/src/auth.rs` | `main` **and** worktree 2 (divergent rewrite) | `main`'s wins |
| migration numbers `0028`–`0031` | worktrees 2, 3, 5, 6, 7 | **new migrations start at `0040`** and go up |

---

## Part 3 — The new ideas list (IronClaw-only)

**67 items** (F-01 … F-67). None of them exist in `main` or in any worktree.

### Wave 1 — The Office Domain & Skill Activation *(highest ROI, zero conflict)*

> Why first: Phoenix ships **zero** skills and injects **every** skill body into **every** prompt. This wave delivers a bundled knowledge-work skill set *and* fixes the prompt blowup that would make that set unusable.

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-01** | **Skill activation criteria** — frontmatter `activation: { keywords[], exclude_keywords[], patterns[], tags[], max_context_tokens }` with enforced limits (≤20 keywords, ≤5 patterns, 64 KiB compiled-regex cap, ReDoS scan budget) | `phoenix-skills/src/activation.rs` (new) | M |
| **F-02** | **Skill trust ladder** — `Installed(0) < Trusted(1)`; only `Trusted` bodies are exposed to the model. Ordinal ordering is a security invariant | `phoenix-skills/src/types.rs` | S |
| **F-03** | **Activation scoring** — `CriteriaOnly` (default) / `NameAndDescription` / `Disabled` / `ThirdParty{ext}`; exact-keyword award 10 > name-word 8 > description-word 2, whole-word only, stop-words dropped, cap 20 | `phoenix-skills/src/scoring.rs` | M |
| **F-04** | **Injection mode `listing` vs `full`** — default `listing` advertises `- name: description` and loads bodies only on explicit `$name` mention. Kills the "every skill body in every prompt" problem | `phoenix-skills/src/lib.rs` | S |
| **F-05** | **The 16 office skills** — `commitment-digest`, `commitment-triage`, `decision-capture`, `delegation`, `delegation-tracker`, `idea-parking`, `product-prioritization`, `qa-review`, `review-checklist`, `review-readiness`, `security-review`, `tech-debt-tracker`, `commit`, `coding`, `routine-advisor` (+ one more) | `skills/<name>/SKILL.md` | L (16 files) |
| **F-06** | **The office workspace convention** — `projects/commitments/{open,resolved}`, `signals/{pending,expired}`, `parked-ideas/`, `decisions/`, `tech-debt/`, `calibration.md`, `context/intel/`, `projects/<owner>-<repo>/readiness/<branch>.md`, `tasks/<task>.md` | `phoenix-office/src/layout.rs` (new crate) | M |
| **F-07** | **Signal immediacy tiers + destinations** — `realtime` / `prompt` / `batch` → `commitment` / `parked_idea` / `intelligence` / `dismissed` | `phoenix-office/src/signal.rs` | S |
| **F-08** | **Write-before-claim protocol** — the agent may only say "captured/recorded/tracked" after the `memory_write` succeeded. Enforcement via a tool-lifecycle postcondition, not a prompt rule | `phoenix-office/src/claim.rs` + `phoenix-tools` | M |
| **F-09** | **Office skill tool surface discipline** — office skills use **only** `memory_tree`/`memory_read`/`memory_write`/`memory_search`; shell and code-exec are forbidden for counting/summarising | `phoenix-tools/src/lib.rs` allowlist | S |
| **F-10** | **`memory_tree` + `memory_search` tools** — Phoenix has `memory_read`/`memory_write` only. A hierarchical tree browser and a ranked search over the memory store are prerequisites for F-05 | `phoenix-tools/src/memory_tools.rs` | M |

### Wave 2 — Trust, Approval & Secrets

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-11** | **Host-policy-only trust classes** — `EffectiveTrustClass::{FirstParty, System}` crate-private; `User`/`External` constructible from a manifest. Trust is a *ceiling*; a grant is still required. Trust downgrade publishes an invalidation that revokes live leases | `phoenix-trust/src/` (new crate) | L |
| **F-12** | **Per-origin gate matrix** — `origin_gate_matrix = { loop_run, product, automation }` per capability; values `ungated`/`gated_unless_granted`/`forbidden`/`ask`/`allow`. **A missing entry folds to `Forbidden`** | `phoenix-trust/src/origin.rs` | M |
| **F-13** | **Approval lease lifecycle** — `Active → Claimed → Dispatching → consumed`, single-winner CAS, `abort_dispatch_claimed` reverts on a non-terminal auth block so a second human approval is never needed. Replaces Phoenix's flat session-grant map | `phoenix-trust/src/lease.rs` | L |
| **F-14** | **Persistent approval policy + per-capability overrides** — scoped `AlwaysAllow`, per-capability override, global auto-approve setting | `phoenix-trust/src/policy.rs` | M |
| **F-15** | **Encrypted secret store** — AES-256-GCM, per-secret HKDF-SHA256 derivation, 12-byte nonce, 32-byte salt, 16-byte tag, **AAD binds ciphertext to row identity** so a DB-write attacker cannot swap `(ciphertext, salt)` between rows. Master key must have ≥8 distinct bytes | `phoenix-secrets/src/crypto.rs` (new) | L |
| **F-16** | **Credential placeholders + OS keychain** — configs reference `secret://handle`; values never reach the adapter | `phoenix-secrets/src/placeholder.rs` | M |
| **F-17** | **Sealed evidence minting** — only a trigger worker or a private conversation may mint a *trusted* inbound request. Product adapters, workflows, and first-party tools must use the untrusted variant. Enforced by an architecture test | `phoenix-trust/src/evidence.rs` + test | M |
| **F-18** | **Actor binding** — persist `authenticated_actor_user_id` on the run; the resume path requires an **exact** match (including `Some` vs `None`); the capability host repeats the comparison as defence in depth | `phoenix-core`/`phoenix-agent` | M |
| **F-19** | **Prompt-protected memory paths** — a write to a protected path (system prompt, identity file, skill manifest) is gated by a `PromptWriteSafetyPolicy` | `phoenix-memory`/`phoenix-security` | M |
| **F-20** | **Leak detector with severity policy** — Phoenix scans for secrets; IronClaw adds *leak* classification (private key / credential / PII), severity, and actions `Block`/`Redact`/`Warn`, with fail-closed rescanning at compaction boundaries | `phoenix-security/src/leak.rs` (new) | M |

### Wave 3 — Extension & Channel Platform

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-21** | **Extension manifest v3** — one manifest declares *surfaces* (`tool` / `channel` / `auth`), *runtime* (`wasm` / `mcp` / `first_party`), credential specs with `audience`/`injection`/`scopes`/`path_patterns`, and required skills. Extends `main`'s declarative plugin registry | `phoenix-extensions/src/manifest.rs` (new crate) | XL |
| **F-22** | **WASM tool lane on the WIT component model** — `wasmtime`, host ports (http/secrets/tools/workspace/clock) with deny-all variants, staged credentials that the guest never sees, fuel limiter. This is the sandbox ADR-007 promised | `phoenix-wasm/src/` (new crate) | XL |
| **F-23** | **Channel surface contract** — the orthogonal `reply` (stream/message) vs `delivery` (message/push) axes, one `ReplySink`, `ingress` (route, method, body limit, verification recipe, activation/deactivation calls), `egress` (scheme/host/methods/credential handle/path patterns), `presentation` (markdown/threads/command prefix) | `phoenix-extensions/src/channel.rs` | L |
| **F-24** | **Presence-based shared-conversation admission** — adding the bot to a channel *is* the admission; there is no allowlist, so there is no oracle telling an outsider they are excluded. Each message runs as **the person who sent it** (their identity, memory, settings, gates) | `phoenix-api`/`phoenix-agent` | L |
| **F-25** | **Manifest-declared credential injection** — `path_placeholder` (Telegram token in URL), `body_credentials` (Slack webhook secret in body), `header`, `query_param`. Secret bytes never reach adapter code | `phoenix-extensions/src/credentials.rs` | M |
| **F-26** | **Notification inbox + per-user channel preferences + outbound delivery resolution** — a first-class inbox with read/read-all/archive, a per-user notification-channel setting, and a resolver that turns "send X to Y" into a concrete target | `phoenix-notify/src/` (new crate) | L |
| **F-27** | **Web Push (RFC 8030/8291/8292) + host-generated VAPID** — browser push to FCM/Mozilla/Apple with `vapid_authorization` computed host-side | `phoenix-notify/src/webpush.rs` | M |
| **F-28** | **Linked personal device (device-link)** — pair the agent to a *user's own* account (QR / phone + 2FA) so it can read and act as them. `read` is live against the provider, never mirrored locally | `phoenix-extensions/src/device_link.rs` | XL |
| **F-29** | **IronHub-style package link** — a package can declare an *agent link* (a named capability bundle a bot can adopt) and artifact hosts (where its output goes) | `phoenix-extensions/src/hub.rs` | M |
| **F-30** | **Skill bundle install from a URL / GitHub repo / zip** — a signed manifest bundle, installed atomically, quarantined until reviewed | `phoenix-skills/src/bundle.rs` | M |

### Wave 4 — Cost, Budget & Structured Automations

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-31** | **Shared per-token cost table** — one source of truth for every surface that reports cost: per-family pricing, `:free`/local = zero, **cache-read discount** (Anthropic 10×, OpenAI/reasoning 2×), `RunCost` formatted without scientific notation | `phoenix-core/src/cost.rs` | M |
| **F-32** | **Daily USD budgets with warn/pause thresholds** — `user_daily_usd`, `project_daily_usd`, `mission_per_tick_usd`, `overestimate_factor` (1.20), `warn_at` 0.75, `pause_at` 0.90. `0` = unlimited | `phoenix-core/src/budget.rs` + `phoenix-config` | M |
| **F-33** | **Resource governor with resource accounts** — per-(user, project) accounts, calendar-period rollover, a `BudgetApprovalGate` that opens a human gate instead of hard-failing | `phoenix-core/src/resources.rs` | L |
| **F-34** | **Structured trigger execution contract** — `TriggerExecutionSpec { version, goal, success_criteria[], output_instructions, no_result_text, policy }` with byte caps, validated by a **fail-closed preflight at creation**, plus required-skills and required-capability allowlists | `phoenix-automations/src/spec.rs` | L |
| **F-35** | **`suppress_when_nothing_to_report`** — the run calls `structured_result { outcome: "nothing_to_report" }`; the loop produces a typed `NothingToReport` completion; delivery is recorded as `Suppressed` with **no transport dispatch and no delivery reservation, even on replay**. Failed/cancelled/blocked runs never qualify | `phoenix-agent`/`phoenix-automations` | M |
| **F-36** | **Heartbeat / proactive execution lease** — a periodic proactive tick bounded by a lease, with a `HEARTBEAT.md` checklist as the agenda | `phoenix-automations/src/heartbeat.rs` | M |

### Wave 5 — Events, Streams & Trace

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-37** | **Durable event log with replay-gap detection** — a monotonic `EventCursor`; a gap returns `ReplayGap` so the consumer requests a snapshot/rebase instead of silently losing data | `phoenix-events/src/log.rs` (new crate) | L |
| **F-38** | **Event projections + redaction-aware streams** — replay-derived read models, a runtime projection, a checkpoint cache, and a stream contract with access/admission/lag/rebase/redaction | `phoenix-events/src/` | L |
| **F-39** | **Security audit boundary/decision model** — `SecurityAuditEvent { boundary, decision }` naming *which* boundary was crossed and *which* way it was decided, rather than a flat kind enum | `phoenix-core/src/audit.rs` | S |
| **F-40** | **Trace contribution capture** — opt-in local capture with redaction, a contribution queue, reviewer leases (`claim-next`, `claim-batch`), export access grants + export job lifecycle, revocation propagation, **delayed-credit settlement with deterministic negative ledger rows**, physical-delete receipts, and a "credits" panel | `phoenix-trace/src/` (new crate) | XL |

### Wave 6 — Providers & Routing

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-41** | **Provider matrix expansion** — Bedrock (Converse API), GitHub Copilot (own client + token manager), OpenAI Codex (`/backend-api/codex` + device-code OAuth), Gemini OAuth, Tinfoil (TEE), Ollama, any OpenAI-compatible | `phoenix-models/src/adapters/` | L |
| **F-42** | **Smart routing (complexity scorer)** — a multi-dimension task-complexity score chooses a cheap model vs the primary, with a fallback ladder and per-provider cooldown | `phoenix-models/src/smart_routing.rs` | M |
| **F-43** | **Per-user model preference + tenant-scoped model selection policy** — the user's model choice follows them through every surface; admins bound what is selectable | `phoenix-models`/`phoenix-api` | M |
| **F-44** | **Anthropic prompt-cache breakpoints** — explicit `cache_control` breakpoints on both transports, with a per-family cache-read discount | `phoenix-models/src/adapters/anthropic.rs` | M |

### Wave 7 — Engineering Gates *(Phoenix has none of this — biggest quality multiplier)*

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-45** | **CI pipeline + affected-area PR test planner** — a path classifier that selects the affected packages/lanes, **widens to exhaustive** when a path is global or unclassifiable, and **fails loudly** on an unclassified path. Merge-queue is the authority | `.github/workflows/`, `scripts/ci/plan.py` | L |
| **F-46** | **Architecture dependency-boundary tests** — a declared layer matrix enforced by a test that fails on an illegal edge; ratchets that only ever get stricter | `crates/kernel/phoenix-arch-tests/` | L |
| **F-47** | **Per-crate composition budget gate** — a byte/line budget per crate, failing when a crate grows past it | `scripts/ci/composition_budget.toml` + check | S |
| **F-48** | **No-panics scanner with a baseline ratchet** — `unwrap`/`expect`/`panic!` outside tests, with an explicit, shrinking baseline file | `scripts/ci/check_no_panics.py` | M |
| **F-49** | **Critical mutation gate** — `cargo-mutants` on a manifest of critical paths, run as a merge-queue gate | `scripts/ci/mutation/` | M |
| **F-50** | **Coverage ratchet** — coverage may not fall below the committed floor | `scripts/ci/coverage_ratchet.sh` | S |
| **F-51** | **Hermetic test runner** — a pinned toolchain, an isolated Cargo home, and a network guard so a test that reaches the network fails deterministically instead of flaking | `scripts/ci/run_hermetic.sh` | M |
| **F-52** | **Latency harness** — a fixed workload suite (put/get, query, append, reserve sequence, control-plane snapshot, turn lifecycle, session bootstrap) with a committed baseline, so a regression is a number, not a feeling | `harness/latency/` | L |
| **F-53** | **Tool-discovery evaluation benchmark** — measures how often a model finds the right tool from a natural-language request, over a fixed prompt set. Directly measures the effect of F-01/F-03/F-04 | `scripts/ci/tool_discovery_benchmark/` | M |
| **F-54** | **Committed code graph + freshness check** — a knowledge graph of the repo committed as a compressed snapshot, with a CI freshness gate, so an agent can ask "what calls X" without a live indexer | `.codebase-memory/graph.db.zst` + `scripts/codebase_graph.sh` | M |
| **F-55** | **E2E skill self-creation** — a script that proves an agent can author, validate, install, and invoke a brand-new skill end to end | `scripts/e2e/skill_self_creation.sh` | M |

### Wave 8 — Product Surfaces & Long Tail

| ID | Idea | Lands in | Size |
|---|---|---|---|
| **F-56** | **OpenAI-compatible `/v1/responses` API** — Phoenix has `/v1/chat/completions` only. The Responses API (items, streaming, cancel, retrieve) is what modern clients actually call | `phoenix-api/src/routes/openai_responses.rs` | L |
| **F-57** | **Operator / admin plane** — an LLM-admin surface (active model, provider catalog, key store, hot reload, resolved config, model selection policy) separated from the operator role in `main` | `phoenix-api/src/routes/operator.rs` | L |
| **F-58** | **Descriptor-driven WebUI API** — every endpoint declares a descriptor (capability, gate, input schema, output schema) so the UI, the CLI, and the OpenAI-compat layer can be generated from one source | `phoenix-api/src/descriptors.rs` | L |
| **F-59** | **Per-user tool permission settings** — a user-scoped, non-operator screen for granting/revoking a capability, backed by the same gate matrix as F-12 | `phoenix-api` + `apps/web` | M |
| **F-60** | **Subagent flavours with tool allowlists** — `General`/`Explorer`/`Coder`/`Planner`, each bound to a concrete capability-id allowlist and a nesting flag | `phoenix-agent` | M |
| **F-61** | **Await-edge subagent termination** — the parent awaits a child's *terminal edge*, replay-safe across restarts, instead of a timeout | `phoenix-agent/src/await_edge.rs` | L |
| **F-62** | **Coalescing event sink** — persist a capability's invocation state only at gate and terminal edges, cutting per-turn database writes by an order of magnitude | `phoenix-observability`/`phoenix-storage` | M |
| **F-63** | **Document editing** — structural edits to `.docx`/`.xlsx`/`.pptx` and HTML→PDF rendering | `phoenix-documents/src/` (new crate) | L |
| **F-64** | **Container process sandbox with credential firewall** — a validated process plan (never raw Docker flags), a per-run broker CA, managed egress with a pinned proxy image, and a per-user container identity. Phoenix's sandbox is OS-local; this is the container lane | `phoenix-sandbox/src/container.rs` | XL |
| **F-65** | **Run/thread artifact export formats** — versioned export schemas (`phoenix.run_artifact.v1`, `phoenix.thread_artifact.v1`) with bounded message/byte budgets, for replay and offline analysis | `phoenix-storage/src/artifacts.rs` | M |
| **F-66** | **Slack native agent streaming surface** — `agents.sessions.setStatus` → `chat.startStream` → `chat.appendStream` → `chat.stopStream` | `phoenix-extensions` | M |
| **F-67** | **Memory hygiene + profile** — a retention cadence (`keep_count`, `cadence_hours`) and a user profile (IANA timezone, BCP-47 locale, free-text location) | `phoenix-memory` | S |

---

## Part 4 — Detailed implementation plan

### Sequencing rationale

```
Wave 0 (hygiene + gates)  →  Wave 1 (office domain + skills)
          ↓                            ↓
Wave 2 (trust/secrets)     →  Wave 4 (cost + automations)
          ↓                            ↓
Wave 3 (extensions/channels) → Wave 5 (events + trace)
          ↓                            ↓
        Wave 6 (providers)  →  Wave 8 (product + long tail)
```

**Wave 0 must land first.** Phoenix has no CI, so every later wave lands unreviewed. The affected-area planner (F-45) is what makes Waves 1–8 safe to land at speed.

### Wave 0 — Repository hygiene (½ day)

1. Commit the dirty `crates/phoenix-storage/src/store.rs` in `main`.
2. Resolve the `README.md` merge-conflict markers (lines ~161–165).
3. Rebase or retire the two competing `phoenix-evolution` copies (`main` vs worktree 1). `main` wins.
4. Delete the duplicate `phoenix-tools/src/tool_search.rs` (worktree 5 vs worktree 6) — keep one.
5. Freeze migration numbering: **all new migrations start at `0040`**.
6. Re-slice the worktree count: `parity-phases-6-9` and `parity-phases-6-9-2` are stale/obsolete — remove them.

**Exit criteria:** `main` builds clean, `cargo test --workspace` green, no uncommitted diff, migration range continuous `0001..0032`.

### Wave 1 — Office domain & skill activation (3–4 weeks)

**Step 1.1 — Skill activation engine** (F-01..F-04, F-30)

```
crates/plugins/tools/phoenix-skills/src/
  activation.rs   ActivationCriteria, enforce_limits(), ReDoS budget
  scoring.rs      ActivationStrategy, score(), whole-word matcher
  trust.rs        SkillTrust { Installed = 0, Trusted = 1 }
  bundle.rs       signed bundle install (URL / GitHub / zip)
  lib.rs          + injection_mode { Listing, Full }
```

- `ActivationCriteria::enforce_limits()`: ≤20 keywords (each ≥3 chars), ≤5 patterns, ≤10 tags, compiled-regex ≤64 KiB, `max_context_tokens` in `1000..=2000`.
- Scoring: curated exact keyword = 10, name word = 8, description word = 2, `exclude_keywords` → score forced to 0, cap 20.
- `SkillTrust::Installed` exposes only `name` + `description`; `Trusted` exposes the body. The ordering `Installed < Trusted` is asserted by a unit test so a refactor cannot invert it.
- Default injection mode flips to `Listing`. The full body is loaded only on an explicit `$name` mention or a `skill_activate` call. **This alone shrinks the system prompt materially** and must be measured by F-53.
- The `skill` tool gains `search` and `activate` verbs; the existing `load_skill` path is preserved for compatibility.

**Step 1.2 — The office crate** (F-06..F-08)

```
crates/plugins/tools/phoenix-office/src/
  layout.rs     workspace path conventions, slug rules (lowercase, hyphen, ≤50 chars)
  signal.rs     Signal { immediacy, destination, obligation_type }
  commitment.rs Commitment { status, urgency, due, stale_after, owner, delegated_to, resolution_path }
  decision.rs   Decision { decided_at, context, options, rationale, outcome }
  debt.rs       Debt { detected_at, repo, severity, category, source_pr }
  claim.rs      write-before-claim postcondition
```

- The layout is a *convention over a directory*, resolved through `phoenix-security`'s `PathJail` so it cannot escape the workspace root.
- `claim.rs` registers a postcondition on the `memory_write` tool: a skill that declares `write_before_claim` cannot emit a confirmation phrase until the write returned `Ok`. Implementation: the tool lifecycle holds a per-turn `claim_token`; the skill's output validator refuses a confirmation keyword set while the token is unfulfilled.

**Step 1.3 — The 16 skills** (F-05, F-09, F-10)

Port each IronClaw `SKILL.md` to Phoenix conventions:
- frontmatter gains the `activation` block (F-01);
- `memory_tree`/`memory_search` are added to the tool set (F-10) so the office skills can work;
- the office skills declare a `tools:` allowlist, enforced by the tool registry, so they *cannot* shell out (F-09);
- `commitment-digest` and `commitment-triage` are wired to `phoenix-automations` as scheduled jobs (see F-34 in Wave 4) — the skill text and the trigger spec are generated from **one** source so they cannot drift.

**Step 1.4 — `memory_tree` / `memory_search`** (F-10)

- `memory_tree` — a bounded hierarchical browser over the memory store and the office layout. Returns paths, not contents. Depth ≤8, ≤500 entries per call.
- `memory_search` — ranked retrieval. Worktree 3 owns the retrieval algorithm; **this tool is only the surface**, and it must call worktree 3's `phoenix-memory` API once that branch lands. Until then, implement it against `main`'s `MemoryService::search` (multi-term matching) and swap the internals later.
- Both are `ReadOnly` risk, `External: false`, and pass through `phoenix-security`'s taint screen.

**Exit criteria:** `phoenix skills list` shows 16+ bundled skills with activation criteria; the system prompt contains only the listing, not the bodies; a prompt-size metric proves the reduction; `phoenix skills activate commitment-digest` loads the body.

### Wave 2 — Trust, approval & secrets (3–4 weeks)

**Step 2.1 — `phoenix-trust`** (F-11..F-14, F-17, F-18)

```
crates/compat/security/phoenix-trust/src/
  trust.rs     EffectiveTrustClass (FirstParty/System crate-private), AuthorityCeiling, TrustPolicy
  origin.rs    OriginGateMatrix { loop_run, product, automation }, fold-to-Forbidden
  lease.rs     CapabilityLease { Active, Claimed, Dispatching, Consumed }, CAS store
  policy.rs    PersistentApprovalPolicy, CapabilityPermissionOverride, AutoApproveSetting
  evidence.rs  TrustedInboundRequest minting (sealed)
  actor.rs     ActorBinding
```

- `EffectiveTrustClass::FirstParty` is only constructible inside `phoenix-trust`. A manifest can *request* trust; it can never assert it. Asserted by a test that tries to deserialize a wire type into `FirstParty` and expects failure.
- A trust change publishes a `TrustChange` on an invalidation bus **synchronously, before the next dispatch**, so a downgraded extension cannot complete an in-flight call.
- The gate matrix folds **fail-closed**: a capability with no matrix row is `Forbidden` for every origin. This is the single highest-value security change in the plan — it converts "unconfigured" from "unrestricted" to "denied".
- The lease CAS is a `UPDATE … WHERE state = 'Claimed'` with a row-count check; a second concurrent claimer gets 0 rows and must wait. `abort_dispatch_claimed` reverts `Dispatching → Claimed` on a non-terminal auth block so a human is asked once, not twice.
- `main`'s `phoenix-agent/src/approvals.rs` (`ApprovalStore` session grants) is re-implemented on top of the lease store. The old store is kept as a reader during the transition.

**Step 2.2 — Encrypted secrets** (F-15, F-16)

```
crates/compat/security/phoenix-secrets/src/
  crypto.rs     AES-256-GCM, HKDF-SHA256 per-secret derivation, AAD = scope|account|session
  store.rs      EncryptedSecretStore, 32-byte salt, 12-byte nonce, 16-byte tag
  keychain.rs   OS keychain provider (Windows Credential Manager / macOS Keychain / Secret Service)
  placeholder.rs  secret://handle registry
```

- AAD is the load-bearing detail: binding the ciphertext to the row identity means a database-write attacker cannot move a valid `(ciphertext, salt)` pair to a different row and have it decrypt. A test must prove this.
- The master key must have ≥8 **distinct** bytes — a length-only check accepts `00000000`.
- `phoenix-secrets`' existing declarative-plan contract is unchanged; this is the *storage* half that was missing.

**Step 2.3 — Leak detector & protected paths** (F-19, F-20)

- `phoenix-security/src/leak.rs` adds *leak* classification (private key block / bearer token / connection string / PII) with a severity and a `Block`/`Redact`/`Warn` action, layered **above** the existing `scan.rs` (which finds secrets in files, not leaks in transit).
- Protected-path policy: writes to the system prompt, the identity file, or a skill manifest are gated.

**Exit criteria:** an extension with `trust = external` cannot call a `FirstParty` capability; an unconfigured capability is denied by default; a secret in the DB cannot be read without the key; a rotated key fails closed.

### Wave 3 — Extension & channel platform (6–8 weeks)

**Step 3.1 — Manifest v3** (F-21, F-25, F-29)

Extend `main`'s `phoenix-plugins` (which today handles declarative HTTP-tool packages only) into a new `phoenix-extensions` crate that supports three runtimes:

- `first_party` — a Phoenix crate compiled in. Highest trust.
- `mcp` — a remote MCP server. Phoenix already has an MCP *client* (`phoenix-mcp`); this is the server-side admission surface.
- `wasm` — a WIT component, executed in the F-22 lane.

Manifest v3 declares *surfaces*, not a `kind` string: `tool`, `channel`, `auth`. The **runtime is implementation, never taxonomy** — this is the single most important IronClaw design decision to copy, because it is what lets a Telegram bot and a linked personal account be two surfaces of **one** extension id.

**Step 3.2 — WASM lane** (F-22)

```
crates/phoenix-wasm/src/
  runtime.rs   WitToolRuntime, WitToolHost
  host/        http, secrets, tools, workspace, clock ports (+ deny-all variants)
  credentials.rs  WasmRuntimeCredentialProvider — staged, never visible to the guest
  limiter.rs   fuel limiter
  errors.rs    WitErrorKind taxonomy
```

- Use the **canonical WIT component model**, not a JSON-pointer/length ABI. Pin `wasmtime` to a version with the outstanding advisories fixed.
- The host grants capabilities; the guest requests them. A missing host port is a deny, not a default-allow.
- Credentials are *staged*: the guest receives a handle and the host performs the actual call. The guest never sees a secret byte. This is what makes an untrusted extension safe to install.

**Step 3.3 — Channel contract** (F-23, F-24, F-66)

```
crates/plugins/protocols/phoenix-extensions/src/channel.rs
  reply.rs       ReplySink (the one sink every channel's reply surface binds)
  ingress.rs     ChannelIngress: route, method, body limit, verification recipe
  egress.rs      ChannelEgress: scheme, host, methods, credential handle, path patterns
  presentation.rs markdown / threads / command prefix
  conversation.rs  shared-conversation binding + presence-based admission
```

- **`reply` and `delivery` are orthogonal.** `reply` is the run's answer, source-routed (`stream` reconciles at every revision; `message` is terminal only). `delivery` is out-of-band reach, target-resolved. IronClaw's refusal to conflate them is the reason its Slack integration streams correctly.
- The run's answer is published by a single delivery coordinator — **never** by a channel itself. A channel is a transport, not a sender.
- Presence-based admission: adding the bot to a channel is the admission. No allowlist means no oracle for an outsider, and each message runs as **the sender** (their identity, memory, settings, approval gates), not as the bot.
- Worktree 5 owns a Telegram adapter. This plan does **not** build a Telegram adapter; it builds the *contract* that worktree 5's adapter should be rewritten against. Sequence the two deliberately.

**Step 3.4 — Notifications** (F-26, F-27)

A first-class notification inbox (read/read-all/archive), a per-user notification-channel preference, and an outbound delivery resolver. `main` has the `automations` delivery modes (`none`/`log`/`webhook`) but no inbox and no user-level preference.

**Exit criteria:** a WASM extension runs a tool with no filesystem, network, or secret access unless explicitly granted; a channel publishes a reply through exactly one sink; a shared channel conversation routes each sender's message under that sender's identity.

### Wave 4 — Cost, budgets & structured automations (2–3 weeks)

**Step 4.1 — Cost & budgets** (F-31..F-33)

- `phoenix-core/src/cost.rs` becomes the single source of truth for cost. Every surface that reports a number reads this table — otherwise the numbers drift, and that is worse than having no numbers.
- Daily budgets are **user-scoped and project-scoped** with warn/pause thresholds and a 1.20 overestimate factor (reserve optimistically, reconcile honestly). `0` means unlimited, and that must be explicit in the config schema rather than implied by a missing field.
- The resource governor adds per-(user, project) accounts with calendar-period rollover and a **budget approval gate** that opens a human gate rather than hard-failing the run.

**Step 4.2 — Structured automations** (F-34, F-35)

- `phoenix-automations` gains a validated `execution_spec` with byte caps, checked by a **fail-closed preflight at creation time** — an automation that cannot satisfy its own contract never gets armed, so it never fails at 3am.
- `suppress_when_nothing_to_report` is the highest-value item in this wave: it is the difference between a scheduled assistant people mute and one they keep. The suppression must be recorded with **no transport dispatch and no delivery reservation, even on replay** — a replayed occurrence must not push a "nothing to report" notification.
- This directly serves the office skills: `commitment-digest` and `commitment-triage` are scheduled jobs that are silent when there is nothing to say.

**Step 4.3 — Heartbeat** (F-36)

A lease-bounded proactive tick with a `HEARTBEAT.md` agenda. Coordinate with worktree 5, which owns the brain-file *files*; this wave owns the *engine*.

**Exit criteria:** a daily job that finds nothing sends nothing; the daily spend stops at `pause_at`; a malformed automation spec is rejected at creation.

### Wave 5 — Events, streams & trace (3–4 weeks)

**Step 5.1 — Event log** (F-37, F-38, F-39, F-62)

- `phoenix-events` provides a durable append log with a monotonic `EventCursor`. A consumer that sees a gap gets `ReplayGap` and must rebase — never a silent skip.
- The security audit model gains a `SecurityBoundary`/`SecurityDecision` pair: *which* boundary, *which* way. A flat kind enum cannot express "this was allowed at the tool boundary but denied at the egress boundary".
- The coalescing sink persists a capability's invocation state only at **gate and terminal edges**, cutting per-turn writes substantially. `phoenix-observability`'s existing `EventBus` stays for in-process fan-out; the durable log is the source of truth.

**Step 5.2 — Trace contribution** (F-40)

Opt-in, local-first capture with redaction, a bounded contribution queue, reviewer leases, export grants, a delayed-credit settlement that writes **negative ledger rows** when a contribution is later revoked, and a physical-delete receipt. The negative-row detail is what makes the credit ledger auditable instead of merely plausible.

**Exit criteria:** a consumer that skips a page is told; a revoked trace leaves an auditable negative balance; the per-turn write count drops and is measured.

### Wave 6 — Providers & routing (2–3 weeks)

F-41..F-44. Phoenix has 3 provider kinds; IronClaw has ~12. Prioritise: **Bedrock Converse** (enterprise), **Copilot** (existing subscription), **Codex device-code** (existing ChatGPT subscription), **any OpenAI-compatible** (the long tail). Add the smart-routing complexity scorer, the per-user model preference + tenant selection policy, and Anthropic cache-control breakpoints.

Conflict note: worktree 5 has an *uncommitted* provider prompt-cache config (`cache_enabled`, `cache_ttl_secs`). Coordinate — F-44 should land on top of that work rather than against it.

### Wave 7 — Engineering gates (3–4 weeks, parallelisable with 1–4)

This is the wave that makes Phoenix's *quality* match IronClaw's. Phoenix currently has **no CI at all**.

- **F-45 affected-area planner** first. It classifies a diff into affected packages/lanes, widens to exhaustive for global paths, and **fails loudly** on an unclassified path. The merge queue is the authority; the PR lane is fast feedback. Both are needed — a fast PR lane that never fails is worthless, and a slow merge queue is a bottleneck.
- **F-46 architecture tests**: declare the intended layer matrix in a TOML file, write a test that walks the workspace's dependency graph and fails on an illegal edge, and add ratchets that only tighten. Start by encoding the *existing* topology, then tighten it.
- **F-47..F-51**: composition budget, no-panics baseline, mutation gate, coverage ratchet, hermetic runner with a network guard.
- **F-52 latency harness**: a fixed workload suite with a committed baseline. The number matters more than the harness.
- **F-53 tool-discovery benchmark**: the measurement instrument for Wave 1. It answers "did the activation system actually help?" with a number.
- **F-54 code graph**: commit a compressed knowledge-graph snapshot and gate on freshness. Phoenix's `code_index` tool is a regex heuristic; a real graph makes "what calls X" answerable.
- **F-55 skill self-creation E2E**: proves the whole Wave 1 loop.

**Exit criteria:** an illegal dependency edge fails CI; an unclassified path fails CI loudly; a network call in a test fails deterministically; a tool-discovery regression is visible in the benchmark report.

### Wave 8 — Product surfaces & long tail (3–4 weeks)

F-56..F-67. `/v1/responses`, the operator plane, descriptor-driven API, per-user tool permissions, subagent flavours + await-edge, run/thread artifact export, the Slack streaming surface, document editing, the container sandbox lane, memory hygiene + profile.

The **container sandbox** (F-64) is the most expensive single item (XL) and the most security-sensitive. It is also the one most likely to be superseded by the WASM lane (F-22) — WASM is strictly safer and strictly faster. Recommend **deferring F-64** until F-22 proves it cannot cover the workloads.

---

## Part 5 — Effort summary

| Wave | Scope | Items | Rough effort | Risk |
|---|---|---|---|---|
| 0 | Repo hygiene | 6 | 0.5 d | Low |
| 1 | Office domain + skill activation | 10 | 3–4 w | Low |
| 2 | Trust, approval, secrets | 10 | 3–4 w | **High** — touches every tool call |
| 3 | Extensions + channels + WASM | 10 | 6–8 w | **High** — new trust surface, new runtime |
| 4 | Cost, budgets, structured automations | 6 | 2–3 w | Medium — touches every model call |
| 5 | Events, streams, trace | 4 | 3–4 w | Medium |
| 6 | Providers + routing | 4 | 2–3 w | Low |
| 7 | Engineering gates | 11 | 3–4 w | Low — pure additive |
| 8 | Product surfaces + long tail | 12 | 3–4 w | Medium |
| | **Total** | **67** | **~25–32 weeks** | |

Waves 1, 2, 4, and 7 are the highest value per unit of risk-adjusted effort:
- **Wave 7** is pure additive and unblocks everything else.
- **Wave 1** turns Phoenix from "a platform with no skills" into "a platform with a knowledge-work system", and it is the only wave with a *shippable user-visible product* at the end.
- **Wave 2** closes the single largest security gap: an unconfigured capability is currently not denied.
- **Wave 4** makes scheduled automations survive contact with a real user.

---

## Part 6 — Deliberately NOT planned from IronClaw

| IronClaw thing | Why not |
|---|---|
| `RootFilesystem` storage fabric (Postgres/LibSQL/HSM backends, CAS, declarative `IndexSpec`) | Conflicts with **ADR-003 (SQLite only)** and **ADR-004 (one persistence implementation per entity, in SQLite)**. Adopting it would be a fundamental architectural change, not a feature. Revisit only if multi-tenancy at scale is ever required. |
| The full 10-family / 7-layer crate reorganisation | Phoenix's 28-crate layout is coherent and already documented. A 68-crate reshuffle is a rewrite, not a plan item. Copy the *dependency-boundary test* (F-46) instead of the structure it enforces. |
| The `ironclaw` CLI surface (40 subcommands) | Phoenix's CLI already has 40 subcommands. Adopting IronClaw's tree is churn, not value. |
| Docker Compose / Kubernetes / Railway deployment | Phoenix is a local-first single-binary project. Deployment topology is not the bottleneck. |
| Google Workspace / Notion / GitHub 50-tool extension packages | These are *content*, not *architecture*. Once F-21 + F-22 land, they are packages, not code. Port them later as a separate content task. |
| The IronClaw persona-bundle archived skills (ceo-setup, trader-setup, portfolio, content-creator-setup) | Superseded by the 16 surviving office skills, which are the refined residue. |
| `ironclaw_composition`'s deployment-mode policy set (`hosted_single_tenant_*`) | Not applicable to a local-first project. |
| `mem0` / Tinfoil (TEE) providers | Optional integrations; not architecture. |
| IronClaw's full WebUI (React SPA, ~130 endpoints, design system, i18n) | Phoenix's `apps/web` is a single `index.html`. The web app is worktree 6's job (React SPA) — porting IronClaw's would collide directly. |
| The `hermetic` C-level network guard | F-51 covers the intent with a simpler mechanism; the C guard is an IronClaw-specific optimisation. |
| `cargo-mutants` full matrix | F-49 scopes it to a *critical path manifest* only. A full matrix is not affordable here. |

---

## Part 7 — Immediate next actions

1. **Land Wave 0** (0.5 day) — commit the dirty store fix, clear the README conflict, resolve the two `phoenix-evolution` copies, delete the duplicate `tool_search.rs`, freeze migrations at `0040+`, prune the two stale worktrees.
2. **Land F-45 (affected-area CI)** first — it is the cheapest item in the plan and the prerequisite for landing the rest quickly.
3. **Land F-01..F-04 (skill activation) + F-10 (memory_tree/search)** — then F-05 (the 16 skills) + F-06..F-08 (the office crate).
4. **Land F-11..F-14 (trust + gate matrix + lease)** — this is the security keystone; everything else in Wave 3 depends on the trust ladder existing first.
5. **Land F-45..F-55 (engineering gates)** in parallel — they touch nothing else, so they can run on a second track.

**Explicit coordination asks to the other worktrees:**
- worktree 3 (agent-memory): `memory_tree`/`memory_search` (F-10) must call *your* retrieval API, not a parallel implementation. Please expose the ranked-search entry point.
- worktree 5 (opencrabs): the Telegram adapter should be rewritten against the F-23 channel contract rather than the current ad-hoc one. Please do not extend the current shape.
- worktree 6 (hermes): the React app and the 7 eval harnesses overlap with F-58 and F-53. Please align the eval harness shape with F-53's benchmark.
- worktree 2 (swarms): F-60 (subagent flavours with tool allowlists) overlaps your bot toolset narrowing. Please use the same allowlist representation.
- worktree 1 (self-evolution): F-30 (skill bundle install) and the `phoenix-skills` rewrite overlap. One `phoenix-skills` only — coordinate before touching `lib.rs`.
