# End-to-End Agent Hardening — Findings Log

Branch: `feature/agent-e2e` (worktree `.worktrees/agent-e2e`, created from `main` @ 432d1fb).
Goal: the full AI agent works end to end — frontend → Rust API → agent loop → LLM provider → SurrealDB — at production quality.

This log is updated as work progresses. Newest entries at the bottom.

---

## Phase 0 — Recon (2026-10-24)

### Architecture discovered

**Server**: `phoenix serve` (default command of the `phoenix` binary, `crates/hosts/phoenix-cli/src/main.rs:62`, `crates/hosts/phoenix-cli/src/serve.rs:12`). Binds loopback only; default `127.0.0.1:8181`. Config from `phoenix.toml` (`PHOENIX_CONFIG` env or CWD).

**The core gap**: `serve.rs:13-22` hard-refuses `database.engine = "surreal"`. The SurrealDB adapter layer is complete for 18 repository contracts (`SurrealRepositories`, `crates/platform/storage/phoenix-storage-surrealdb/src/runtime.rs:34-143`), and the API was explicitly designed with injection seams for it (`Extras`, `crates/hosts/phoenix-api/src/lib.rs:322-362`) — but nothing wires them together in the serving path. Everything runs on SQLite today.

**Seam coverage (handler-level fallbacks already exist)**:
- `conversation_repository` — threads/transcripts; used by `create_thread`/`add_message`/`stream_message` + `AgentRunner::with_conversation_repository` (`lib.rs:607-609`). Per-principal scoping via `scoped_to()` (Surreal impls exist for conversation/run/task/memory).
- `task_repository` — tasks **and goals** (`list_goals`/`insert_goal`/`get_goal` are on the `TaskRepository` trait) — goals+tasks move together.
- `run_repository`, `memory_repository`, `tool_ledger_repository`, `approval_repository`, `usage_repository`, `audit_repository`, `scheduled_job_repository`, `identity_repository`, `ownership_repository`, `session_search_repository`, `context_window_repository`, `goal_contract_repository`, `automations`.
- Default owner in single-operator (auth off) mode: `"local-user"` (`memory_owner_for_principal`, `lib.rs:198-206`).

**Surreal engine** (`crates/platform/storage/phoenix-storage-surrealdb`): surrealdb crate 3.3.4, features `kv-surrealkv` (embedded dir), `kv-mem`, `protocol-ws` (remote server). Schema applied idempotently on open (SCHEMAFULL tables, HNSW vector index dim 384, full-text analyzer, changefeeds). Config: `[database.surreal]` `namespace`/`database`/`path` (embedded) XOR `endpoint` (ws) + `username`/`password`.

**Still SQLite-only** (documented limitation of this pass):
- Workforce/bots/swarms routes (`crates/hosts/phoenix-api/src/workforce.rs` — 20+ direct `state.store` calls, no seam; `SwarmRepository` has no Surreal impl).
- Inherent `Store` surfaces beyond the traits: boards, brain, epistemic, cron, queue, war rooms, projects, etc.
- `phoenix exec` CLI gate (exec.rs:364) — separate path, stays SQLite.

**LLM providers** (`crates/plugins/models/phoenix-models`): open_ai_compatible, anthropic, gemini, ollama. `[[providers]]` needs `enabled = true`. Keys resolve from `env:NAME`. Local probe: no Ollama (port 11434 dead; `ANTHROPIC_BASE_URL` points there but nothing listens), **OpenRouter reachable and key present (`OPENROUTER_API_KEY`)** → use `kind = "open_ai_compatible"`, `base_url = "https://openrouter.ai/api/v1"`.

**Frontends**: `apps/frontend` = Next.js operator UI on port 3000, talks to the backend through a server-side relay (`apps/frontend/src/app/api/[...path]/route.ts` → `PHOENIX_API_URL`, default `http://127.0.0.1:8181`). `apps/web` = light Vite UI served by the Rust server at `/` (needs `vite build` → `apps/web/dist`). `scripts/dev-web.ps1` runs both.

**Health**: `/api/health`, `/api/ready` check `store.health_check()` (SQLite). With Surreal primary, these must also probe the Surreal engine (planned: `Extras.health_probe`).

