# Safest Full Deduplication and Cleanup Plan — Merge into One, Reusable, Plugin-First

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: execution plan (no feature deletion)
Created: 2026-12-05
Master inventory: `docs/consolidation/DUPLICATION-REGISTER.md`
Companion plans:
- `docs/superpowers/plans/2026-12-05-model-config-consolidation.md`
- `docs/superpowers/plans/2026-12-05-duplication-consolidation.md`
- `docs/superpowers/plans/2026-12-05-remaining-consolidation.md`
- `docs/superpowers/plans/2026-12-05-observability-hardening.md`

## 1. Goal

Merge every confirmed duplicate implementation, duplicate fact, duplicate surface, and
stale copy into **one canonical, reusable implementation**, exposed through the existing
Phoenix plugin architecture. Remove old code only after parity, zero-dependents and
rollback evidence exists. No model, provider, alias, route, tool, plugin, profile,
agent capability, UI view, CLI command, or stored-data capability is deleted.

## 2. Non-negotiable safety rules

1. **Nothing is deleted by name similarity.** A file is removed only when its replacement
   is the canonical home, all callers are migrated, no dependent remains, and the gate
   for that area is green.
2. **Plugin format is preserved.** Canonical behavior must remain reachable through the
   existing plugin mechanisms: plugin manifests/IDs, service registration, tool
   registration, route namespaces, and host composition. Do not bypass plugins by wiring
   implementations directly into the CLI or API host.
3. **Stable public identities stay stable.** Plugin IDs, route paths/methods, tool names,
   model/provider IDs, aliases, profile names and error codes do not change unless a
   compatibility alias/redirect is kept and tested.
4. **Adapters before deletion.** When callers differ, introduce a thin adapter over the
   canonical implementation first. Delete the old body only after callers use the adapter.
5. **Parity before movement.** Capture current behavior with fixtures/golden tests first:
   wizard cases, cost vectors, cron next-fire instants, lease transitions, DTO shapes,
   route inventories and plugin inventories.
6. **One cargo command at a time** on this host: `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`.
   Long output goes to a file; a lock wait is not a failure.
7. **External SurrealDB only.** Integration tests use an isolated namespace/database on
   the external server. Never add an embedded engine or `mem://` fallback.
8. **Migrations are append-only.** Never edit an applied migration or hand-edit
   `schema_version`. Schema changes require a new migration file and isolated-namespace
   rehearsal.
9. **Operator config is read-only to tooling.** `phoenix.toml`, `.env`, and
   `%APPDATA%\phoenix\operator.toml` are changed only by an explicit operator-approved
   patch document, never by a cleanup script.
10. **Rollback stays possible until acceptance.** Keep the previous binary and verified
    database backup until the final acceptance run passes.

## 3. Target reusable architecture

| Domain | One canonical home | Reusable plugin/API surface | Old duplicates to retire after migration |
|---|---|---|---|
| Model/provider facts | `config/models.toml`, `config/providers.toml` | Model/provider plugins and catalog loader read the authorities | Packaged blobs, legacy inline facts |
| Model selections | `%APPDATA%\phoenix\operator.toml` | Operator profile resolution in `phoenix-config` | `phoenix.toml` inline model/provider facts after approved patch |
| Validation rules | `config/spec/model-config-invariants.json` | Rust validator + JS gate consuming generated rules | Hand-written divergent rule logic |
| Generated catalog artifacts | TOML authorities via `scripts/generate-model-config.mjs` | Runtime loaders and pricing cache | Hand-maintained `models_generated.rs` mirror |
| Provider contracts | `phoenix-provider-contracts` | Provider traits, cost math, events/usage types | Old ai-provider facade re-exports |
| Provider payloads | `phoenix-provider-formats` | Format builders behind provider plugins | Old `pub(crate)` payload builders after Tier-2 parity |
| Provider implementations | `phoenix-model-providers` | Declarative loader + plugin registration | `phoenix-ai-providers` implementations |
| TLS transport | One explicit builder/semantics decision | Catalog fetch and provider clients share the chosen builder | Divergent old/new TLS builders |
| Scheduling | `CronSchedule` in `phoenix-scheduler-cron` + one dispatch policy | Scheduler plugin and cron tools | Local cron parsers and per-loop due/catch-up logic |
| Task/card execution | Kanban repository + orchestrator execution contract | Task/card plugins and tools | Direct duplicate writers; legacy semantics become an adapter initially |
| Storage | Typed `Surreal*Repository` impls behind one `Repositories` composition | Storage plugins/services | Dual facade surfaces, dead stubs, duplicate writers |
| Projects | `phoenix_project*` tables | Project repository and company recall adapted to it | Legacy `project*` reads/writes after staged migration |
| API helpers | `phoenix-api-kernel` | API plugin route groups | Byte-identical helper copies in API crates |
| Channel-secret crypto | `phoenix_security::credentials` | Channels plugins re-export it | Duplicate encrypt implementations |
| Frontend transport | `phoenixFetch` + `lib/http.ts` helpers | Phoenix relay and API clients | Direct fetch bypasses where behavior is equivalent |
| Frontend shared UI logic | `lib/api-envelope.ts`, `lib/http.ts`, `lib/time.ts`, new `lib/format.ts`, shared hooks | Views/panels/components | Cloned helpers, popover blocks, per-section async loops |
| Observability | `phoenix-observability` | Metrics, OTLP, EventBus, capture harness, diagnostic bundle | Ad-hoc repeated warnings and discarded server output |

