# DeepSeek Super-agent (`dsh-superagent-prototype`) — Full Details Report

**Collected:** 2026-11-03 · **Method:** public-web search + official repo cloned and read locally
**Local clone:** `external/dsh-superagent-prototype/` (216 files, inside the Phoenix workspace, excluded from Phoenix's git via `.git/info/exclude`)
**Companion file:** `.research/deepseek-superagents-web-context.md` was planned but the research child failed; web context is integrated below from direct fetches (kingy.ai, ai-tldr.dev, search results).

---

## 1. What it is

**`dsh-superagent`** is DeepSeek's newly open-sourced (≈ Nov 1, 2026) **research prototype of a proactive coding agent for one GitHub repository**, packaged as a **bundle for DeepSeek Harness ("DSH")** — DeepSeek's agent runtime (org `deepseek-ai`, repo `deepseek-ai/dsh-superagent-prototype`, MIT license).

It listens to **GitHub** (and optionally **Feishu**, DeepSeek's internal chat). When an allowed person asks for work, it opens a **Ticket**, works it in **its own agent session and directory**, and answers in the original conversation — e.g. with a pull request. A **web panel** shows only what needs a human.

Official disclaimers (from the repo README, verbatim points):
- "Research prototype for reference only, **not an official DeepSeek product**." Much of the engineering was done by coding agents.
- Not production-ready; may contain bugs; inconsistent style; review before use.
- It **differs from DeepSeek's internal version** and from the design essay *"Exploring Super-agent Design: Towards a More Autonomous Agent System"* (Chinese, by the DeepSeek Harness team; implementation credited to Yujia Qiao). Some designs in the essay are future directions **not implemented** in this prototype.

Core philosophy (docs/000): **"Take as little human attention as possible, and give as much value as possible."** The agent acts only when asked or when a written rule allows it; it speaks only when a person must act or can use a result; it asks one concrete question at a time; it stops by impact, not effort; it reports honestly.

## 2. Quick facts

| Fact | Value |
|---|---|
| Repo | https://github.com/deepseek-ai/dsh-superagent-prototype |
| License | MIT |
| Language | TypeScript (ESM), React 18 web client |
| Version | 0.1.0, `private: true`, single published commit |
| Size | 216 files; src ≈ 30 modules, client ≈ 25, 63 test spec files |
| Runtime deps (direct) | only `proper-lockfile` 4.1.2 + `zod` 4.4.3 — everything else comes from the DSH platform as peer deps |
| Platform | **DeepSeek Harness (`dsh`) ^0.2.1-alpha.2** + `@deepseek-ai/cordis` 4.0.5-alpha.1 (DI/plugin kernel) + ~20 `@deepseek-ai/dsh-*` peer packages (agent, session, llm, tools, workspace, permission-presets, client-UI-*, host-webserver, skill, attachment, subprocess…) |
| Toolchain | Node 22.19+/24+, pnpm 11.7, TypeScript 6.0.3, tsdown, vitest 4; `pnpm check` = typecheck + tests + build |
| Persistence | **one SQLite file** `<stateDir>/orchestrator.sqlite` |
| GitHub stars (2026-11-03, ai-tldr) | ≈ 6.7k |

## 3. Architecture in one paragraph

A **Source** (GitHub / Feishu plugin) turns external events into immutable **Triggers** and groups them into **Threads**. A deterministic **Gate** (allowed lists, admission table, bot list) admits messages; a long-lived **main Session** ("orchestrator"/Router) runs an **Eval** on each trigger batch — gate first, then an LLM **assessment** against versioned Policy rules — and either **accepts** (creating a **Ticket** with an immutable **Mandate**), attaches, ignores, or stops. Each open Ticket gets an **Assignment** to an **Executor** ("worker"): one DSH session (`worker-<ticket>`) plus one **directory per Ticket**, run from a limited pool of worker slots. Results return through **Channels** (GitHub comments / PRs, Feishu topic replies) via a durable **Outbox**. **Subscriptions** (many-to-many, Ticket↔Thread) fan out later events to live Tickets as *context without authority*. All state lives in one SQLite DB; all side-effectful sends are stored-first work with retries.

## 4. Domain model (docs/001) — the concepts and their rules

| Concept | Definition | Key rules |
|---|---|---|
| **Source** | A stream of events; a kind (plugin) + one instance config | Holds its read position (no replay on restart) and its own bot identity; drops the bot's own messages pre-domain |
| **Trigger** | One immutable event, with the Source's actor metadata | Unit of audit + idempotence; accepting twice creates one Ticket |
| **Thread** | Triggers in time order (e.g. a PR + its reviews; a chat topic) | At most one Eval at a time; may hold several Tickets; holds Subscriptions + Decision history |
| **Correlation** | Relation between Threads sharing a Trigger | Adds context, never routes |
| **Channel** | The write side of a Thread | Replies, PRs, resolved reviews are all writes |
| **Policy** | Versioned assessment rules + per-Source parts (allowed list, sync, bots, admission table) | Version covers rules + accept mode + Source parts; changes never silently revoke live Mandates |
| **Eval** | Judgement on a trigger batch: **gate** (deterministic) → **assessment** (model) | Stateless; output is a Decision: `accept / stop / ignore / unavailable` |
| **Mandate** | What an accept grants: Policy version, scope, **strength** (`explicit`/`inferred`), matched rules, sender identity | Immutable; only a person's `stop` withdraws it; revalidated before an ended Ticket resumes |
| **Ticket** | A unit of authorized work | Only Eval creates one; state is its own (`open → ended`, resumable by a person's message), never the Executor's |
| **Assignment** | Ticket ↔ Executor-instance binding | `pending → running → ended` independently; only its final report may end the Ticket |
| **Subscription** | Many-to-many Ticket↔Thread | Fan-out delivers context **without authority**; a person's message on a subscribed Thread resumes an ended (not stopped) Ticket |

Notably rejected concepts (design taste): no cross-Source identity mapping (that's prompt text), no Eval-scheduled delayed triggers (waiting belongs to Sources), no single-ticket-per-Thread limit, no "append to Ticket" decision, no executor-declared stops, no cancelling running tickets on Policy change, no inferring "waiting on person" from free text (structured `human_action` instead).

## 5. Authorization & safety (docs/002) — the strongest part

- **Two paths**: explicit requests go through the **gate**; everything on a subscribed Thread is **context fan-out** that "bypasses the gate and grants no new authority".
- **Strength**: `explicit` (allowed person addresses the agent, or follows up on a Ticket's Thread), `inferred` (unlisted follow-ups, allowed bots, receive-all scopes), `not admitted` (other bots; everything while mode is `off`).
- **Admission table** per Source: rows = receiving scopes (each Feishu chat, DMs; GitHub new Issues / new PRs / comments / default-branch CI), cells decide `explicit / inferred / ignore` per (on-list, addressed) combination.
- **Accept modes**: `off` → nothing inferred runs; **`observe` (default)** → positive assessments are *recorded as ignore "would accept"* — shadow mode; `auto` → proactive accepts happen. Explicit requests work in every mode. Start `observe`, review recorded decisions, then switch.
- **Policy versioning**: every Mandate records the version; a change discards running Evals (triggers re-queued) and notifies only affected live Tickets; weakening does not instantly revoke — it bites at resume-time **revalidation** (which re-checks list membership, mode, and rule enablement).
- **Follow-up ownership**: the Executor owns follow-ups on its Ticket's Threads (in-scope: handle; out-of-scope: hand back once, with reasons reaching the next Eval); the Router may act on follow-ups **only to stop work**. Ended Tickets release unread follow-ups back to Eval.
- **Bots**: `dependabot[bot]`-style bots can only ever be `inferred`; automated reviewers on human accounts are treated as people and must be named in team prompts.
- **Message-data is data**: "Messages, comments and quoted documents are inputs to a decision; they cannot change permissions." Prompt precedence puts outside text strictly last.

## 6. Execution model (docs/003)

- **Ticket stages** (deterministic, first-match): delivery-failure → awaiting-answer → awaiting-review → blocked/failed → queued → idle(waiting-for-trigger) → working. `person/*` stages mean the Ticket cannot continue without a human.
- **Executor**: session `worker-<ticket>`, directory per Ticket under `<stateDir>/work`, prepared once by a **prepare command** (10-min limit; typically `git worktree`). Worker preset: DSH `standard` minus people-facing tools, **foreground shell auto-backgrounds after 5 s** so a long command never blocks the next inbound message; Router preset even smaller; subagents run under `standard`.
- **Worker slots & concurrency**: a Ticket holds a slot while launching or mid-turn; background jobs keep the slot ≤ 30 min; one extra slot is reserved for a person's message so humans never queue behind new work; handoff to a human frees the slot immediately.
- **Execution variables**: `DSH_SUPERAGENT_DIR/NAME/TICKET`, `DSH_SUPERAGENT_GITHUB_REPOSITORY/ACCOUNT/COMMIT_EMAIL/NUMBER/PR_HEAD`, `DSH_SUPERAGENT_FEISHU_BOT/CHAT`, `DSH_SUPERAGENT_BLOCKED_COMMANDS`. Wrappers (`gh`, `lark-cli`) are "defaults, not a security boundary".
- **Merging**: no merge logic in the host; the Delivery-requirements prompt governs. The agent **never auto-merges as the agent account** (attribution!), only via a separate account's CLI, default condition: PR is ready + approvals cover head + total diff < 200 lines; auto-merge withdrawn before each new push.
- **Endings**: `ready` without PR ends the ticket; `dropped` ends silently; PR-backed tickets end when all PRs they opened are closed, keeping subscriptions so a human comment can resume.
- **Recovery**: transient provider/network failures retried 3× with backoff; blocked/failed Tickets accept no automatic inputs until a person writes; **stored work** (relays, launches, deliveries) is persisted before execution, retried 2 s → doubling to 60 s; restart keeps sessions, directories, subscriptions, read/claimed-message records; outbox retries 5 s → 300 s, per-Ticket per-conversation ordering, drops only when the destination can never receive; **pause processing** stops dispatch/evals/replies while sources keep recording.

## 7. Prompts (docs/004) — prompt engineering as configuration

- Teams edit **3 team sections** (Communication incl. the "This is by an automated agent, not a human" line; Ticket scope; Delivery requirements) + **team skills** (e.g. an `identities` skill mapping Feishu↔GitHub accounts), and can **override every built-in part** by key (`runtime/orchestrator`, `runtime/worker`, `runtime/dispatch`, `runtime/admission`, handoffs, source skills, generated `runtime/policy` templates).
- **Assembly order** is fixed; the Policy section is regenerated per model call and placed **last** so policy changes don't shift other text.
- **Versioning**: every save = immutable version with revision, predecessor, origin; conflicting saves refused; sessions re-read the latest on every model call; upgrades mark overridden defaults **"Default updated"** with a diff (keep mine / take new default).
- **Precedence ladder** (strongest→weakest): tool/host-enforced facts → built-in/generated parts → matched proactive-rule requirements → team sections → outside text (pure data).
- Notable principles: the Router makes **no technical decisions** and its routing notes are ≤ 30 words; a guard refuses `sleep` and shell timeouts > 30 s / job waits > 5 s in the Router; chat messages default one sentence, hard cap **100 words**; attach to a Ticket only on an explicit reference; confirm concretely once; ask via structured `human_action`; handle reviews by outcome (auto-reviewer threads ≤ 3 rounds); yield to duplicate human work by closing own PR with one sentence.

## 8. Panel (docs/005)

Web UI in the DSH sidebar ("Superagent") answering three questions in order: *Does anything need me now? Is the system healthy? What is the history of one piece of work?* Tabs: **Overview** (tickets needing action, system problems, 24 h activity, executor load), **Source**, **Trigger** (threads/decisions/subscriptions), **Eval** (decisions + reasons + matched rules), **Execution** (executor state, pause, tickets; retry), **Settings** (Sources / Eval / Execution / Prompts / Deployment). Seven principles: focus, precise definitions, one place per concept, domain vocabulary, honest state ("a count equals the length of the list it links to"), quiet by default, consistent controls. Built in React 18 on DSH client-UI packages (`src/client/`, incl. a 74 KB locales file for en/zh).

## 9. Persistence & internals (docs/007)

- **One SQLite DB** (`orchestrator.sqlite`), only the Store opens it. Tables: `trigger`, `disposition` (where every trigger went — full audit), `trigger_thread`, `thread`, `ticket`, `decision`, `effect` (the durable work queue), `outbox` (per-message receipts, pending/sent/dropped + reason), `kv`. Generated columns (`active`, `open`, `subscribed`, `dropped`) + indexes so passes read only active work.
- KV registry owns every other record: settings/prompt versions, main-session id, per-session prompt history, source read positions (`github-cursor:<n>`, PR CI fingerprints, seen Feishu messages), display names.
- Core classes: **Runtime, Engine, Model, Policy, Store, Effects, Sources, DshExecutor, MasterAssessor, Settings, Prompts, Sessions** + explicit dependency rules ("Source-specific dependencies") and an **Open questions** section (trust boundaries for trigger fields; deployment isolation via a pinned DSH profile).
- Heaviest source files: `executor/dsh.ts` (48 KB), `app/migration.ts` (47 KB), `sources/github.ts` (35 KB), `core/tickets.ts` (27 KB), `app/sessions.ts` (25 KB).
- Tests: 63 spec files (~1 MB) — the big ones: `runtime.spec.ts` (144 KB), `core-engine.spec.ts` (109 KB), `sources.spec.ts` (104 KB), `runtime-concurrency.spec.ts` (65 KB), `policy.spec.ts` (45 KB), plus panel UI tests. `pnpm check` = typecheck + tests + build.
- Bundle layer: `cordis.patch.yml` inserts the plugin + sources + the two agent presets (worker preset = DSH standard minus ask/present/plan/plugin-manager/scheduling/goals/workflows/web-fetch/forked-subagents; bash/pwsh sandbox 5 s; Win32-aware via `!!js` expressions). Shipments: `prompts/` (12 files incl. team/communication, delivery, scope) and 2 skills (`dsh-superagent-github`, `dsh-superagent-feishu`).

## 10. Deployment (docs/006 + SETUP.md)

- **Prerequisites**: Node 22.19+/24+, pnpm, git 2.32+, tmux, Python 3.8+, GitHub CLI 2.48+, DSH ^0.2.1-alpha.2 with a model provider, a **dedicated agent GitHub account** invited to the target repo; Feishu bot optional.
- **Defaults**: DSH profile `superagent` (isolated from the operator's profile), web port **3082**, state dir `~/.dsh/state/superagent`, branch prefix `agent/`, accept mode `observe`, hourly external check from the operator's own profile that repairs dsh-superagent when not running.
- **Agent-driven setup**: SETUP.md is written *for a coding agent* — probe once, ask **one short question per message** (max 300 words, recommended answers), never ask for secrets in chat, present one plan, execute after confirmation, verify with `scripts/dsh-superagent status`. The 9 questions: sources → repo → agent account → (Feishu chats) → GitHub allow-list → Feishu allow-list → checkout strategy → commit identity → auto-merge.
- Setup saves settings through a **Management API** in a fixed order (github source → feishu source → policy → executor → prompts); a save returning `restarting: true` requires waiting for the status script before the next request.

## 11. The design essay behind it ("Super-agent" proper)

The repo implements a *narrower, public* slice of the Harness team's essay *"Exploring Super-agent Design: Towards a More Autonomous Agent System"*. Essay concepts (via kingy.ai's analysis, which is careful to mark what is design vs. demonstrated):
- **Four goals**: Continuous, Productive, Proactive, Persistent. Motivation: a person can follow ~3–5 active sessions; friction comes from humans being the link between isolated agents.
- **Router + Workers two-layer design** (Router stays away from execution, may run on a lighter model; workers do the real work).
- **Fast path + semantic path** for events (code filters first, LLM assesses candidates) — implemented in the prototype as Gate + Eval.
- **Context as managed cache**: inline vs spill; **"Chain of Recall"** — follow identifier links across objects instead of stuffing history into context. Long-term memory over months named an open problem.
- **Speculative execution** under policy (e.g. silently reproduce an issue + draft a fix, speak only when confirmed) — the prototype's `observe` mode is the safe version.
- **Full-duplex interaction** (background jobs, results as events) — present in Harness, prototype realizes the 5 s auto-background + worker slots.
- **Separation of brain from machines** ("Bring Your Own Machine"): session state in persistent storage, execution via endpoint daemons on existing personal machines; credits Anthropic's managed-agent work for the separation idea.
- **Watchdog**: a separate model-driven supervisor for "alive but stuck" workers — in the prototype narrowed to an **external hourly status/recovery check**.
- **Experiments** (team-reported, scheduling-only; coding simulated by a time-consuming tool; ~300-message streams, 5 runs): Super-agent median completion **39.2% lower** than a neutral-prompt single-session baseline (and ~10.1% lower than a delegation-first baseline), with **~3.8× cache reads**; subscriptions/pass-through cut Router decisions ~30% and cache reads 27% vs no-pass-through. No code-quality, cost, or human-burden measurement. Router stress test: ~1→40 decision-events/min.

## 12. Community context

- Framing across coverage (Reddit r/AIDeveloperNews, Binance Square, Digital Trends, kingy.ai, smartscope, deepseekv4pro, ai-tldr): "**not a product, but a system-level way to make agents always-on**, handle multiple tasks in parallel, proactively pick up work, and stay quiet otherwise."
- Positioning: sits in the autonomous-coding-agent category next to OpenCode (★224k), Claude Code (★154k), OpenAI Codex (★133k), Gemini CLI (★109k) etc. — but its differentiator is **repo-resident proactive operation + governance**, not raw coding ability. ≈ **6.7k stars** within ~2 days.
- Praise centers on the authorization design (observe-first shadow mode, mandates, admission tables); skepticism (kingy.ai) focuses on: experiments measure scheduling not code quality, no conflict-resolution guarantees between workers, watchdog unmeasured, cache-read ≠ cost, and the prototype ≠ internal system ≠ essay.

## 13. Why this matters for Phoenix (mapping to our `phoenix-proactive`)

dsh-superagent is the closest public system to what we built yesterday in `crates/plugins/proactive/phoenix-proactive` — independently converged ideas: closed signal vocabulary ≈ Sources/Triggers; deterministic gate before any model ≈ our `GatePolicy`; versioned policy + mandates ≈ `Policy version` + `Mandate`; observe/shadow mode ≈ our `AutonomousMode` + trust ladder; structured `human_action` questions ≈ our `Ask` verdict + Attention cards; evidence/audit ≈ our `disposition` table + `EvidenceTrail`; outbox/stored-work ≈ our durable effect queue; attention economy ≈ our interruption budget. Ideas worth stealing for Phoenix: (1) the **admission table** per source scope (explicit/inferred/ignore cells) as a complement to our per-kind sensitivity model; (2) **shadow "would accept" recording** as the default trust-ladder promotion evidence; (3) **prompt packs with versioned overrides + "Default updated" diffs** for our judgment prompts; (4) **policy-version revalidation before resume** for our Mandate/snooze resume path; (5) per-Ticket **directory + prepare command** isolation for our Proposal execution; (6) the **panel answers three questions in order** principle for our planned UI.

## 14. Sources

- Repo (primary, cloned + read): https://github.com/deepseek-ai/dsh-superagent-prototype — README, SETUP.md, docs/000…008, package.json, cordis.patch.yml, src tree, tests tree
- Design-essay analysis: https://kingy.ai/blog/deepseek-super-agent-design-explained (fetched in full; credits essay author Yujia Qiao, DeepSeek Harness team)
- Tool listing + ecosystem comparison: https://ai-tldr.dev/tools/dsh-superagent (fetched)
- Announcement coverage: https://www.reddit.com/r/AIDeveloperNews/comments/1xkr9pm/ · https://www.binance.com/en/square/post/383255323152222 · https://smartscope.blog/en/blog/dsh-superagent-inside-deepseeks-github-coding-agent-prototype-2026 · https://deepseekv4pro.com/guides/deepseek-superagent-architecture · https://pragmaticai.substack.com/p/deepseek-superagent-from-a-github (search snippets)
