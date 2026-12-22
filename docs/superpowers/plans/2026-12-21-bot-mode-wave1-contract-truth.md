# Bot mode Wave 1 - contract truth - Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make every existing bot-mode feature true, owned and proved: one bot API authority, principal-scoped access, no fake-success routes, a persistent learning ledger and an honest nine-tab hub.

**Architecture:** The `phoenix.bot.core` plugin becomes the single authority for bot resources; host `/api/bots` handlers delegate to `BotService`. Every bot route resolves a `Principal` and scopes reads/writes. Bot learning moves from a process-local `Mutex<HubState>` into SurrealDB repositories. Frontend panels read real routes or say "not reported" - never placeholders.

**Tech Stack:** Rust (axum, plugin host/SDK), SurrealDB over the external service, TypeScript/React frontend, PowerShell test harness.

**Spec:** `docs/superpowers/specs/2026-12-21-bot-mode-advanced-design.md` (Wave 1, section 9)

## Global Constraints

- External SurrealDB only; never embedded storage (`kv-mem`, `kv-surrealkv`, `mem://`, local files).
- Plugin-only backend feature architecture: bot behavior in plugin crates; the host composes and routes.
- No new `#[allow]`/`#[expect]`, no `unsafe`, no weakened or skipped tests. No `unwrap`/`expect`/`panic!` in production paths.
- `CARGO_TARGET_DIR=C:\phx-t`; one Cargo command at a time; `-j 1`; every Cargo command goes through the slot lock (below).
- DB-backed tests only through `powershell/tests/Run-IsolatedDbTests.ps1` against the isolated store on `127.0.0.1:18000`; never the live store (`ws://127.0.0.1:8000`).
- `phoenix.toml`, `.env`, `operator.toml` are operator-owned: propose patches, never edit.
- Work happens in one clean worktree at HEAD. Preserve other lanes' uncommitted work.
- **No commits and no pushes.** Handoff means: files changed + gate evidence, left in the worktree.
- Every task starts by reading the referenced existing code and pinning the exact signature/pattern before editing.

## Slot lock protocol (Cargo and the isolated store)

Cargo target dir and the isolated SurrealDB store are shared resources. Before ANY `cargo` command:

```powershell
$lock = "C:\phx-t\.cargo-slot"
while (-not (New-Item -ItemType Directory -Path $lock -ErrorAction SilentlyContinue)) { Start-Sleep -Seconds 20 }
try { <cargo command> } finally { Remove-Item $lock -Recurse -Force }
```

The isolated DB store additionally requires `C:\phx-t\.db-slot` held for the whole `Run-IsolatedDbTests.ps1` run. If a lock is held more than 30 minutes, report it - never delete someone else's lock.

## Review Focus

1. **A bot route addressed with another principal's bot id** - must refuse (404/403), never leak the bot or its data.
2. **A memory scope variant (`project:<id>`, `shared:<name>`) silently downgraded to `workspace`** - the codeword test must prove the actual variant.
3. **A restart between a learning proposal and its promotion** - the ledger must survive process restart.
4. **A stale settings/revision version on write** - must return a conflict, not last-write-wins.
5. **An API failure rendered as empty data in a bot panel** - the panel must show the failure, not "nothing here".

Each gets a test in the owning task below.

## Parallel lane map (exclusive write paths)