## 4. Freeze and baseline before any deletion

### 4.1 Repository and runtime freeze

- Record HEAD commit, dirty files and their owners (parallel subagents must be reconciled
  before a deletion wave starts).
- Inventory installed binaries by path and SHA-256:
  `C:\ProgramData\phoenix\bin\phoenix.exe`, `%APPDATA%\phoenix\bin\phoenix.exe`, rollback copies.
- Inventory exactly one supervisor and one server; record PIDs, parentage, task names,
  executable paths, arguments, log destinations and port owners (8181, 8000).
- Back up the external SurrealDB datastore with the store stopped or with the logical CLI
  backup; verify byte counts/hashes and restore into an **isolated namespace** before relying on it.

### 4.2 Capability inventory (must not shrink)

Capture and save:

- `cargo metadata` package/dependency graph.
- Route inventory from source extraction (method+normalized path), including alias paths.
- Plugin inventory: definitions, registered IDs, route namespaces, tools and services.
- Model inventory: canonical IDs, providers, aliases, limits, prices, capabilities.
- Frontend inventory: view IDs, routes, components, API endpoint literals.
- CLI inventory: top-level and subcommand names.

Gate: the inventory is committed under `docs/consolidation/` before Phase 2.

## 5. Reusable merge pattern (use for every duplicate)

For each duplicate item, execute exactly this sequence:

1. **Characterize:** add/confirm a failing-or-pinning test or fixture that describes current behavior.
2. **Canonicalize:** ensure the target home exposes the needed public API with the same IDs,
   error shapes, status codes and semantics.
3. **Adapt:** migrate one caller at a time to the canonical API; keep a thin re-export only
   if external/plugin compatibility requires it.
4. **Verify parity:** run the area tests plus the capability inventory diff.
5. **Deprecate:** mark the old path in docs/code comments as deprecated; remove only its
   internal callers.
6. **Prove zero dependents:** `rg` for imports/paths + `cargo tree -i <crate>` + manifest scan.
7. **Delete in a dedicated commit:** one duplicate family per commit where practical.
8. **Verify and record:** build/check/test the touched crates, regenerate inventories, update
   `DUPLICATION-REGISTER.md` from `active` to `resolved` with commit evidence.

If any step fails, stop that item, keep the adapter, and record the blocker. Never delete
first and debug later.

## 6. Phase plan

### Phase 0 — Safety baseline

Deliverables:
- Inventory files from §4.2.
- Verified DB backup + isolated restore rehearsal.
- One-service/one-binary ownership confirmed.
- Register updated with owners for every in-flight file.

Exit gate: inventories committed; service ready; rollback binary and backup identified.

### Phase 1 — Model configuration: one fact, one rule source

Canonical outcome:
- Facts only in `config/models.toml` and `config/providers.toml`.
- Selections only in `operator.toml`.
- Rules only in `config/spec/model-config-invariants.json`.
- Generated Rust and JS rule modules both emitted by `scripts/generate-model-rules.mjs`.
- One artifact command: `node scripts/model-config.mjs check|generate`.

Work:
1. Finish `config models doctor` capabilities deserialization (one table per model).
2. Keep the Rust/JS parity corpus; declare every emitted code truthfully.
3. Preserve the deliberate zero-limit sentinel: negative/non-integer/missing =
   `E_LIMIT_INVALID`; zero = unknown canonical limit.
