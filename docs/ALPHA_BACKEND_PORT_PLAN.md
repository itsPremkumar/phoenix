# Alpha backend → Phoenix port plan

Scope: port the **backend** of the Python `alpha` project into the Rust `phoenix` workspace.
This document is the executable plan. It complements (and refines) `IMPLEMENTATION_ROADMAP.md`,
which stays the phase/acceptance ledger; this file is the *backend-surface* plan.

## Progress

| Phase | Status |
|---|---|
| 0 — Contracts, tiering, refactor prep | **mostly done** — nine ADRs, the 962-route ledger, the parity script; the `phoenix-api` handler split is still open |
| 1 — Identity, tenancy, config, migrations | **core slice done** — `phoenix-identity`, the identity and ownership stores, the auth routes, the ownership guard, the CLI, the `[auth]` config section |
| 2 — Agent runtime parity (hooks, tools, providers, context) | **hook contract done** — `phoenix-pipeline` with model/tool/lifecycle hooks and ten built-in behaviours, wired into the agent loop; the tool catalogue, provider fallback and context engine are still open |
| 3 — Workforce (bots, swarms, subagents, groups) | **done** — 45 group routes, 12 capability-mesh routes and 57 bot/swarms/subagent routes (capabilities, model configuration, routines, the organisation chart, swarm execution and incidents, and the subagent control plane) |
| 4 — Workflow, project, completion engines | **workflows and projects done** — 50 workflow routes (plans, versions, diffs, runs, the run state machine, triggers, quarantine, worktrees) and 57 project routes (constitution, decisions, locks, lock requests, handoffs, conflicts, checkpoints, epistemics, approvals, crew, presence, journal, goals, trajectories); the completion-scope engine is still open |
| 5 — Memory and knowledge | **cognitive tiers done** — episodic, semantic, procedural, working and prospective tiers with consolidation, recall, reconcile, import/export and the fact lifecycle; the knowledge lake and the code index are still open |
| 6 — Protocols, skills, extensions, peer network (channels excluded by request) | **skills done** — the catalogue, installation, custom skills with revision history and rollback, tiers, proposals, the curator, the workshop evolution loop and the graph; the MCP gateway, A2A, the extensions and the peer network are still open |
| 7 — Governance, safety, evals, self-improvement | **operations surface done** — readiness, metrics, resources, the event loop, integration health, reliability, advice, context windows, the network view, the security audit, the system monitor, the console, notifications, benchmarks, credentials and the feature listing; the policy engine, the deliberation stack and the RSI surfaces are still open |
| 8 — Production operations and the real frontend | not started |
| 9 — Hardening, conformance, release | not started |

**Measured coverage:** 962 Alpha routes · 488 Phoenix routes · 412 covered (42.8%).

---

## 0. Reality check — the numbers

### Measured baseline (2026-10-19)

`scripts/alpha_route_parity.py` boots Alpha's FastAPI application, walks its route table, and
joins it against Phoenix's registrations:

| Metric | Value |
|---|---:|
| Alpha routes (method + path pairs, including 3 WebSocket routes) | **962** |
| Phoenix routes | **488** |
| Covered by an equivalent Phoenix route | **412 (42.8%)** |
| Missing | 550 (of which 31 are retired on purpose) |

The ledger in `contracts/alpha-parity.md` accounts for all 962 Alpha routes: 550 in the parity
core (Tier A, 204 covered), 381 extended (Tier B, 10 covered), and 31 retired with a recorded
reason.

The largest missing families are `projects` (76), `groups` (75), `threads` (68), `workflows`
(50), `bots` (39), `skills` (37), `apex` (37) and `companies` (36). Run the script again after
each phase to see the delta:

```bash
python scripts/alpha_route_parity.py --alpha <alpha-backend-dir> --phoenix <phoenix-dir>
```

### Static comparison

| Metric | Alpha (Python) | Phoenix (Rust) today | Ratio |
|---|---:|---:|---:|
| HTTP routes | **962** (GET 442, POST 447, PUT 13, PATCH 19, DELETE 38, WS 3) | **62 paths / 75 method+path pairs** | 6.4% |
| Router modules | 85 files / 83 with routes | 1 (`phoenix-api/src/lib.rs` 4.7k LOC + `workforce.rs` 35k LOC) | 2% |
| Source modules | 2,346 (`app/` 198 + `harness/alpha/` 2,138 + `extension-api/` 10) | 23 crates | 1% |
| Source LOC | **660,191** (`app/` 80.6k · `harness/alpha/` 578.7k · `extension-api/` 0.9k) | **~50,000** | 7.6% |
| Test modules / LOC | 1,654 / 604,744 | ~included above | ~5% |
| Domain subpackages | 130 | — | — |
| Agent middlewares | ~65 (68 files in `alpha/agents/middlewares/`) | 0 (no equivalent contract) | 0% |
| Builtin tools | ~140 (128 modules in `alpha/tools/builtins/`) | ~8 | 6% |
| IM channel adapters | 10 (Feishu, Slack, Telegram, WeChat, WeCom, DingTalk, Discord, Buzz, Signal, GitHub) | 0 | 0% |
| DB migrations | 29 (Alembic) | 12 (raw SQL) | — |
| Frontend | Next.js/React/TS | 1 static `index.html` (43 KB) | ~2% |

**Verdict.** A literal 1:1 port is ~660k LOC of Python with deep LangChain/LangGraph coupling
(~65 middlewares, `DeltaChannel` checkpointer, `langgraph-sdk` SSE semantics). Transliterating it
would take years and would drag LangChain's abstractions into Rust, defeating the rebuild.

**The plan therefore does three things:**

1. **Tier** the 962 routes into a *parity core* (must reach parity), *extended* (port if it earns
   its place), and *retired* (explicitly not ported, with a recorded reason).
2. **Retire/defer ~40%** of Alpha's surface up front (LangGraph Studio, 7 memory backends,
   `alpha/community` warm pool, dual file+SQL persistence, vendored DeerMem, textual TUI,
   duplicate route mounts). This is the single biggest lever on total cost.
3. **Port by behaviour, not by line.** Alpha's `alpha/` tree has heavy duplication between
   `app/` routers and `harness/` domain code; Phoenix already has better primitives for several
   of these (SQLite leases, OS-enforced sandbox, Codex-shaped tool lifecycle). Port the *contract*,
   not the implementation.

---

## 1. Locked architecture decisions (Phase 0)

These are not reversible cheaply. Write them as ADRs in `docs/adr/` before any porting code.

