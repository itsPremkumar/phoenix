# Runtime Configuration and Secrets Plan (no recompile to add models or keys)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: proposed · Owner: runtime/config · Created: 2026-12-06

## Goal

Adding a model, rotating a provider API key, changing operator selections or
enabling a plugin must take effect **without rebuilding or restarting** the
service. A rebuild is reserved for *code* changes only.

Non-goals: hot-swapping Rust code; changing compiled schema migrations at
runtime (migrations remain append-only and applied at startup); changing the
approval/policy floors without an audit trail.

## Evidence (how the sector does it)

- agentgateway watches `config.yaml` and reloads it; API keys are runtime
  resources (`llm.apiKey`) mutated through an admin API with revisions.
- Hermes Agent resolves secrets lazily from secret sources with a cache,
  hot-swaps provider plugins wholesale (staged import, versioned modules,
  old version stays live on failure) and hot-reloads gateway files. Its docs
  are explicit that some settings still apply on the next session/restart.
- General guidance (Swytchcode, Merge.dev, Microsoft): attach credentials at
  call time from a credential store; keep short-lived tokens refreshed
  outside the agent loop; never put secrets in model context.

## Current state (Phoenix)

| Fact | Where | Boot-time? |
|---|---|---|
| Model catalog | `config/models.toml` → generated JSON | Read at startup; a model-config watcher exists |
| Model count constant | `crates/contracts/phoenix-model-config/src/rules_generated.rs` (`MODEL_COUNT`) | Compiled |
| Operator model selections | `operator.toml` (`%APPDATA%\phoenix`) | Boot-time |
| Provider credentials | env / `[database.surreal]` / operator config | Boot-time |
| Per-bot settings | `bot_settings` table (migration 0102) | Runtime per request |
| Plugin catalog | workspace config | Boot-time |
| Feature flags / workspace settings | `phoenix.toml` (read-only to tooling) | Boot-time |

## Target architecture

### 1. One runtime snapshot, atomically swapped

- A `RuntimeConfig` value holds every reloadable section: model catalog,
  operator selections, provider credentials (already resolved references),
  plugin enablement, workspace settings.
- Served behind an `arc-swap`-style atomic pointer. Readers (request
  handlers, agent loop, model router) take one cheap clone per request/run;
  they never hold a lock while awaiting.
- A single `ConfigCoordinator` task owns writers: it serializes reloads so
  two sources (file watcher, admin API) can never interleave half-applied
  states.

### 2. Precedence (highest first)

1. Admin API writes (runtime, audited, persisted to the runtime store)
2. Environment overrides (`PHOENIX_*`)
3. Operator config (`operator.toml`)
4. Workspace config (`phoenix.toml`)
5. Repo defaults (`config/models.toml`, `config/providers.toml`)

A reload always re-evaluates the whole chain, then validates the result as a
unit. An invalid candidate is rejected and the previous snapshot stays live
with a structured `config.reload.rejected { source, section, reason }` event.

### 3. File watching

- Extend the existing model-config watcher to a general watcher over:
  `models.toml`, `providers.toml`, operator selections, plugin enablement.
- Debounce (e.g. 500 ms), read-validate-swap, keep last good on parse error.
- Watch targets come from the resolved paths, so `PHOENIX_HOME`/`PHOENIX_CONFIG`
  overrides keep working.
- The watcher must be resilient: if a watch fails (file replaced, dir moved),
  re-register with backoff and surface a warning; never die silently.

### 4. Secret sources and credential store

- `SecretSource` trait: `Env`, `File`, `Vault(name)` (future), `AdminStore`.
  Each returns a `SecretRef` (never a raw value in logs/UI).
- Per-call resolution with a short TTL cache (e.g. 30 s) plus explicit
  invalidation on admin write. A rotation therefore applies to the next call,
  not the next boot.
- Credential pools: `{ provider, keys: [SecretRef], strategy: round_robin }`
  with automatic failover on 401/429 and a per-key cooldown.
- Redaction is enforced at the type boundary: `Secret` has no `Display`/
  `Serialize` that yields the value; only the provider client can dereference.

### 5. Admin API (runtime writes)

```
GET    /api/admin/config                     -> sections with versions (redacted)
PUT    /api/admin/config/{section}           -> { value, expected_version }
GET    /api/admin/providers/{id}/keys        -> redacted list + status
POST   /api/admin/providers/{id}/keys        -> add key (write-only)
DELETE /api/admin/providers/{id}/keys/{ref}  -> remove
POST   /api/admin/config/reload              -> force re-read from disk
```

Rules: owner/operator principal only, every write audited
(`config.write { actor, section, version, diff_summary }`), optimistic
version checks (409 on stale), and no endpoint ever returns a secret value.

### 6. Kill the compiled count