4. Fix shipped catalogue defects without inventing endpoints/prices/limits.
5. Cache the authority snapshot keyed by `SourceStamp` (len + mtime), measured before/after.
6. Resolve legacy pointers once per process; prove every alias/default resolves.
7. Retire `catalog_loader.rs`, packaged blobs and `PHOENIX_MODEL_CONFIG_V2=off` branches
   only after loader parity (set equality of ids/providers/limits) passes.
8. Apply the operator-config cutover only via the reviewed patch proposal.

Exit gate: both validators clean on shipped authorities; `phoenix models list` unchanged;
loader parity green; no undeclared emitted code.

### Phase 2 — Providers: one contract stack, plugin-implemented

Canonical outcome: contracts in `phoenix-provider-contracts`, payloads in
`phoenix-provider-formats`, implementations in `phoenix-model-providers`, transport helper
in `phoenix-utils`/`phoenix-ai-utils` only until the TLS decision is made.

Work:
1. Keep cost fixtures as regression pins; cost is already one engine behind re-exports.
2. Move `phoenix-models` cost imports to contracts cost.
3. Move generated-catalog imports to the direct ai-types/model-loadersource, then to the
   single disk catalog loader.
4. Decide TLS semantics explicitly (roots, custom CA handling, timeouts, redirect policy).
   Interim: exact-object transport to ai-utils preserves behavior while removing the facade.
   Final: expose the chosen builder from the canonical provider crate and migrate fetch.
5. Tier-2 wiremock parity for provider payloads before porting builders; port
   `close_websocket_sessions` or record a formal coverage decision.
6. Delete shims in the committed retirement order (unused manifest edge first), one step
   per verified commit. Remove `models_generated.rs` only after the disk catalog is the
   single source and transport tests pass.

Exit gate: provider parity tests green; `cargo tree -i phoenix-agent-ai` and
`cargo tree -i phoenix-ai-providers` show only the shims being retired; no route/tool loss.

### Phase 3 — Scheduling: one engine, one dispatch policy

Canonical outcome: `CronSchedule` is the only cron parser; every loop calls one pure
`decide()` for due/catch-up/retry.

Work:
1. Golden next-fire table: UTC, `Asia/Kolkata`, `America/New_York` DST spring/fall,
   Feb 29, day-of-week 0 and 7, DOM/DOW OR semantics, invalid expressions.
2. Delegate `phoenix-scheduler::Schedule::Cron` to `CronSchedule` behind the unchanged API.
3. Delegate the terminal heartbeat picker to `CronSchedule`.
4. Extract dispatch policy (due, catch-up allowed, grace, reason) and migrate loops one by
   one: scheduler, superagent cron source, orchestrator scheduler/control plane, proactive,
   API cron endpoints.
5. Delete local `parse_cron_field` implementations only after golden equivalence.

Exit gate: identical next-fire instants; stalled/startup and missed-window tests pass.

### Phase 4 — Tasks, cards and orchestrator execution

Canonical outcome: kanban repository is the only card/task writer; orchestrator exposes
one execution contract with adapters preserving both current semantics until a deliberate
product decision unifies them.

Work:
1. Route every company-workspace card write through the kanban repository; keep workspace
   public APIs and routes unchanged.
2. Introduce `ClaimedTaskExecution` with `CanonicalExecution` and `LegacyDirectExecution`
   adapters over the existing functions.
3. Pin the transition table for claim, lease expiry, cancellation, retry, acceptance,
   verification failure and completion for both adapters.
4. Remove direct duplicate task-table writers (proactive triple copies, swarm/dispatch
   direct queries) by delegating reads/writes to the core store methods.
5. Only after transition parity, decide whether legacy-direct remains a supported adapter
   or is retired by configuration. Do not delete the semantic silently.

Exit gate: task/card route inventories unchanged; transition tests green for both adapters.

### Phase 5 — Storage: one repository surface

Canonical outcome: typed `Surreal*Repository` implementations behind one composition;
facade becomes a thin compatibility layer only where external callers require it.

Work:
1. Collapse dual `Repositories` structs into `SurrealRepositories`; make compat a type alias.
2. Collapse inherent + trait duplicate methods caller-by-caller to the trait surface.
3. For each live `unavailable()` stub: implement it on the owning repository or delete
   method + callers together. New tables require a new migration.
4. Delete dead inherent stubs and `NoDelegationRepository` after caller scans.
5. Resolve `TaskRecord`/`TaskRow` mirroring to one conversion beside the DTO.
6. Project split-brain: keep both families readable during transition; apply staged
   0026-0029 only through the existing opt-in + attestation path on an isolated rehearsal,
   then production. Any legacy-table drop is a later append-only migration >101.