### Carried-over WIP patch (uncommitted on main)
- `bot_repository.rs`: `patch_bot` rewritten from raw `BEGIN TRANSACTION` string (unsupported in surrealdb 3.x multi-statement `execute_with`) to the SDK `engine().transaction(...)` closure API.
- `approval_repository.rs` test: approval must be decided before consume — test fixture now approves first.
- Status: pending `cargo test -p phoenix-storage-surrealdb` validation in this branch.

---

## Phase 1 — Wiring plan (in progress)

1. `serve.rs`: replace the engine gate with a hybrid runtime — when `database.engine = "surreal"`, open `SurrealRepositories` (embedded path from `[database.surreal]`) bound to the single-operator owner `"local-user"`, keep the SQLite `Store` open for the un-ported inherent surfaces, and inject every available seam into `Extras`.
2. Health/ready probes gain an optional engine probe so a dead Surreal engine turns readiness 503.
3. Automations service + task scheduler get the Surreal repositories (both already accept injectable repositories).
4. Config/docs: update `phoenix.toml.example` + README + `docs/SURREALDB_LOCAL_SETUP.md` to reflect the supported hybrid runtime.
5. Validate: `cargo test -p phoenix-storage-surrealdb`, then run the server on Surreal and drive the E2E chat loop with a real provider (OpenRouter).

## Phase 1 — Implementation (2026-10-24)

**Code changes (branch `feature/agent-e2e`)**:

1. `crates/hosts/phoenix-api/src/lib.rs`:
   - New `HealthProbe` trait (`check() -> BoxFuture<Result<(), String>>`); `Extras.health_probe` + `AppState.health_probe` fields (derives keep existing constructors compatible); `/api/health` and `/api/ready` call the probe first and answer 503 on failure.
2. `crates/hosts/phoenix-cli/src/serve.rs`:
   - The `engine = "surreal"` hard gate is gone. Surreal mode opens `SurrealRepositories::open(SurrealConfig::from_phoenix_database(...), "local-user")` and logs the endpoint/namespace/database.
   - All repository locals (memory, tasks, runs, tool ledger, usage, audit, approvals, scheduled jobs, automations) select the Surreal adapter when present, SQLite `Store` otherwise.
   - `Extras` injection now carries conversations, session search, context windows, goal contracts, identity, ownership, plus the health probe (`SurrealHealthProbe` wrapping `SurrealEngine::health_check`).
   - Startup reconciliation for Surreal runs: `reconcile_interrupted_runs` marks non-terminal runs as Cancelled (if cancellation was requested) or Failed (`interrupted` classification) through the `RunRepository` contract. Note: the SQLite path additionally recognizes *resumable* root chats; the Surreal path does not yet (documented gap).
   - The subagent `AgentRunner` gets the same Surreal repository overrides as the API runner (conversations, runs, tasks, tool ledger).
3. `crates/hosts/phoenix-cli/src/migrate_surreal.rs` (new): `phoenix migrate-surreal` — copies the SQLite file into the configured SurrealDB engine via the already-implemented `migrate_sqlite()`, printing moved/archived/skipped tables. Wired into `cli.rs` + `main.rs`.
4. `phoenix.toml.example`: `[database] engine` comment rewritten to document the SurrealDB hybrid runtime and the cutover command.

**Runtime setup**: `runs/e2e/phoenix.toml` (gitignored dir) — engine=surreal, embedded SurrealKV at `runs/e2e/phoenix.surrealdb`, OpenRouter provider (`openai/gpt-4o-mini`, key from `OPENROUTER_API_KEY` env), auth off, port 8181. A repo-level smoke script now covers the loop: `scripts/e2e-smoke.sh`.

## Phase 2 — Frontend findings + fixes (2026-10-24)

**Frontend landscape** (from the exploration agent):