| # | Decision | Rationale | Rejected alternative |
|---|---|---|---|
| ADR-001 | **No LangChain/LangGraph.** Build a Rust-native hook contract (`phoenix-pipeline`). | ~65 middlewares are the single largest portability risk; LangChain's `AgentMiddleware` has no Rust equivalent. Phoenix already owns its agent loop. | Porting `langchain` semantics into Rust (rejected: unbounded complexity). |
| ADR-002 | **`phoenix.toml` stays the config authority**; add an **Alpha `config.yaml` importer** (v63/v66 union) for migration. | Alpha's config is 275 KB / 73 config modules; Phoenix must not inherit that. | Porting the 275 KB config surface verbatim. |
| ADR-003 | **SQLite is the only durable store**; Postgres becomes a second `phoenix-storage` backend behind a trait, later. | Phoenix is a local-first product. File+SQL dual persistence in Alpha is a bug farm. | Porting both SQL and file variants of 14 entities. |
| ADR-004 | **Entity data lives in SQLite**; only artifacts, uploads, thread workspaces and worktrees live on the filesystem. | Removes `StoreKit` and the 14 `*/file.py` twins. | Porting StoreKit's atomic-write/file-lock/migration-registry substrate. |
| ADR-005 | **Real principals before non-loopback.** Users, sessions, PATs, and per-resource ownership ship in Phase 1. | Phoenix currently has a static bearer token with no principal identity. | Shipping "auth" that only gates a shared token. |
| ADR-006 | **Contract-first.** Every domain gets an OpenAPI fragment + a route-parity ledger row *before* implementation. | Makes parity measurable instead of vibes-based. | Port-then-document. |
| ADR-007 | **Frontend is React + Vite + TypeScript** against the Rust API, reusing Alpha's component logic. | Phoenix must eventually replace `apps/web/index.html`; Alpha's UI is Next.js/React/TS and Phoenix must reuse it. | Continuing the single-file HTML UI. |
| ADR-008 | **Alpha's `.alpha/` tree is a migration *input*, not a target.** A one-shot importer converts an Alpha install into Phoenix SQLite; Phoenix does not reproduce `.alpha/` layout. | `.alpha/` is 44 subdirectories and `paths.py` is 26 KB of legacy fallbacks. | Reproducing the Alpha directory layout. |

---

## 2. Route tiering

### Tier A — Parity core (must reach functional parity)

| Domain | Alpha routes | Phoenix target | Phase |
|---|---:|---|---|
| Threads / runs / messages | 26 | `POST/GET /api/threads`, runs, `runs/stream`, `runs/{id}/events[/stream]`, `runs/{id}/cancel`, `runs/{id}/resume`, `runs/{id}/children`, `runs/{id}/usage` | 2 |
| Runs (global) | 4 | `GET /api/runs`, `POST /api/runs/stream`, `POST /api/runs/wait` | 2 |
| Agents | 6 | `GET/POST /api/agents`, `GET/PUT/DELETE /api/agents/{name}` | 2 |
| Goals / tasks / plans | ~8 | `/api/goals`, `/api/goals/{id}/plan[/generate]`, `/api/tasks`, resolve/cancel/plan routes | 2–3 |
| Bots | 51 → **30 core** | profiles, lifecycle, capabilities, model-config, inbox, DM, events, org-chart, clone, performance, smoke, kill-switch, heartbeat, routines, select/match/route-task, escalation | 3 |
| Swarms | 23 → **18 core** | lifecycle, expand, replan, step, incidents, leader, memory, messages, metrics, events[/stream], governor, evaluate, task claim/complete | 3 |
| Subagents | 16 | registry CRUD, control plane (adopt/promote/spawn/checkpoint/heartbeat/replace/cancel/result), plan, scenarios | 3 |
| Workflows | 50 → **25 core** | CRUD, plans+diff, runs, step, resume, cancel, suspend, signals, triggers, events, replay, report, system durability | 4 |
| Projects | 76 → **30 core** | CRUD, threads, agents, crew, goals, decisions, locks, handoffs, conflicts, checkpoints, epistemics, memory, state, phase, presence | 4 |
| Memory | 29 → **15 core** | CRUD/search/status/config/export/import + cognitive episodic/semantic/procedural/working + consolidate/recall | 5 |
| Skills | 37 → **15 core** | list/detail/custom CRUD/install/reload/retrieve/tiers/proposals/usage/pin | 6 |
| MCP | 7 → **7** | config CRUD, server CRUD, cache reset | 6 |
| A2A | 5 | cards, delegate, tasks | 6 |
| Auth / user | 15 → **13** | setup, initialize, providers, register, login, logout, me, change-password, PATs, user-profile | 1 |
| Channels | 9 → **6** | list, providers, connections, connect, runtime-config | 6 |
| Models / providers | 12 → **8** | list, detail, discovery, providers, configure, free catalog, local health, MoA | 2 |
| Approvals / policy | 7 → **7** | policies CRUD, approvals, decide, evaluate | 1–2 |
| Health / ops / metrics | ~20 → **12** | health, ready, status, version, runtime, readiness, metrics, usage, features, plugins, capabilities | 8 |
| Notifications | 7 → **5** | list, preferences, unread-count, read-all, mark read | 6 |
| OpenAI-compat | 1 | `POST /api/compat/openai/chat/completions` | 8 |

**Tier A total ≈ 280 routes** (29% of Alpha) — this is the "Alpha backend" that users actually
touch through a product workflow.

### Tier B — Extended (port after the core is stable)

Groups (70) · capability mesh (12) · completion scopes (27) · missions (11) · APEX (37) ·
company/company-OS (65) · enterprise (24) · arena (13) · agent messages (5) · uploads (4) ·
feedback (6) · artifacts (2) · browser (2) · deliveries (7) · evidence/action-ledger (6) ·
checkpoints (4) · side-effects (4) · goals/contracts (7) · jobs (5) · supervision (6) ·
war rooms (6) · deliberation/council (6) · plan mode (6) · mods (13) · peer network (30) ·
intelligence (21) · evolution/RSI/harness (32) · autonomy (9) · system monitor (6) · console (4) ·
benchmarks (3) · credentials (3) · multimodal (6) · misc (3) · task coordinator (14) ·
scheduled tasks (18) · mcp tasks (3) · subagent batches (8) · assistants-compat (4) ·
integrations (7) · graphs (conditional).

**Tier B total ≈ 580 routes.**

### Tier C — Retired (not ported; reason recorded)