7. Delete dead typed project records in core-repos once the live generic domain-row path
   is the only writer.

Exit gate: isolated-namespace upgrade/rehearsal, backup restore, repository tests, and
route capability diff all pass. No applied migration edited.

### Phase 6 — API and plugins: one handler, stable namespaces

Canonical outcome: kernel helpers own shared logic; crypto lives in security; each route
has one handler; plugin IDs/namespaces remain stable.

Work:
1. Delete byte-identical goal/parity helper copies after delegating to
   `phoenix_api_kernel`.
2. Move `encrypt_channel_secret` beside canonical decrypt in `phoenix_security::credentials`;
   re-export from both current crates; keep the AAD string byte-identical.
3. Guard every extra-plugin registration branch with `contains` to convert latent duplicate
   startup crashes into the existing shadow-warning path.
4. Delete dead duplicate router constructors (graph/channels/company/autopilot/voice) after
   caller scans prove they are unmounted.
5. Keep alias paths and the gateway 307 shim: one handler, intentional client surface.
6. Regenerate endpoint/plugin/mirror ledgers from source; fix checker const resolution so
   QA counts stop misattributing dynamic IDs.
7. Migrate unique tests from `tests/cfg` mirrors into crates, then delete the mirror tree
   and regenerate the manifest.

Exit gate: endpoint/plugin inventories do not shrink; startup succeeds with the production
supply list; route behavior tests pass.

### Phase 7 — Frontend: shared transport, views, helpers and panels

Canonical outcome: one view registry, one envelope/formatting/time helper set, one
floating-menu behavior hook, shared async-data hook, and feature-owned API functions.

Work:
1. Derive NavTabs, workspace view IDs, tabs, ChatView imports and render cases from one
   registry in `lib/workspace-view.ts`.
2. Promote `failureText`, clamps, reason asserts, envelope readers, formatters and date
   helpers to `lib/http.ts`, `lib/api-envelope.ts`, `lib/time.ts`, and a new `lib/format.ts`.
3. Extract `useFloatingMenu`, `ToolBlockShell`, mention-palette and async-data hooks;
   migrate panels section-by-section.
4. Delete dead endpoint duplicates (e.g. dead `searchCommands` copy) after caller scans;
   keep one typed client per endpoint in its feature lib.
5. Reconcile project/group DTO nullability in canonical types; namespace workspace-plugin
   DTOs instead of merging different backend payloads blindly.
6. Remove or adopt the dead react-query memory layer; do not keep both.
7. Move remaining tests onto `tests/support/test-modules.mjs`.
8. Keep exactly one deployed frontend build source (set `PHOENIX_FRONTEND_DIR` or deploy
   atomically to both locations and verify hashes).

Exit gate: `bun --cwd frontend run verify` (or direct node suites + typecheck), view/route
inventory unchanged, no visual/behavioral change in the debug panel or normal UI.

### Phase 8 — Build, config, scripts and deployment: single-source facts

Canonical outcome: `config/versions.json` and `config/endpoints.json` are the only
hand-edited facts; every script consumes or generates from them.

Work:
1. Fix target-dir resolution everywhere (`package-production.mjs` first), honoring
   `CARGO_TARGET_DIR`/`config.ps1`.
2. Single-source Bun/Rust/Node/SurrealDB pins; gate `engines.bun`, Docker ARGs,
   `rust-toolchain.toml`, Cargo pins and CI hardcoded values.
3. Generate endpoint fallbacks/env from `config/endpoints.json`; make Tauri read `host`
   with the same fallback rules; drift-test all keys, not only ports.
4. One SurrealDB resolver (probe-based, pin-aware) shared by setup/install/backup/isolated runtime.
5. One TOML strategy: Rust `toml` crate at runtime; JS strict parser in
   `generate-model-config.mjs` imported by other JS tools; PowerShell reads via generated env/JSON.
6. Finish half-done libraries: QA helpers into `lib/qa-source-scan.ps1`, walkers onto
   `lib/fs-walk.mjs` profiles, hashes onto `lib/digest.mjs`.
7. One safe-job-count and sccache policy in `scripts/config.ps1`.
8. Extract GitHub composite actions for versions/Bun/Rust setup; remove duplicated steps.
9. Delete only proven-dead items in gated commits: byte-identical duplicate Dockerfile,
   stale canonical path entries, consumerless `.cargo-env.sh`, orphan generators,
   empty `phoenix-python` crate after baseline updates.
10. Decide defaults/schema/unwired-crate ownership explicitly (generate vs keep), per item.