- `apps/frontend` — Next.js 15 operator UI on :3000. Talks to the backend ONLY through a server-side relay (`src/app/api/[...path]/route.ts` → `PHOENIX_API_URL`, default `http://127.0.0.1:8181`), which translates ~167 paths and answers 501 for 158 unimplemented Alpha-era surfaces. Chat: `POST /threads` (lazy create) → `POST /threads/{id}/runs/stream` (LangGraph-style body) → SSE frames `metadata`/`messages/partial`/`end`; reconnect via `GET /threads/{id}/runs/{run}/join`. Auth rides cookies/CSRF through the relay.
- `apps/web` — the UI served by the Rust server at `/` from `apps/web/dist` (embedded `fallback.html` when unbuilt). Plain-JS workspace UI with the correct runtime contract (`POST /api/threads/{id}/runs` + `GET /api/runs/{id}/chat/events/stream`, approvals, workforce, automations, memory panels) + a secondary React app (`src/`).

**Bugs found and fixed:**

1. **`apps/web/index.html` was a two-document merge artifact** — a complete workspace document (lines 1–83) followed by a second `<head>/<body>` appending the React mount. Nothing copied `workspace.js`/`workspace.css` into `dist/assets`, so the built page was a broken mix.
   Fix: `index.html` now holds only the workspace document; the React mount moved to a new `react.html` entry; `workspace.js`/`workspace.css`/`browser-client.mjs` moved into `public/assets/` (Vite copies them verbatim); `vite.config.ts` builds both entries; `browser-client.test.mjs` import updated. `npm run build` now produces a complete `dist/` (verified: index.html, react.html, assets/workspace.js|.css, browser-client.mjs, React bundle).
2. **React Chat page parsed the wrong SSE casing** (`TextDelta`/`ToolCallStarted` PascalCase wrappers, but the runtime emits `{"type":"text_delta",...}` snake_case per `AgentStreamEvent`) — live deltas and run-id never rendered. Fixed the `StreamEvent` interface + dispatch in `src/pages/Chat.tsx`.
3. **Operator UI Stop button 501**: `cancelRun` posts `/api/threads/{t}/runs/{r}/cancel` but the runtime only served `/api/runs/{run_id}/cancel`. Added the thread-scoped route `POST /api/threads/{thread_id}/runs/{run_id}/cancel` (`cancel_thread_run`) — it verifies the run belongs to the thread (404 otherwise) through the scoped run repository, then requests cancellation.
4. **README stale claim** "The browser UI still uses the non-streaming route" — updated, along with the SurrealDB status paragraph ("SQLite remains the primary database… `phoenix serve` rejects `database.engine = surreal`") which now describes the hybrid runtime.

**Other notes:** `apps/frontend/playwright.real-backend.config.ts` targets a non-existent Python replay gateway (Alpha leftover) — not run. `.env.example` is Alpha-era; the relay only needs `PHOENIX_API_URL`/`PHOENIX_API_TOKEN`.

**Validation state:**
- `cargo check` of `phoenix-storage-surrealdb`, `phoenix-api`, `phoenix-cli`: clean after fixing (a) the WIP patch's `updated.event_seq` (field added to `BotRecord`, set to 1 on create, schema default 0), (b) missing `value` import in the approval test module, (c) the `router()` constructor's Extras literal, (d) pre-existing `tests/backup.rs` `ThreadRecord` initializer missing `history_seq`.
- Test suite run re-attempted after a foreign `rustc` crash (STATUS_STACK_BUFFER_OVERRUN on the windows-gnu toolchain) and target-dir contention with other cargo processes ("crate X required to be available in rlib format" artifacts).

## Phase 3 — Build environment constraints (2026-10-24, ~07:30)

The dev machine has **5.9 GB RAM** and this session shares it with several other
concurrent agent/build sessions (5+ cargo trees observed). Consequences:

- Concurrent cargo builds on the shared target dir exhaust RAM (0 GB free), swap-thrash, and produce corrupted artifacts ("required to be available in rlib format") and one `rustc` crash (STATUS_STACK_BUFFER_OVERRUN, `tests/migration.rs`).
- Recovery applied: surgically `cargo clean`-ed the corrupted crate set (`phoenix-storage-surrealdb`, `geo`, `reblessive`, `surrealdb-core`, `surrealdb-runtime`, `surrealdb-syn`, `fastnum`, `aws-lc-rs`, `lindera-dictionary`, `rkyv`, `ntapi`, `half`, `strsim`, `heapless`, `deunicode`, `tower-http` — 686 files / 7.8 GB), killed our own wedged build tree, and switched to strictly sequential, low-parallelism builds (`-j 2`).
- Operational rule for this machine: **one cargo at a time, `-j 2` max** while other sessions build.