| Lane | Owns (write) | Never touches |
|---|---|---|
| A - API authority + ownership | `phoenix-bot/src/api/**`, `phoenix-bot/src/services/**`, `phoenix-bot/src/storage/{repository,surrealdb}.rs`, bot sections of `phoenix-api-company-workforce/src/workforce.rs`, `frontend/src/lib/{bots,bot-detail}.ts` | migrations, other lanes' test files |
| B - fake routes + learning | bot verbs in `company_workforce.rs`, `phoenix-bot/src/learning/**` (new), `phoenix-api-evolution/src/evolution/bot_learning.rs` | migrations (integrator owns), Lane A files |
| C - frontend honesty | `frontend/src/components/bots/**`, `chat-shell/Bot*`, `frontend/src/lib/bot-*.ts` (except A's two), `frontend/tests/unit/**` | `lib/bots.ts`, `lib/bot-detail.ts` |
| D - verification | `crates/hosts/phoenix-api/tests/bot_*.rs` (new files only) | production code |
| Integrator (lead) | migrations, shared contracts, `Cargo.lock`, queue docs, final gates | lanes' files while they run |

Rules: one owner per file; a lane needing another's file stops and reports; Cargo serialized by the slot lock; the isolated store by the DB slot; max 4 lanes at once.

---

### Task 0: Baseline record and queue reconciliation

**Files:**
- Modify: `PHOENIX_BOT_MODE_ADVANCED_PLAN.md` (queue authority section; mark superseded scheme pointers)
- Create: `docs/superpowers/plans/2026-12-21-bot-mode-wave1-baseline.md` (evidence log)

**Interfaces:**
- Consumes: nothing.
- Produces: the baseline revision, gate exit codes and the reconciled ID map every later task cites.

- [ ] **Step 1: Record the baseline**

Run (in the worktree): `git rev-parse HEAD`, `git status --short`.
Expected: exact SHA and the list of pre-existing edits; save both to the baseline log.

- [ ] **Step 2: Run the current gates serially**

Run: `$env:CARGO_BUILD_WARNINGS="deny"; cargo check --workspace --all-targets --locked -j 1`
Expected: exit code recorded (0 expected); if non-zero, the existing failures are recorded as pre-existing and not fixed in this plan.

- [ ] **Step 3: Reconcile IDs**

Map every BOT-*, BI-*, V-*, H2-*, TRU2-* row that touches bot mode into one table (id, class, state, owner lane in this plan). Old scheme pointers are marked "superseded by design 2026-12-21" - never deleted.

---

### Task 1: Principal extraction on the bot plugin router

**Files:**
- Modify: `crates/plugins/work/phoenix-bot/src/api/router.rs`, `crates/plugins/work/phoenix-bot/src/api/handlers.rs`
- Test: `crates/plugins/work/phoenix-bot/src/api/handlers.rs` (inline) and `crates/hosts/phoenix-api/tests/bot_ownership_integration.rs` (new)

**Interfaces:**
- Consumes: the existing `Principal` extractor pattern used by the memory/inbox handlers in `crates/hosts/phoenix-api-company-workforce/src/workforce.rs` (around the memory route at line 2082). Read it first and reuse the same type and auth path - do not invent a second identity mechanism.
- Produces: every handler in the plugin router receives an authenticated `Principal`; unauthenticated requests are refused before the service call.

- [ ] **Step 1: Read the existing pattern**

Read `workforce.rs` memory/inbox handlers and the principal type in `crates/platform/security/phoenix-security/src/identity/principal.rs`. Write down the exact extractor and error type in the task handoff.

- [ ] **Step 2: Write the failing tests**

In `bot_ownership_integration.rs`, using the same isolated-store fixture as `bot_isolation_suite.rs`:
- `bot_plugin_route_without_principal_is_refused` - request with no auth -> refusal, no bot list.
- `bot_plugin_list_scoped_to_principal` - two principals each create a bot; each list returns only its own.
- `bot_plugin_patch_other_principals_bot_is_refused` - principal B PATCHes A's bot -> 404/403, and A's bot is unchanged.

- [ ] **Step 3: Run the tests and confirm they fail**

Run through the slot lock:
`cargo test -p phoenix-api --test bot_ownership_integration -j 1`
Expected: FAIL (no principal extraction; unscoped list).

- [ ] **Step 4: Implement**

Add the `Principal` extractor to the plugin router exactly as the host router uses it. Handlers pass the principal into `BotService`. No handler may default to a literal `"operator"` identity.

- [ ] **Step 5: Re-run and confirm pass**

Same command. Expected: 3 passing. Record the count.

---

### Task 2: Ownership scoping in the repository and service

**Files:**
- Modify: `crates/plugins/work/phoenix-bot/src/storage/repository.rs`, `crates/plugins/work/phoenix-bot/src/storage/surrealdb.rs`, `crates/plugins/work/phoenix-bot/src/services/bot_service.rs`
- Test: `crates/hosts/phoenix-api/tests/bot_ownership_integration.rs`

**Interfaces:**
- Consumes: `Principal` from Task 1.
- Produces: every repository read/update/delete takes an owner scope; `BotService` methods are owner-scoped. Exact trait method shapes are decided after reading the existing `BotProfileRepository` trait - extend it, do not fork it.

- [ ] **Step 1: Write the failing tests**

- `bot_get_other_principals_bot_is_not_found`
- `bot_delete_other_principals_bot_is_refused_and_row_survives`
- `bot_settings_write_other_principals_bot_is_refused`
- `bot_inbox_read_other_principals_bot_is_refused`

- [ ] **Step 2: Run and confirm fail** - `cargo test -p phoenix-api --test bot_ownership_integration -j 1` (slot lock). Expected: FAIL.

- [ ] **Step 3: Implement owner scoping** in the Surreal query filters (owner/principal column already present on bot rows - confirm before adding a field) and thread the principal through `BotService`.

- [ ] **Step 4: Re-run and confirm pass** - 7 passing total in the file.

---

### Task 3: No fake success - bot verbs

**Files:**
- Modify: `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs` (bot verb handlers around lines 2177-2301, 2770), `crates/plugins/work/phoenix-bot/src/services/bot_service.rs`
- Test: `crates/hosts/phoenix-api/tests/bot_verbs_integration.rs` (new)

**Interfaces:**
- Consumes: `BotService` lifecycle verbs from the existing bot domain (`BotVerb`, `transition_plan`).
- Produces: each verb either performs and persists its action, or returns a typed refusal naming why. Decision per verb, fixed here: `soul/backfill` performs the write it computes; `clone-engine` performs a real clone through the lifecycle clone path; `generate-org` returns a typed "not supported" refusal (no consumer); `route-task`, `record-task`, `workflow`, `handoff` are audited first (Step 1) and removed if no frontend/CLI consumer, otherwise implemented.

- [ ] **Step 1: Audit consumers**

Search `frontend/src`, `crates/hosts`, `crates/plugins` for each route path. Record every caller in the handoff. A route with no caller is removed; one with a caller is implemented.

- [ ] **Step 2: Write the failing tests**

- `soul_backfill_persists_the_soul` - call verb, reload bot, assert soul changed.
- `clone_engine_creates_an_independent_bot` - call, assert a second bot row with its own settings.
- `generate_org_is_an_explicit_refusal` - assert typed refusal, not `"created": false` success.
- one test per removed route: `route_is_gone` (404).

- [ ] **Step 3: Run and confirm fail** - `cargo test -p phoenix-api --test bot_verbs_integration -j 1`.

- [ ] **Step 4: Implement or remove each verb.**

- [ ] **Step 5: Re-run and confirm pass.** Record counts.

---

### Task 4: Persistent learning ledger

**Files:**
- Create: `crates/plugins/work/phoenix-bot/src/learning/mod.rs`, `.../learning/repository.rs`, `.../learning/surrealdb.rs`
- Modify: `crates/plugins/work/phoenix-bot/src/lib.rs` (register), `crates/hosts/phoenix-api-evolution/src/evolution/bot_learning.rs` (delegate to the repository-backed service)
- Modify: `crates/hosts/phoenix-api-evolution/tests/bot_learning_routes.rs`
- Migration: **integrator-owned** - the lane proposes the SurrealQL schema in its handoff; the integrator adds the next numbered migration under `crates/platform/storage/phoenix-storage-schema/migrations/`.

**Interfaces:**
- Consumes: the existing learning domain types in `bot_learning.rs` (`HubState` shapes: proposals, revisions, timeline).
- Produces: `BotLearningRepository` with create/list/get/update per bot scope; `BotLearningHub` keeps its public API but reads/writes through the repository.

- [ ] **Step 1: Write the failing tests**

- `learning_proposal_survives_a_new_service_instance` - create proposal, drop the service, build a new one against the same isolated store, read it back.
- `learning_is_isolated_between_bots` - A's proposal is absent for B (extend the existing cross-bot test).
- `promote_without_evaluate_is_refused_with_reason`.

- [ ] **Step 2: Run and confirm fail** - `cargo test -p phoenix-api-evolution --test bot_learning_routes -j 1` (DB slot + cargo slot).

- [ ] **Step 3: Implement the repository and delegate.** Keep the public route shapes unchanged.

- [ ] **Step 4: Re-run and confirm pass.** Record counts.

---

### Task 5: Honest bot hub - real data or "not reported"

**Files:**
- Modify: `frontend/src/components/bots/BotDetailView.tsx`, `BotAccessTab.tsx`, `BotScreenPanel.tsx`, `BotLogsPanel.tsx`, `frontend/src/lib/bot-logs.ts`
- Test: `frontend/tests/unit/bot-detail-honesty.test.mjs` (new)

**Interfaces:**
- Consumes: existing API clients. Where a route does not exist yet (sandbox policy detail, channel bindings, logs), the panel renders an explicit "not available yet" state with the reason - no hardcoded `null` rows pretending to be data.
- Produces: no placeholder control in the nine tabs.

- [ ] **Step 1: Write the failing tests**

- `ownership_rows_show_not_reported_not_null`
- `plugins_catalog_failure_shows_the_error`
- `logs_panel_disabled_when_route_is_absent`
- `swarm_membership_not_reported_when_unread`

- [ ] **Step 2: Run and confirm fail** - `bun test frontend/tests/unit/bot-detail-honesty.test.mjs` (or the repo's frontend test command; confirm in `frontend/package.json`).

- [ ] **Step 3: Implement** the honest states and wire any route that already exists (learning ledger read from Task 4's route, etc.).

- [ ] **Step 4: Re-run and confirm pass.**

---

### Task 6: Frontend cleanup - dead code, swallowed errors, unchecked casts

**Files:**
- Delete: `frontend/src/components/bots/ActiveBotPicker.tsx` (no importer)
- Modify: `frontend/src/components/bots/BotDetailView.tsx` (event-poll catch), `frontend/src/lib/bots.ts` (fetchBots/fetchBot/touchBot error paths), `BotGallery.tsx` (roster preview catch), `BotScreenPanel.tsx`, `BotEvolutionPanel.tsx`, `lib/bot-detail.ts` (casts)
- Test: `frontend/tests/unit/bot-error-surfacing.test.mjs` (new)

**Interfaces:**
- Produces: typed error states in the bot clients; no unchecked `as` on API responses.

- [ ] **Step 1: Write the failing tests**

- `fetch_bots_failure_is_not_an_empty_list` - mock a 500, assert an error result, not `[]`.
- `fetch_bot_failure_is_not_null_with_console_error`.
- `bot_detail_loader_rejects_malformed_payload` instead of casting.

- [ ] **Step 2: Run and confirm fail.**

- [ ] **Step 3: Implement** error results end to end and update callers; delete `ActiveBotPicker.tsx`; replace casts with validators.

- [ ] **Step 4: Re-run and confirm pass**, then `tsc --noEmit` (or the repo's typecheck command) exits 0.

---

### Task 7: Bot logs route

**Files:**
- Modify: `crates/hosts/phoenix-api-company-workforce/src/workforce.rs` (bot logs handler), `crates/plugins/work/phoenix-bot/src/api/{router,handlers}.rs`
- Test: `crates/hosts/phoenix-api/tests/bot_logs_integration.rs` (new)

**Interfaces:**
- Consumes: the existing bot events endpoint (`GET /api/bots/{bot_id}/events`) as the log source; do not invent a second log store.
- Produces: `GET /api/bots/{bot_id}/logs` returning events for that bot only, principal-scoped, with a documented shape the frontend viewer consumes.

- [ ] **Step 1: Write the failing tests** - `logs_are_scoped_to_the_bot`, `logs_require_principal`, `logs_shape_matches_the_frontend_reader`.
- [ ] **Step 2: Run and confirm fail.**
- [ ] **Step 3: Implement** by projecting the existing event rows; no new storage.
- [ ] **Step 4: Re-run and confirm pass.**

---

### Task 8: Wave 1 verification and handoff

**Files:**
- Modify: `crates/hosts/phoenix-api/tests/bot_isolation_suite.rs` (integrator-owned at this point - all lanes stopped)
- Create: `docs/superpowers/plans/2026-12-21-bot-mode-wave1-evidence.md`

**Interfaces:**
- Consumes: everything above.
- Produces: the gate evidence that Wave 1 is done; the input to Wave 2.

- [ ] **Step 1: Extend the isolation suite** with the learning-ledger and ownership cases (memory and skills already exist there).
- [ ] **Step 2: Run the full bot test set through the DB slot:**

Run: `powershell -File powershell/tests/Run-IsolatedDbTests.ps1` with the bot filters used by the existing suite.
Expected: assert exact counts; a filter matching zero tests is a failure.

- [ ] **Step 3: Run the sequential gates** (slot lock, one at a time):
  `$env:CARGO_BUILD_WARNINGS="deny"; cargo check --workspace --all-targets --locked -j 1` -> exit 0
  `cargo clippy --workspace --all-targets -j 1 -- -D warnings` -> exit 0
  `$env:RUSTDOCFLAGS="-D warnings"; cargo doc --workspace --no-deps --locked -j 1` -> exit 0
  `cargo check -p phoenix-cli --no-default-features --locked -j 1` -> exit 0
  Frontend typecheck + unit tests -> exit 0
- [ ] **Step 4: Fill the evidence file** with exact commands, exit codes and counts, and list any task left unverified with the reason.
- [ ] **Step 5: Handoff** - no commit. Report changed files, evidence and open items.

---

## Self-review

- Spec coverage: Wave 1 items (API authority, ownership, fake routes, honest UI, learning persistence, logs) all have tasks. Channel bindings/sandbox/realtime are explicitly deferred to Waves 2-4 and represented in the UI as "not available yet".
- Type consistency: `Principal` is the only identity type; `BotLearningRepository` is the only new repository; route shapes stay unchanged except removals.
- Review Focus tests: cross-principal (Tasks 1-2), scope downgrade (Task 8 existing suite), restart persistence (Task 4), stale version (Task 2 settings refusal), API failure rendered as empty (Task 6).
- Proportion: tasks name files, interfaces and acceptance tests; implementers resolve exact signatures from the referenced existing code as required by Global Constraints.