Exit gate: production build/package scripts run against the configured target dir; CI
workflows use composite actions; version/endpoint drift tests cover every copy.

### Phase 9 — Observability: one schema, one correlation spine

Canonical outcome: every subsystem emits structured events through the shared schema;
correlation IDs connect HTTP, runs, model calls, tools and logs.

Work:
1. Adopt `docs/observability/event-schema.md` and level matrix.
2. Propagate `Correlation` through API spans, error envelopes, agent runs, model calls and tools.
3. Startup/migration/supervisor decisions always log outcome, duration and exact versions.
4. DB slow-query and connection recovery events without parameters/secrets.
5. Capture SurrealDB server output to rotating logs.
6. Request completion, model-call, tool-call and plugin lifecycle spans with redaction tests.
7. Browser debug log stays opt-in for the panel but always captures errors in memory.
8. `phoenix diagnose` bundle excludes config/env/secrets and DB dumps by construction.
9. Log-volume budget + canary-secrets test in CI.

Exit gate: one synthetic request can be traced HTTP → run → model → tool → DB logs by the
same correlation ID; no canary secret appears; startup log volume is within budget.

### Phase 10 — Deletion waves (only after Phases 1-9 gates pass)

Delete in this order, one family per commit series:

1. Unused manifest edges and byte-identical generated duplicates.
2. Dead router constructors and dead inherent facade stubs.
3. Legacy cron parsers after golden equivalence.
4. Legacy model-loader branches, then the loader and packaged blobs.
5. Provider re-export shims in dependency order; old provider crates last.
6. Duplicate helpers/panels after shared replacements are adopted.
7. Mirror trees and stale QA ledgers after regeneration/migration of unique tests.
8. Empty/shell crates only after `cargo tree`/manifest proof and baseline updates.

For every deletion commit include: replacement location, caller-scan evidence,
build/check command, relevant test command, and rollback note.

## 7. Plugin-format rules for the merged state

- Every canonical capability is registered once through the plugin system:
  - service plugins expose services by stable key;
  - tool plugins expose stable tool IDs;
  - route plugins keep their `/api/plugins/<id>/...` namespace or documented absolute paths;
  - model providers register through the declarative provider loader.
- Compatibility adapters are themselves small plugins or re-exports with the old stable ID;
  they contain no business logic.
- Host composition supplies each plugin once. Duplicate registration is a guarded no-op
  with a warning, never a startup crash.
- Feature flags select adapters, not duplicated implementations.
- New code must add capabilities to the canonical crate and register them; reviewers reject
  a second implementation of an existing service/tool/route/table.

## 8. Verification matrix (run per phase and at the end)

| Area | Minimum evidence |
|---|---|
| Model config | `node scripts/model-config.mjs check`; `node scripts/check-model-config.mjs`; targeted Rust validator tests; `phoenix models list` |
| Providers | Provider parity tests; cost golden vectors; catalog fetch fixtures; `cargo check -p phoenix-models -j 1` |
| Scheduling | Golden next-fire table; scheduler + orchestrator + superagent tests |
| Tasks/storage | Isolated-namespace SurrealDB tests; transition table; backup/restore rehearsal |
| API/plugins | Endpoint/plugin inventory diff (no shrink); route tests; startup with production supply list |
| Frontend | Unit suites + typecheck; view inventory diff; manual `?debug` panel check |
| Build/deploy | Production build/package dry run with configured target dir; workflow lint |
| Runtime acceptance | `/api/live`, `/api/ready`, `/api/health`, UI shell + hashed assets, one real agent prompt, one service restart, logs free of panic/drift/bind errors |

## 9. Rollback strategy

- Code: revert the single phase commit series; adapters mean the old path remains until
  its deletion commit, which is itself revertible.
- Binary: keep `phoenix.previous.exe` until final acceptance passes.
- Database: restore the verified pre-phase backup into the production namespace only
  through the documented restore command; never hand-edit migration rows.
- Config: operator-config changes are applied only from the reviewed patch document and
  are reverted by restoring the previous file contents.

## 10. Definition of done

- `DUPLICATION-REGISTER.md` has no `active` or `in progress` rows without a blocker note.
- Every deleted item has zero dependents (`rg` + `cargo tree` evidence in its commit).
- Capability inventories (routes, plugins, models, tools, views, CLI) are equal or greater
  than baseline, with every difference explained as an intentional alias preserved.
- Full gates in §8 pass on an idle machine, and the service passes the runtime acceptance run.