| Alpha surface | LOC | Reason |
|---|---:|---|
| `app/gateway/langgraph_studio.py` + LangGraph graph registry | ~2k | Phoenix owns its own UI; LangGraph Studio is a vendor-specific debugger. |
| `alpha/agents/memory/backends/deermem/**` (vendored) | ~250k (files) | Third-party vendored tree, not Alpha logic. |
| `alpha/community/**` (search + warm pool) | 27.8k | Replace with a single `phoenix-search` provider trait (Alpha's `alpha/community` is a search subsystem, not a core backend feature). |
| `alpha/tui/**` (textual workbench) | 2.5k | Phoenix CLI (`phoenix exec`) replaces it. |
| 7 memory backends (`mem0`, `mem0oss`, `honcho`, `deermem`, `fullmemory`, `openviking`, `noop`) | — | Collapse to one native SQLite backend + optional HTTP adapter. |
| `alpha/persistence/storekit/**` (file store substrate) | — | ADR-004: entities live in SQLite. |
| 14 × `*/file.py` persistence twins | — | ADR-004. |
| Duplicate route mounts (`commands` ×2, `enterprise` ×2) | 31 routes | Canonicalize to one prefix + 308 redirect. |
| `alpha/system1/**`, `alpha/metacognition/**` | 1.5k | Fold into capability routing / context engine. |
| `alpha/realtime_check`, `alpha/subagent_probe`, `app/gateway/routers/probe_*.py` | — | Dev diagnostics, not product surface. |
| `alpha/observability` Monocle tracer | 0.3k | Keep as optional feature, not a port target. |
| `alpha/agents/middlewares` LangChain-specific (65) | — | Reimplemented as Rust hooks in ADR-001, not transliterated. |
| `alpha/knowledge/lake` + `alpha/knowledge/code_index` | 1.8k | Fold into `phoenix-knowledge` only if retrieval benchmarks demand it. |

**Retirement decisions must be recorded in `docs/adr/ADR-0xx-retirements.md` and mirrored into the
route-parity ledger as `retired` with a reason — never silently dropped.**

---

## 3. Target crate topology

```
phoenix-core            domain types, errors, traits          (existing)
phoenix-config          TOML authority + Alpha YAML importer  (extend)
phoenix-identity        users, sessions, PAT, principals, RBAC (NEW)
phoenix-security        audit, redaction, vault, injection     (extend)
phoenix-storage         SQLite (+ Postgres later)              (extend)
phoenix-models          provider adapters, routing, fallback  (extend)
phoenix-pipeline        hook/middleware contract  (replaces ~65 LangChain middlewares) (NEW)
phoenix-agent           model+tool loop built on the pipeline  (extend)
phoenix-context         context engine, projection, compaction (NEW)
phoenix-tools           ~140 builtin tools, groups, deferral  (extend)
phoenix-skills          SKILL.md catalog + workshop           (extend)
phoenix-plugins         in-process kernel + sandboxed ABI     (extend)
phoenix-memory          cognitive tiers, consolidation        (extend)
phoenix-knowledge       code index, knowledge graph           (NEW)
phoenix-evidence        evidence store, epistemics, critic    (NEW)
phoenix-runtime         run lifecycle, checkpoints, recovery  (extend)
phoenix-orchestrator    scheduler, workers, budget meters    (extend)
phoenix-workforce       bots, swarms, subagents, groups       (NEW — split from orchestrator)
phoenix-workflow        durable DAG engine, triggers, plans   (NEW)
phoenix-project         constitution, locks, handoffs, goals  (NEW)
phoenix-completion      scope → tasks → gates → finalization  (NEW)
phoenix-mcp             client + UniversalMCPGateway         (extend)
phoenix-a2a             agent cards, delegation               (extend — currently empty)
phoenix-browser         CDP bridge, DOM snapshot              (NEW)
phoenix-multimodal      voice, STT/TTS/OCR, image             (NEW)
phoenix-channels        11 IM adapters + bus                 (NEW)
phoenix-peer            peer discovery/pairing/transcripts   (NEW)
phoenix-extensions      mod kernel, holds, audit              (NEW)
phoenix-sandbox         OS-enforced containment                (existing)
phoenix-unified-exec    managed exec sessions                 (existing)
phoenix-execpolicy      layered .rules decisions              (existing)
phoenix-apply-patch     Codex patch application               (existing)
phoenix-observability   behaviour trace, metrics              (extend)
phoenix-eval            benchmark harness, conformance        (NEW)
phoenix-api             axum routers (split into router modules) (refactor)
phoenix-cli             CLI surface                           (extend)
```

**Refactor required:** `phoenix-api/src/lib.rs` is a 4,699-line single file (plus a 34,967-line
`workforce.rs`) with 62 inline route registrations. Before adding 280 more, split it into
`phoenix-api/src/routes/{threads,runs,goals,tasks,workforce,approvals,memory,skills,models,ops,auth}.rs`
with a shared `AppState`. This is Phase 1 work and unblocks every later phase.

---

## 4. Execution phases

Each phase lists **new/changed crates, migrations, routes, and exit criteria**. A phase advances
only when its exit criteria hold and `docs/FEATURE_PARITY_MATRIX.md` + `docs/KNOWN_ISSUES.md` are
updated.

### Phase 0 — Contracts, tiering, and refactor prep  *(~1 week)*

- **Deliverables**
- `docs/adr/ADR-001..008` written and signed off. — **done**, plus
  [`ADR-009`](adr/ADR-009-retired-alpha-surface.md) for the retirement table.
- `contracts/alpha-parity.md` — one row per Alpha route (962): `{method, path, tier, status, phase}`.
  This is the parity ledger of record, generated by `scripts/alpha_route_parity.py`. — **done**
- `scripts/alpha_route_parity.py` — boots Alpha's `create_app()`, walks `app.routes`, joins against
  the ledger, and prints a coverage delta. Run it after every phase. — **done**
- `docs/adr/ADR-0xx-retirements.md` — the Tier C table above, approved. — **done** as
  [`ADR-009`](adr/ADR-009-retired-alpha-surface.md)
- **Refactor `phoenix-api`**: split `lib.rs` into `routes/` modules + `state.rs`; introduce
  `AppState` (Arc-wrapped service registry) so routes stop reaching into globals. — **partial**
- `crates/hosts/phoenix-api`: add a shared `Domain` enum + `RouteContract` so both API and CLI can
  enumerate capabilities.

**Delivered so far**
- `docs/adr/ADR-001..009` — nine architecture decision records, including the retirement table.
- `contracts/alpha-parity.md` — the generated ledger covering all 962 Alpha routes.
- `scripts/alpha_route_parity.py` — the generator and the coverage reporter.
- `phoenix-api` has a `routes/` module tree (`routes/mod.rs`, `routes/auth.rs`) and a public
  `AppState` carrying the services. The remaining handlers still live in `lib.rs`; splitting
  them is mechanical but large, and is deliberately deferred until a domain is next touched.

**Exit criteria met so far**
- The parity number is measured, not asserted: 962 Alpha routes, 89 Phoenix routes, 43 covered.
- Every Alpha route is accounted for in the ledger with a tier and a status.
- `cargo test --workspace --no-fail-fast` is green: 565 tests across 22 crates.
- `cargo fmt --all -- --check` is clean.

---

### Phase 1 — Identity, tenancy, config, migrations  *(~3 weeks)* — **IMPLEMENTED (core slice)**

**Why first.** Everything downstream needs a principal to attach ownership to. Phoenix today has a
static bearer token with no identity, so no route can enforce per-resource ownership, and the
listener must stay loopback-only.

**Delivered**
- **New crate `crates/compat/security/phoenix-identity/`** — `Principal` (with `User`/`Session`/`Pat`/`Service`/
  `Anonymous` kinds), `UserId`/`SessionId`/`TokenId` identifiers, `Resource`/`Action`/`Permission`/
  `Role`, and `RbacPolicy`. The policy is compiled from configuration and **fails closed**: an
  unknown role, resource or action is a configuration error, and a principal with no roles holds
  no permission. A scoped personal access token may only *narrow* its owner's permissions.
- **Argon2id password hashing** (19 MiB, t=2, p=1) with a bounded strength policy, and
  **HMAC-SHA256 signed tokens** with constant-time comparison. Passwords are stored only as PHC
  strings; session and personal access tokens only as keyed hashes.
- **New storage module `crates/phoenix-storage/src/identity.rs`** — `users`, `sessions` and
  `personal_access_tokens` repositories, plus `crates/phoenix-storage/src/ownership.rs` for the
  owner scope. Migration `0013_identity.sql` and `0014_owner_scope.sql` add the tables and the
  `owner_id` column to threads, goals, tasks, bots, swarms and memories.
- **New `crates/hosts/phoenix-api/src/auth.rs`** — `AuthService` resolves a principal from a personal
  access token, a browser session cookie, or the configured static service token. A presented but
  invalid credential is a hard failure and never falls back to a weaker identity. The session
  signing key is generated on first use and persisted in the `kv` table.
- **New `crates/hosts/phoenix-api/src/routes/auth.rs`** — `GET/POST /api/v1/auth/*` (setup-status,
  providers, roles, initialize, register, login, logout, me, change-password, pats) and
  `GET/PUT /api/user-profile`.
- **New `crates/hosts/phoenix-api/src/ownership.rs`** — one central guard that resolves the resource
  family from the request path, so ownership is enforced once instead of in every handler. A
  foreign resource answers `403`; a missing one answers `404`.
- **CLI** — `phoenix auth {status,init,login,token,tokens,revoke,whoami}`, and a `phoenix doctor`
  identity check that fails when authentication is enabled but no account exists.
- **Configuration** — a new `[auth]` section in `phoenix.toml`, documented in
  `phoenix.toml.example` and validated on load.

**Still open in this phase**
- OIDC or another external identity provider.
- Owner scoping for the `runs`, `approvals`, `artifacts`, `usage` and workforce-event families.
- Role administration endpoints and a per-route authorization test suite.
- A migration runner with checksums, backup and restore, which must land before any
  non-loopback deployment.

**Exit criteria met so far**
- Every `/api/*` route resolves a principal; unauthenticated → `401`, wrong owner → `403`.
- Ownership tests: user A cannot read user B's thread; the owner can.
- Sessions, personal access tokens, revocation, password change and logout are covered by tests
  in `crates/hosts/phoenix-api/tests/identity.rs`.
- `phoenix auth init` claims pre-identity rows, so an existing installation is never orphaned.

---

### Phase 2 — Agent runtime parity: hooks, tools, providers, context  *(~5 weeks)*

**The core parity phase.** Alpha's `alpha/agents/` (45.9k LOC) + `alpha/runtime/` (34.3k LOC) +
`alpha/tools/` (31.6k LOC) + `alpha/models/` (11.8k LOC) + `alpha/context/` (799 LOC) ≈ 125k LOC.

**New crate `phoenix-pipeline`** — the Rust replacement for LangChain middleware.
```rust
pub trait ModelHook: Send + Sync {          // mirrors wrap_model_call
    fn name(&self) -> &str;
    async fn on_model_call(&self, ctx: &mut ModelCallCtx) -> Result<ModelOutcome>;
}
pub trait ToolHook: Send + Sync {            // mirrors wrap_tool_call
    fn name(&self) -> &str;
    async fn on_tool_call(&self, ctx: &mut ToolCallCtx) -> Result<ToolOutcome>;
}
pub trait LifecycleHook: Send + Sync { ... } // on_start / on_turn_end / on_teardown
```
- Ordered, config-gated registry; each hook declares `Phase` (Request / Model / Tool / Response /
  Cleanup) so ordering is deterministic and a hook can never run after the response is sealed.
- **Contract tests**: for each hook, a test that asserts it is invoked exactly once per phase, can
  veto, and that a panicking hook cannot corrupt run state (hooks return `Result`, never panic
  across the boundary).
- Port the Alpha hooks that carry real behaviour, in this order:
  1. `token_budget`, `token_usage`, `tool_output_budget` (budget enforcement — highest value)
  2. `tool_error_handling`, `tool_result_sanitization`, `tool_progress`, `tool_receipt`
  3. `llm_error_handling`, `llm_breaker_registry` (circuit breaker)
  4. `summarization`, `title`, `todo`
  5. `memory`, `l1_memory`, `prospective_memory`
  6. `skill_activation`, `skill_context`, `skill_tool_policy`
  7. `loop_detection`, `read_before_write`, `review_guard`, `input_sanitization`
  8. `grounding`, `citation_support`, `receipt_verification`
  9. `delegation_ledger`, `subagent_limit`, `fleet_stop`, `emergency`
  10. `trajectory`, `dynamic_context`, `durable_context`
  Deferred to Tier B: `system_message_coalescing`, `learning_fork`, `metacognitive`,
  `autonomous_command`, `hooks_bridge`, `configured_extensions`, `audit_context`.

**Tools** — expand `phoenix-tools` toward Alpha's ~140 builtins in tiers:
- Tier 1 (essential): `fs_read`, `fs_list_dir`, `fs_write`, `apply_patch`, `shell_exec`,
  `exec_command`, `write_stdin` *(exist)* + `web_fetch`, `web_search`, `json_query`, `text_process`,
  `math_eval`, `datetime_now`, `http_request`, `code_execute` (sandboxed), `notebook_edit`.
- Tier 2: `git_*` (status/diff/log/show/branch/commit), `file_search` (ripgrep), `todo_*`,
  `plan_*`, `skill_manage`, `mcp_call`, `memory_*`.
- Tier 3: `playwright_*`, `screenshot`, `pdf_*`, `csv_*`, `sqlite_*`, `chart_*`, `email_*`,
  `calendar_*`, `slack_*`.
- Implement Alpha's **tool groups**, **tool search** (deferred loading with semantic-ish ranking),
  and **tool output** caps (`tool_output` 9-key config) as first-class Phoenix features.

**Providers** — `phoenix-models` parity:
- Fallback chain (`FallbackChatModel` semantics) + failover + per-provider circuit breaker.
- **Cost governor**: `spend{mode, max_cost_usd_per_run, max_daily_cost_usd}` → Phoenix budget meters.
- **Model routing**: `model_routing{}` — category router, task router, workforce router.
- **Discovery** + free-gateway catalog; effort/reasoning-level translation.
- Provider-specific: Claude, OpenAI(+Codex), vLLM/MindIE/local, DeepSeek, MiMo, MiniMax, StepFun,
  Ollama, Gemini (**streaming currently missing in Phoenix — required**).

**Context engine** — new `phoenix-context` crate: Alpha's `alpha/context/` + `state/` (1.2k LOC):
context assembly, projection, retention, micro-compaction, watchdog, context-window budgeting.

**Runtime** — `phoenix-runtime` parity:
- **Checkpoint & resume** for consequential actions (Alpha's checkpointer contract → Phoenix
  `phoenix-runtime/src/checkpoint.rs`; channel mode full/delta, cache with TTL).
- Crash recovery already exists — extend to checkpoint restore.
- Resilience: retry with backoff, circuit breaker, budget, self-heal, watchdog, sentinel.
- Session store, side-effect ledger, `network_waits`.

**Evidence & verification** — new `phoenix-evidence`:
- Evidence records + candidates (`alpha/evidence/`), action ledger (`alpha/ledger/`), epistemic
  claims (`alpha/epistemics/`), critic pipeline (`alpha/critic/`), reproduction gates
  (`alpha/reproduction/`).
- Wire the *existing* Phoenix `verifying` park state to real evidence collectors, so tasks stop
  requiring manual resolve.

**Exit criteria**
- ≥ 40 builtin tools registered, grouped, deferred-loadable, schema-validated, policy-gated.
- 5 providers stream with fallback + breaker; Gemini streaming works.
- Checkpoint → resume round-trip proven for a tool-mutating run (test asserts no duplicate side
  effect).
- A run can be driven to `verified` by an evidence collector without an operator.
- 63-hook parity table in `docs/FEATURE_PARITY_MATRIX.md` shows ported/deferred per hook.

---

### Phase 3 — Workforce: bots, swarms, subagents, groups  *(~4 weeks)*

**New crate `phoenix-workforce`** (split out of `phoenix-orchestrator`).

**Bots** — Phoenix has the profile/lifecycle slice; Alpha has 51 bot routes. Port:
- `capabilities` GET/PUT — **declared capability/toolset enforcement** (the gap Phoenix's parity
  matrix explicitly calls out). Bot capabilities must *narrow* host permissions, never widen them.
- `model-config` GET/PUT/DELETE + `preview`; `soul/backfill`.
- `organization-chart` + `generate-org`; `clone` + `clone-engine`; `evolve`; `ensure`.
- `performance`, `smoke`, `work-discovery/match`, `match`, `route-task`, `select`.
- `quality-gate/verify`, `escalate`, `record-task`, `workflow`, `routines` (CRUD), `events`,
  `health/overview`, `departments`, `templates`, `working`.
- **Strategy modes**: Alpha's swarm `strategy` (goal_dag / sequential / concurrent / rearrange) must
  actually change dispatch behaviour, not just validate shape.
- **Reputation telemetry** + **memory scopes** per bot (Alpha's missing-in-Phoenix list).

**Swarms** — port remaining: `expand`, `replan`, `step`, `incidents`, `leader`, `memory`,
`messages`, `metrics`, `events/stream`, `governor/status`, `evaluate`, `run-async`, task
`claim`/`complete`, and **`synthesis/consensus` + aggregation reports** (explicitly missing today).
- Swarm budget meter must be a durable, cross-process meter (today it is in-process only).

**Subagents** — port the control plane: `control/adopt`, `control/promote`, `control/spawn`,
`control/{id}` GET, `cancel`, `checkpoint`, `heartbeat`, `replace`, `result`, plus `plan`,
`scenarios`, registry CRUD. This is where Alpha's `subagent_batches` (8 routes) and
`subagent_control` live — port as one surface, not two.

**Groups** — 70 routes; the largest single Tier-B block. Port in two waves:
- Wave 1 (core): CRUD, tree, roster/members, messages (+ reactions, pin, forward, read,
  readers, thread), presence, activity/heartbeat, claims, rules, links, goals, lifecycle, policy,
  events, search, clone/move/promote.
- Wave 2: attendance/roll_call, descendants/ancestors, typing, coordination claims, project-link,
  merge, subgroups, reconcile, runs, typing indicators.

**Message plane unification** — Alpha has *three* message planes: `message_agent` tool, group
messages, and IM channel messages. Phoenix has one. Design a single `phoenix-core::Message`
with `scope: Direct | Group | Swarm | Channel | Peer` and one delivery/ack state machine
(`unread|read|acked`) so Phase 6 channels reuse it rather than adding a fourth.

**Exit criteria**
- Bot capability enforcement proven: a bot declaring `tools = ["fs_read"]` cannot receive
  `shell_exec` even if the host allows it.
- Swarm synthesis produces a real aggregate report (not just a task-state dump).
- Group chat round-trip: create group → add members → post → react → read receipts.
- Subagent spawn → checkpoint → replace → collect works with the budget meter.

---

### Phase 4 — Workflow, project, and execution engines  *(~6 weeks)*

This is where the remaining *large* route blocks live. Port carefully — this is Alpha's most
over-engineered area, and a naive port will produce an unmaintainable Rust mess.

**New crate `phoenix-workflow`** — durable DAG engine (Alpha `alpha/workflow/`, 18.5k LOC, 50 routes):
- Plan graph + versioned plans + diff (`plans/{version}/diff`).
- Durable run engine: `step`, `resume`, `cancel`, `suspend`, `signals`, `sweep-waits`,
  `compensate`, `recover`, `replay`, `fork`, `patch`, `drift`, `report`, `history`, `events`
  (+ `events/durable`), `approvals/{node_id}`, `worktrees` (+ per-node release).
- Triggers: CRUD, `due`, `arm`, `disarm`, `fire`.
- Quarantine: list, detail, discard, replay.
- System surfaces: `system/durability`, `system/executors`, `system/registries`.
- `hydrate`, `simulate`, `turns`, `dynamic/execute|perceive` → Tier B unless a Tier-A workflow
  needs them.

**New crate `phoenix-project`** — Alpha `alpha/projects/` (6.0k LOC, 76 routes):
- Constitution, decisions, locks + lock-requests, handoffs, conflicts (+ detect/resolve),
  checkpoints (+ restore), epistemics/claims (+ evidence), crew, presence, phase, goals (+ node
  status, subgoals), context, state, memory (+ compact), events, completion-check, canary probe,
  AVO iterate/lineage, RSI status/cycle, self-config, perpetual (start/stop/heartbeat/consolidate/
  discover/goals), meta-compiler, trajectories (+ step/replay), war-room, benchmarks leaderboard.
- Most of this is **Tier B** — port the 30-route core first (CRUD, threads, agents, crew, goals,
  decisions, locks, handoffs, conflicts, checkpoints, epistemics, state, phase, presence).

**New crate `phoenix-completion`** — Alpha `alpha/completion/` (6.1k LOC, 27 routes): scope
contract → tasks → dispatch → gates → finalization, with reconciliation, recovery, scheduling,
budget, and per-scope evidence. Tier B.

**Tier-B engines (schedule after the above lands)**
- `alpha/mission` + `alpha/missions` (6.7k) → **APEX** self-directed goal sessions (37 routes):
  mode, invariants, goals, sessions, cycle, dispatch, steer, replan, verify, approvals.
- `alpha/company` + `alpha/company_os` (8.2k, 65 routes): archetypes, bootstrap, org, employees,
  kanban, attendance, production line, strategy replan, exec digest, KPIs, evolution journal.
- `alpha/enterprise` (2.2k, 24 routes): C-suite, hierarchy, departments, treasury, RFCs + debate
  + gate, missions pipeline, sprints, council releases.
- `alpha/arena` (5.5k, 13 routes): competitive tournament brackets, rubrics, judging.

**Exit criteria**
- A workflow plan runs to completion with a mid-run approval, a suspend/resume, a signal, and a
  compensating rollback — all persisted and replayable.
- A project can hold a lock, hand off to another agent, hit a conflict, resolve it, and checkpoint.
- 25+ new workflow routes and 30+ new project routes live, with contract tests.

---

### Phase 5 — Memory and knowledge  *(~3 weeks)*

**`phoenix-memory` → cognitive tiering** (Alpha `alpha/memory/`, 46.6k LOC, 29 routes):
- Tiers: episodic, semantic, procedural, working, affective, entities, narrative, prospective.
- Consolidation (scheduled + on-demand), recall composition, rerank, contrastive replay,
  Kibitzer, active memory, session search.
- **L1 pipeline** (Alpha `alpha/agents/memory/`): fact extraction, dedup, quota, provenance.
- Scopes: user / project / agent / global, with real isolation (currently only a local scope).
- Import/export, retention, redaction (Alpha `alpha/security/` memory redaction).
- Embeddings: wire a pluggable embedder + optional vector index behind the existing `Embedder`
  trait; record retrieval-quality benchmarks (not just "it returns rows").

**`phoenix-knowledge`** (new, Alpha `alpha/knowledge/` 1.8k + `alpha/learning/` 2.5k):
- Code index, knowledge graph, learning graph, reflection/review queue, reasoning bank
  (`alpha/reasoning_bank/`), narrative, insights/nudges.

**Backends**: implement a `MemoryBackend` trait with one native SQLite implementation. Optional
HTTP adapters for `mem0`/`openviking` only if a deployment needs them — do **not** port the 7
Python backends.

**Exit criteria**
- Write → retrieve → consolidate → recall round-trip across all 8 tiers with provenance.
- Two users' memories are provably isolated (cross-user retrieval returns nothing).
- A retrieval-quality benchmark file with before/after numbers, committed to the repo.

---

### Phase 6 — Protocols, skills, extensions, channels, integrations  *(~5 weeks)*

**MCP** — `phoenix-mcp` (355 LOC today) → Alpha `alpha/mcp/` (4.9k LOC):
- Client: session pool, tool cache, OAuth, interceptors, context headers, protocol-version
  negotiation, untrusted-server policy, per-tool routing.
- **UniversalMCPGateway** (host *and* client): JSON-RPC 2.0 for tools/resources/prompts;
  stdio / SSE / mTLS transports; `RoleTier` RBAC; secret scrubbing; semantic top-k tool index.
- Config routes: `/api/mcp/config` CRUD + per-server CRUD + cache reset (7 routes).

**A2A** — `phoenix-a2a` (1 LOC today) → Alpha `alpha/protocols/a2a.py`: agent cards, delegation,
task protocol, plus the `/.well-known/agent-card.json` + `agent.json` public routes.

**Skills** — `phoenix-skills` (195 LOC today) → Alpha `alpha/skills/` (11.3k LOC, 37 routes):
catalog/parser, authoring, installer, retrieval, **tiers** (load/graduate/quarantine), proposals +
approve/reject, curator run, graph, usage stats, pin/restore, export manifest, history/rollback,
**workshop evolution** (propose → evaluate → promote → rollback) + distill + publish, security
scanners, MCP-backed skills, tool policy + permissions.

**Extensions / Mod Kernel** — new `phoenix-extensions` (Alpha `alpha/mods/` 7.1k + `alpha/extensions/`
4.1k): ordered event middleware pipeline, sandboxed capability context, bindings, holds +
approve/reject, audit + export, chain, replay, preview, UI cards.

**Channels** — new `phoenix-channels` (Alpha `app/channels/` ~380 KB): 10 adapters — Feishu/Lark,
Slack, Telegram, WeChat, WeCom, DingTalk, Discord, Buzz, Signal, GitHub — plus the manager, message
bus, dedupe store, and run policy. This is the largest single *integration* cost; it is also the
most self-contained (each adapter is a narrow transport) — good parallel work for a second team.

**Peer network** — new `phoenix-peer` (Alpha `alpha/peer_network/` 5.5k LOC, 30 routes): discovery
(UDP/zeroconf), pairing, invites, transport, A2A, transcripts + analytics, rate limiting, GitHub
publish, and the `WS /api/peer-network/ws` socket.

**Browser / multimodal** — new `phoenix-browser` (CDP bridge, DOM snapshot, element table,
stealth, freshness) and `phoenix-multimodal` (voice WS, TTS/STT/OCR/image).

**Integrations** — GitHub App bridge + webhooks (`routers/github_webhooks.py`, currently
conditional-on-secret in Alpha), Lark broker.

**Exit criteria**
- A real MCP server is registered, its tools are discovered, ranked, and callable under the
  policy/approval pipeline.
- A skill is installed from a directory, graduated a tier, rolled back, and audited.
- One IM channel adapter (pick Telegram — simplest) receives a message and starts a run.
- `/.well-known/agent-card.json` and A2A delegation round-trip.

---

### Phase 7 — Governance, safety, evaluation, self-improvement  *(~4 weeks)*

**Safety** (`alpha/safety/` 8.7k): AST syntax guard, canary sandbox, comment guard, SSRF egress
policy, reversible delete, self-repo guard. Phoenix's `phoenix-security` + `phoenix-sandbox` are
already stronger on OS enforcement; this phase adds the *policy* layer on top.

**Authorization & policy** (`alpha/authz/` 1.1k, `alpha/policy/`, `alpha/guardrails/` 1.7k):
per-tool-call authorization decisions, tool filtering by server, config-compiled RBAC (Phase 1),
policy engine, approval workflows, command policy, middleware governance.

**Deliberation** (`alpha/deliberation/` 1.9k, `alpha/council/`): debate, adversary, council, MoA,
verifier, router. `phoenix-models` already has an `moa` stub — complete it.

**Arena** (`alpha/arena/` 5.5k), **Intelligence** (`alpha/intelligence/` 10.4k): expert fabric,
difficulty, curiosity, plasticity, regression, replay, paging, snapshots, journal, evidence
ledger, self-inventory, investigation.

**Capability honesty** (`alpha/capabilities/` 1.4k, 65 entries): a **capability registry** where
every capability declares `wired | stub | absent`, with a background audit that walks the Rust
source and reports which registered capabilities are actually reachable. Alpha's
`app/gateway/routers/capability_honesty.py` is exactly this; Phoenix has no equivalent and it
matters for a project this size.

**Self-improvement** — `alpha/rsi/` (12.8k), `alpha/evolution/` (8.4k),
`alpha/harness_improvement/` (6.7k), `alpha/metacompiler/` (1.7k), `alpha/selfrepair/`,
`alpha/perpetual/`: candidate generation → benchmark → gate → promote/rollback, update engine,
promptbreeder, protected paths, shadow mode, cooldown/budget, dynamic tool synthesis. Phoenix
already has a *versioned bot-soul proposal* slice — extend it to a general promotion pipeline.

**Self-evolution — IMPLEMENTED (native Rust subsystem).** `crates/plugins/learning/phoenix-evolution/`
delivers the candidate generation → benchmark → gate → promote/rollback pipeline natively,
ported from the Hermes Agent Self-Evolution reference (MIT, © 2026 Nous Research) and
adapted to Phoenix's provider, storage and configuration layers. It covers skill files,
tool descriptions and prompt sections; it generates candidates through a reflection over
the execution traces, measures every candidate against the same holdout split as the
baseline, rejects regressions and constraint violations, requires an explicit approval by
default, and keeps an append-only version history so a promotion is reversible. Generated
text is never executed, private session history is refused without an explicit
authorization, and the previous version is always kept. The full analysis, the
architecture, the migration record, the benchmark procedure, the security and rollback
notes, the feature-parity matrix and ADR-010 live in
`docs/research/hermes-self-evolution-analysis.md`,
`docs/architecture/self-evolution.md`,
`docs/implementation/self-evolution-migration.md`,
`docs/testing/self-evolution-benchmarks.md`,
`docs/security/self-evolution-security-and-rollback.md`,
`docs/self-evolution-feature-parity.md` and `docs/adr/ADR-010-native-self-evolution-subsystem.md`.

Still open in this area: the session-history dataset miner, multi-objective selection in
the loop itself, per-parameter tool descriptions, and a capability-honesty audit.

**Autonomy** (`app/gateway/autonomy/` 85 KB): loops + supervisor, sentinel (13 files), plan mode,
moderation, war rooms, supervision/watchdog/recovery, benchmarks, scorecard, grounding, research,
gro, commands (slash-command catalog + autonomous engine).

**Exit criteria**
- Capability honesty audit runs in CI and fails the build when a registered capability is a stub
  but claims `wired`.
- A self-improvement candidate can be generated, benchmarked, gated, promoted, and rolled back
  with a recorded evidence bundle.
- A deliberate policy violation is blocked and recorded in the audit log.

---

### Phase 8 — Production operations and the real frontend  *(~5 weeks)*

**Ops & observability**
- `phoenix-observability`: behaviour-trace substrate (config, events, taxonomy, spans, recorder,
  writer, redaction, contract, metrics bridge).
- Ops routes (13): status, version, runtime, readiness, metrics, resources, event-loop,
  integration-health, reliability, advice, context-windows, network (+ recheck).
- System monitor (6): vitals, capabilities, history, alerts, processes, network interfaces.
- Console (4), benchmarks (3), credentials (3), notifications (5), suggestions/input-polish (3),
  user profile (2), features, plugins.

**Compatibility routes**
- `POST /api/compat/openai/chat/completions` (OpenAI-compatible surface for existing clients).
- Assistants-compat (4), agent messages (5), uploads (4), feedback (6), artifacts (2),
  deliveries (7), side effects (4), jobs (5), MCP tasks (3), subagent batches (8),
  scheduled tasks (18), integrations (7).

**Frontend — the largest single deliverable left**
- New workspace `apps/web-ui/`: React 18 + Vite + TypeScript + TanStack Query, reusing Alpha's
  Next.js component logic where it ports cleanly. Rust serves the built assets from
  `phoenix-api` (embedded via `rust-embed`).
- Replace the 43 KB `apps/web/index.html` with the real app; keep the static page only as a
  fallback diagnostic view.
- Screens: chat/threads, run inspector, goals & task board, swarm/bot workforce, memory, skills,
  approvals, projects, channels, settings, diagnostics.
- **Alpha frontend parity is explicitly out of this plan's scope** (the user asked for backend);
  this phase builds the shell the backend needs, and full UI parity is a follow-on project.

**Exit criteria**
- OpenAI-compat chat completion works against a real provider and matches Alpha's shape.
- The React app is served by the Rust binary and drives the full Tier-A API surface.
- Metrics/readiness endpoints are scrapeable and a run can be traced end-to-end.

---

### Phase 9 — Hardening, conformance, release  *(~3 weeks)*

- **Conformance suite** (`phoenix-eval`): for every Tier-A route, a contract test that asserts
  status code, response schema, authorization behaviour, and error shape. This is the machine
  evidence that replaces "IN_PROGRESS" in the parity matrix.
- **Failure injection**: kill the process mid-run, mid-workflow, mid-batch; assert recovery.
- **Restart tests**: lease recovery, global concurrency across restarts, checkpoint resume,
  checkpointed swarm settlement.
- **Performance**: cold-start budget, p95 route latency, SQLite write amplification, memory
  ceiling under 100 concurrent runs. (Alpha has `benchmarks/cold_start` — port the harness.)
- **Threat model** + security review before any non-loopback deployment.
- **Alpha → Phoenix migration tool**: `phoenix migrate alpha --from <alpha_install>` imports
  projects, threads, messages, goals, tasks, bots, swarms, memories, and skills from Alpha's
  SQLite + `.alpha/` tree into Phoenix's schema.
- **Release checklist**, Windows packaging (installer), `phoenix.toml` reference docs.

**Exit criteria**
- 100% of Tier-A routes have passing conformance tests.
- A real Alpha install migrates into Phoenix and its threads still run.
- Parity matrix moves Tier A from `IN_PROGRESS` to `VERIFIED` with cited evidence.

---

## 5. Critical path and sequencing

```
Phase 0  contracts + api refactor
   │
Phase 1  identity/tenancy/config/migrations        ──┐  everything else needs a principal
   │                                                  │
Phase 2  pipeline + tools + providers + context  ◄───┤  the heart of agent parity
   │                                                  │
Phase 3  workforce (bots/swarms/subagents/groups)     │
   │                                                  │
Phase 4  workflow/project/completion  ◄──────────────┘
   │        │
Phase 5  memory/knowledge
   │
Phase 6  protocols/skills/extensions/channels
   │
Phase 7  governance/evals/self-improvement
   │
Phase 8  ops + frontend
   │
Phase 9  hardening/release
```

**Parallelisable tracks** (safe to run concurrently once Phase 1 lands):
- *Track A* — Phases 2 → 3 → 4 (agent runtime, workforce, engines)
- *Track B* — Phase 5 → 6 (memory, protocols, integrations)
- *Track C* — Phase 7 (governance) and Phase 8 ops/observability (mostly independent)

---

## 6. Risk register

| # | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| R1 | **LangChain/LangGraph semantics leak in.** A ported feature silently depends on middleware ordering or `DeltaChannel` behaviour. | High | Critical | ADR-001 + a `phoenix-pipeline` contract test per hook. No LangChain types may appear in `phoenix-*` public APIs (CI grep). |
| R2 | **Scope explosion.** 962 routes, 130 subpackages. | High | Critical | Tier A/B/C ledger with a hard rule: a route enters Tier A only with an owner and a test plan. Everything else is Tier B by default. |
| R3 | **Over-engineered Rust.** Faithful ports of Alpha's `alpha/` tree produce 300k+ LOC of unmaintainable Rust. | High | High | Port *contracts*, re-implement behaviour. Delete Alpha's duplication rather than transliterating it. |
| R4 | **Ownership retrofit breaks existing data.** Adding `owner_id` to 12 tables with live rows. | Medium | High | Backfill to the local operator; a dedicated migration with a rollback; test against a copy of a real DB. |
| R5 | **Multi-process correctness.** Leases, budget meters, and swarm settlement are currently in-process. | Medium | High | Phase 3 requires a *durable* budget meter; Phase 9 runs multi-worker restart tests. |
| R6 | **IM channel adapters are integration-heavy** (webhooks, signatures, per-provider quirks). | High | Medium | Isolate each adapter behind a trait; ship one (Telegram) as reference before the other 10. |
| R7 | **Config drift** — Phoenix's `phoenix.toml` vs Alpha's 79 config models. | Medium | Medium | The Alpha importer + a "known key" registry; unknown keys warn, never silently drop. |
| R8 | **Evidence/verification doesn't reach "verified"** — the single largest functional gap today (everything parks in `verifying`). | High | High | Phase 2 ships real evidence collectors; a run that produces a passing test report auto-verifies. |
| R9 | **Frontend stalls the whole program.** | Medium | Medium | Backend-first per the user's scope; Phase 8 ships a shell, not full UI parity. |
| R10 | **Alpha changes underneath us.** | Medium | Low | Freeze the Alpha reference at a commit; record it in the ledger header. |

---

## 7. Explicitly out of scope

- **Alpha frontend parity.** The request is backend. The React app in Phase 8 is a shell to exercise
  the API, not a UI reimplementation.
- **Full Codex/DeepSeek-Harness plugin ABI.** Phoenix's plugin kernel stays in-process and trusted;
  sandboxed third-party WASM/native loading is deferred (see `docs/PLUGIN_SYSTEM_RESEARCH.md`).
- **Arbitrary Python execution.** `phoenix-python` stays a placeholder; no REPL tool is exposed.
- **Postgres as a first-class backend.** SQLite only in this plan; the storage trait keeps the door
  open.
- **Mobile/desktop clients.** Out of scope.

---

## 8. First 10 working days

| Day | Task | Output | Status |
|---|---|---|---|
| 1 | Write ADR-001..008 | `docs/adr/` | todo |
| 1–2 | Extract the 962-route ledger from Alpha's `create_app()` | `contracts/alpha-parity.md` | **done** — generated by `scripts/alpha_route_parity.py` |
| 2 | Write the parity diff script; record the baseline | `scripts/alpha_route_parity.py` | **done** — baseline: 962 Alpha routes, 89 Phoenix routes, 43 covered (4.5%) |
| 3 | Split `phoenix-api/src/lib.rs` into `routes/` + `state.rs` | 12 route modules, no behaviour change | **partial** — `routes/auth.rs` + `routes/mod.rs` exist; the rest of the split is still open |
| 4 | Introduce `AppState`; add a `Principal` placeholder extractor | `phoenix-api/src/state.rs` | **done** — `AppState` is public with an `auth` service; `Principal` and `RequireAuth` extractors are in `lib.rs` |
| 4–5 | `phoenix-identity` skeleton: `Principal`, `Permission`, `AuthContext` | new crate | **done** — `crates/compat/security/phoenix-identity/` with principals, RBAC, Argon2id and signed tokens |
| 6 | Migration `0013_identity.sql` + `0014_owner_scope.sql`; migration runner with backups | `phoenix migrate` | **partial** — both migrations exist and are applied by the existing runner; checksums, backups and an explicit `phoenix migrate` command are still open |
| 7 | `phoenix-config`: Alpha `config.yaml` importer (v63/v66 union) | `phoenix config import` | todo |
| 8 | `/api/v1/auth/*` routes; `require_permission` extractor | 13 auth routes | **done** — 14 method+path pairs, including `/api/user-profile` |
| 9 | Ownership test suite (A cannot touch B) | `phoenix-api` integration tests | **done** — `crates/hosts/phoenix-api/tests/identity.rs` (8 tests) plus 6 storage ownership tests |
| 10 | `phoenix-pipeline` skeleton: `ModelHook`/`ToolHook`/`LifecycleHook` + registry + 3 hooks | new crate, contract tests green | todo |

**Definition of "done" for any phase:** implementation + contract tests + conformance evidence +
`FEATURE_PARITY_MATRIX.md` and `KNOWN_ISSUES.md` updated + a `cargo test --workspace` green build.
No phase is complete on compilation alone.

---

## 9. Evidence sources

- Alpha source: `C:\Users\PREM KUMAR\Videos\alpha\backend` (app/ 198 modules, packages/harness/alpha/
  2,138 modules, packages/extension-api/ 10 modules).
- Route count derived by booting `create_app()` (`backend/app/gateway/app.py:1033`) and walking
  `app.routes` — authoritative, includes prefixes and path params. Conditional mounts
  (`/api/graph/*`, `/api/webhooks/github`) are not mounted by default and are excluded from the 962.
- Phoenix current surface: `crates/hosts/phoenix-api/src/lib.rs` + `crates/hosts/phoenix-api/src/workforce.rs` —
  **62 registered route paths / 75 method+path pairs** — and the 12 SQL migrations in `migrations/`.
- Phoenix status documents: `docs/FEATURE_PARITY_MATRIX.md`, `docs/IMPLEMENTATION_ROADMAP.md`,
  `docs/ALPHA_BACKEND_ANALYSIS.md`, `docs/KNOWN_ISSUES.md`, `docs/ROOT_PROMPT_ACCEPTANCE.md`.