## Phase 4 — E2E green (2026-10-24, ~15:45)

**`scripts/e2e-smoke.sh`: 17/17 PASS** against a live server running
`database.engine = "surreal"` (embedded SurrealKV at `runs/e2e/phoenix.surrealdb`)
with a real LLM provider (OpenRouter):

- Probes (live/ready — ready includes the SurrealDB `HealthProbe`), model catalog
- Thread creation; full streamed agent turn (`started` → `context_fragments` →
  `text_delta`s → `completed`) through the provider
- Transcript persistence (via the SurrealDB conversation seam), run journal
- Memory write (SurrealDB memory store), goal + task creation (SurrealDB task seam)
- Thread-scoped cancel; served workspace UI at `/` + assets

**Data-path proof**: during the run, `runs/e2e/phoenix.db` (SQLite) stayed at its
startup size with an mtime before any chat, while `runs/e2e/phoenix.surrealdb`
grew to 1.4 MB — threads, transcripts, runs, memory and goals all live in SurrealDB.

**Bugs found and fixed on the way to green:**

1. **Stack overflow at startup on Windows** (twice): (a) applying the SurrealDB
   schema overflowed the OS main-thread stack — `SurrealEngine::open` now runs the
   open+schema sequence on a dedicated 64 MB-stack thread; (b) ordinary SurrealDB
   queries from the command flow overflowed the main thread as well — the CLI now
   runs its future on a dedicated 32 MB-stack thread (`phoenix-command`) and sizes
   the tokio worker threads the same (`thread_stack_size(32 MB)` in a custom
   multi-thread runtime, replacing `#[tokio::main]`). Debug builds recurse deeply;
   release builds are much lighter, but the CLI fix applies to both.
2. **Local unauthenticated mode had no principal** (pre-existing, also affects
   SQLite): with `[auth] enabled = false` and no static token, requests stayed
   anonymous, so every route with an explicit RBAC check — `POST
   /threads/{id}/runs/stream` among them — always answered 403. The middleware now
   upgrades an unauthenticated principal to the local service principal in that
   mode (it holds every role, stays resource-owner-less, so memory stays scoped to
   the single local owner). This is what makes the operator UI's streaming chat
   work against a default local server.
3. **Provider base_url contract**: the OpenAI-compatible adapter appends
   `/v1/chat/completions` to `base_url`, so an OpenRouter entry must be
   `base_url = "https://openrouter.ai/api"` (no `/v1`). Documented in the config.
   Also: `openai/gpt-4o-mini` no longer exists on OpenRouter; the E2E config uses
   `nvidia/nemotron-3.5-lightning:free` with `max_output_tokens = 1024` to fit the
   free-tier per-request budget.

**Operator UI relay**: `apps/frontend` dev server compiles and starts (Next 15.5,
ready in ~33 s) and its relay targets `PHOENIX_API_URL` (default `127.0.0.1:8181`).
**Verified live**: `GET http://localhost:3000/api/threads?limit=2` → HTTP 200,
returning the SurrealDB-resident threads translated into the UI's envelope
(`{"threads":[{thread_id,title,created_at,updated_at}, …]}`) — the full chain
browser → relay (server-side Node) → Rust API → SurrealDB is connected. Cold
compilation of the catch-all route on this 5.9 GB machine took ~11 minutes under
concurrent builds; warm responses are fast.

**Known Surreal-mode limitations (documented)**:
- Workforce bots/swarms, session peer registry, routing decisions, projects, boards: still SQLite (`SwarmRepository` has no Surreal adapter; workforce routes have no seam).
- Resumable-run detection and the agent-side goal-loop linkage (`active_goal_loop` reads SQLite) are SQLite-path features.
- `phoenix exec` CLI keeps its SQLite-only gate.
- With `[letta] enabled` + a local Surreal path, letta opens a second engine on the same directory; it degrades gracefully (warning + unavailable routes) if the lock fails.