`MODEL_COUNT` in `rules_generated.rs` is a compiled cache of a runtime fact.
Plan: keep the generated file for the *rule spec* (codes, patterns) but make
the count a runtime read from the catalog (`catalog.len()`), or validate the
compiled constant against the runtime count at startup and warn (not fail) on
drift. Acceptance: adding a model to `models.toml` + watcher reload yields the
new model in `/api/models` with zero rebuild.

### 7. Plugin hot reload

Port the Hermes pattern: import each plugin tree into a versioned staging
layer (name + content fingerprint), publish only on complete import, keep the
previous registrations live on failure, and keep the old package in the module
registry for objects already built from it. Phoenix plugins are a workspace
catalog; the reload unit is the plugin registry entry, guarded by the same
`ConfigCoordinator`.

## Phases

### Phase 0 - Measurement and guardrails (1 task)
- Inventory every config read (`rg 'Config::load|from_env|operator'`), classify
  boot-time vs per-request, and add a startup summary event
  `config.snapshot.loaded { sections, sources }`.
- Acceptance: documented inventory committed; no behavior change.

### Phase 1 - Runtime snapshot + watcher (2 tasks)
- `RuntimeConfig` with atomic swap, `ConfigCoordinator`, precedence chain.
- General watcher with debounce/validate/keep-last-good and rejection events.
- Acceptance: editing `models.toml` on disk changes `/api/models` within 2 s
  without restart; a malformed edit keeps the old catalog and logs a
  rejection; tests cover precedence and rejection.

### Phase 2 - Secrets and credential pools (2 tasks)
- `Secret`/`SecretRef`/`SecretSource` types, per-call resolution + TTL cache +
  invalidation, redaction boundary tests.
- Pool rotation/failover with cooldown; provider clients consume the pool.
- Acceptance: rotating a key in the admin store changes the next outbound
  call's key (verified with a stub provider), old key never logged, pool
  failover on 401 tested.

### Phase 3 - Admin API and audit (2 tasks)
- Routes above with operator auth, version checks, audit rows, redacted reads.
- Frontend: Settings › Providers & Keys becomes live (set/rotate/delete),
  showing status only.
- Acceptance: E2E via the UI: add a key, rotate it, delete it; audit shows
  three entries; no response body contains the secret.

### Phase 4 - Plugin reload and operator selections (2 tasks)
- Plugin staged reload; operator selection changes watched.
- Acceptance: enabling a plugin and changing the default model both apply
  live; a broken plugin import keeps the old version running.

### Phase 5 - Compiled-count retirement + documentation (1 task)
- Status 2026-12-06: inventory (config-read-inventory.md, committed 85bdb01c)
  confirmed `MODEL_COUNT` has no Rust consumer; the runtime count is already
  live at `phoenix-host-composition/src/model_config_plugin.rs:205`
  (`catalog.len()`), so counts are documented as runtime-derived and the
  generated constant stays a generation artifact only.
- Runtime count (or startup drift warning); docs updated; `STATUS.md`
  regenerated.
- Acceptance: full verification matrix below passes on one build.

## Verification matrix (all without rebuilding)

1. Add a model to `models.toml` → appears in `/api/models` and selectable in a bot's Model Config within 2 s.
2. Malformed `models.toml` → old catalog stays; `config.reload.rejected` event; API still 200.
3. Rotate a provider key via admin API → next call uses it; response bodies never include it.
4. Remove the only key → calls fail with a clear provider error, not a panic.
5. Edit operator default model → new runs use it; in-flight runs keep theirs.
6. Enable a plugin → its tools appear; break its import → old version still live.
7. Restart the service → all runtime writes persisted and re-applied (precedence correct).
8. `cargo test` for touched crates + frontend settings suites + typecheck.

## Security requirements

- Secrets only in env/file/vault/admin store, never in `models.toml`-style shared files.
- `Secret` type cannot serialize/display its value; redaction tested at read and write.
- Admin API requires operator principal; audit rows are append-only.
- File permissions on the runtime store checked at startup (warn if world-readable).

## Failure semantics

- Watcher parse/validate failure → keep last good, emit rejection, do not crash.
- Admin write failure → 4xx/5xx, no partial apply (coordinator applies all-or-nothing).
- Provider key invalid → mark the ref unhealthy, fail over, never loop retry forever.
- Missing config at boot → current defaults remain (no regression).

## Risks

| Risk | Mitigation |
|---|---|
| Two writers interleave | Single `ConfigCoordinator`; optimistic versions |
| Half-applied config | Validate the whole candidate snapshot before swap |
| Secret leaks via logs/errors | Type boundary + redaction tests + audit diff summaries only |
| Watcher storms | Debounce + serialize reloads |
| Stale compiled constant | Phase 5 runtime count or startup drift warning |
| Scope creep | Phases are independently shippable; each has acceptance criteria |

## Rollback

Each phase is behind the existing config chain: reverting the binary restores
boot-time behavior; runtime writes live in a separate store that the old
binary ignores. No migration is required for phases 1-4; phase 5 only changes
a generated constant.
