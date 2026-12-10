# Runtime configuration integration architecture (2026-12-06)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: **PROPOSED INTEGRATION ARCHITECTURE - not implemented, not verified.**
No `cargo` command was run for this document, in line with its docs-only
scope. It makes no claim that any integration step exists today.

Owner: runtime/config · Created: 2026-12-06

Inputs (read and cited below by short name):

| Short name | Document / module | Commit |
|---|---|---|
| **Spec** | `docs/superpowers/specs/2026-12-06-runtime-configuration-spec.md` | `e7f44c41` |
| **Plan** | `docs/superpowers/plans/2026-12-06-runtime-configuration-plan.md` | `81291f66` |
| **Inv** | `docs/consolidation/audits/config-read-inventory.md` | `85bdb01c` |
| **RuntimeConfig** | `crates/kernel/phoenix-config/src/runtime_config/{mod,snapshot,precedence,coordinator,watch}.rs` | `261f1d14` |
| **Security** | `crates/platform/security/phoenix-security/src/{secret_source,credential_pool}.rs` | `708dd1c3` |
| **PluginReload** | `crates/kernel/phoenix-plugins/src/plugin_reload.rs` | `3343ae9e` |
| **RuntimeStore** | migration `0103_runtime_config.surql` + `RuntimeConfigRepository` | `73f58008` |

Repository constraints (root `AGENTS.md`): one external SurrealDB service, no
embedded engine; `phoenix.toml`, `.env` and `operator.toml` are read-only to
tooling; evidence before success claims.

---

## 1. Target running system

### 1.1 Component diagram (text)

```
                          WRITERS (serialized by one coordinator)
 ┌──────────────────────────────────────────────────────────────────────────────────────┐
 │                                                                                      │
 │   models.toml ─┐                                                                     │
 │   providers.toml├──► RuntimeWatchHandle (watch.rs)                                   │
 │   operator.toml │      poll 250 ms · debounce 500 ms · backoff 250 ms → 30 s         │
 │   plugins file ─┘               │                                                    │
 │                                 ▼                                                    │
 │   boot Config ──► RuntimeConfig::from_boot ──► ConfigCoordinator (coordinator.rs)   │
 │   (Config::load)                              validate whole candidate               │
 │                                               then swap RwLock<Arc<RuntimeConfig>>   │
 │   admin API ───► AdminApi layer ──────────────►   ReloadSource::{Boot,FileWatcher,   │
 │   (0103 store)                                    AdminApi}                          │
 │                                                                                      │
 │   ReconnectSupervisor (new task) ◄── reload events (section, version, class)         │
 └───────────────────────────────────────────┬──────────────────────────────────────────┘
                                             │ snapshot(): one Arc clone per reader
        ┌──────────────────────┬─────────────┴────────────┬───────────────────────┬─────────────┐
        ▼                      ▼                          ▼                       ▼             ▼
   AppState               ModelRouter                AgentRunner            Provider clients  Plugin host
   ConfigView             /api/models                per run                 credential layer  PluginReloader
        │                      │                          │                       │             │
        ▼                      ▼                          ▼                       ▼             ▼
   scheduler /           provider adapters          tools / prompts        SecretCache +    versioned layers
   supervisor            (swap on reconnect)        (snapshot per run)     CredentialPool   (id → layer map)
   (restart-bound)
```

### 1.2 Runtime objects and their ownership

| Object | Owner | Lifetime | Notes |
|---|---|---|---|
| `Arc<ConfigCoordinator>` | `serve.rs` startup, cloned into `RuntimeConfigHandle`, watcher and admin handlers | process | The only writer. `apply` holds the writer mutex for validate-then-swap (`coordinator.rs:128-192`). |
| `RuntimeWatchHandle` | `run_startup` local | until shutdown | Dropping cancels and joins the watcher thread (`watch.rs:426-433`). |
| `RuntimeConfigHandle` | new: cloned into `AppState`, router, credential layer, plugin registry | process | Cheap `Arc` clone; exposes `snapshot()`, `version()`, `subscribe()`. |
| `Arc<RuntimeConfig>` | every reader | request / run / tick | Immutable. In-flight work keeps the snapshot it started with. |
| `ReconnectSupervisor` | new supervised task | process | Listens for reload events with reconnect-class sections and rebuilds provider clients / CORS / plugin layers in a drained order. |
| `PluginReloader` | plugin host | process | Publishes `{id}@{fingerprint}` layers; old layers stay until no `Arc` remains (`plugin_reload.rs:340-348`). |

### 1.3 Invariants carried from Spec §3

1. One snapshot, one writer; readers never hold a lock across an `await`.
2. Whole-candidate validation before any swap.
3. Fixed precedence: AdminApi > Environment > OperatorConfig > WorkspaceConfig >
   RepoDefaults (`precedence.rs:151-161`).
4. Secrets are references; a snapshot stores `SecretRef`, never a value.
5. `phoenix.toml`, `.env`, `operator.toml` are never written by running code.
6. No embedded database anywhere in the integration or its tests.
7. Every admin write is audited; audit rows never contain secret values.
8. With the integration switch off, behaviour equals today's boot behaviour.

---

## 2. Per-file integration map

Line numbers are as of `708dd1c3` plus the working tree at the time of writing;
they will move. Function names and modules are the stable reference.

### 2.0 Files at a glance

| Area | Files (edit) | Files (new) | Queue state |
|---|---|---|---|
| AppState | `crates/hosts/phoenix-api-kernel/src/lib.rs`, `crates/hosts/phoenix-api/src/lib.rs` | `crates/hosts/phoenix-api-kernel/src/runtime_config_slot.rs` | `phoenix-api/src/lib.rs` **frozen** (`f4240b08`) |
| Startup | `crates/hosts/phoenix-cli/src/server/serve.rs` | `crates/hosts/phoenix-cli/src/server/runtime_config.rs` | `serve.rs` **frozen** (`893bb2f6`) |
| Model router | `crates/plugins/models/phoenix-models/src/router.rs` | `crates/plugins/models/phoenix-models/src/runtime_catalog.rs` | `phoenix-models` queued (`25973b24`) |
| `/api/models` | `crates/hosts/phoenix-api/src/lib.rs` | - | **frozen** (`f4240b08`) |
| Credentials | `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs` | `crates/plugins/models/phoenix-models/src/credential_layer.rs` | `phoenix-ai-types` clear; `phoenix-models` queued |
| Admin API | `crates/hosts/phoenix-api/src/lib.rs`, `crates/hosts/phoenix-api-kernel/src/lib.rs` | `crates/hosts/phoenix-api/src/routes/admin_config.rs` | `phoenix-api` **frozen** |
| Plugin host | `crates/kernel/phoenix-plugins/src/registry.rs`, `crates/hosts/phoenix-host-composition/src/lib.rs` | `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs` | `phoenix-plugins` queued (`3343ae9e`), host queued (`44e8dbed`) |
| Supervisor | `crates/hosts/phoenix-supervisor/src/{lib,supervisor}.rs`, `crates/hosts/phoenix-cli/src/server/serve.rs` | `crates/hosts/phoenix-cli/src/server/restart_coordinator.rs` | `phoenix-supervisor` queued (`b533cc10`), `serve.rs` **frozen** |

### 2.1 (a) AppState - adapter before deletion

**Current state.** `AppStateFields.config: Config` is an immutable boot value
(`crates/hosts/phoenix-api-kernel/src/lib.rs:138`); `AppState` derefs to it
(`:265-271`) so every handler can read `state.config.<section>`. `AppState::new`
takes the whole struct (`:257-263`) and is constructed once in
`crates/hosts/phoenix-api/src/lib.rs:656-671`.

**Target end state.**

```rust
pub struct AppStateFields {
    pub boot_config: Config,                 // only restart-bound + unmigrated sections
    pub runtime_config: RuntimeConfigHandle, // snapshot reader
    // ... unchanged fields
}
```

**Compatibility accessor (the adapter).**

```rust
// phoenix-api-kernel/src/runtime_config_slot.rs (new)
static RUNTIME: OnceLock<RuntimeConfigHandle> = OnceLock::new();

pub fn install(handle: RuntimeConfigHandle) -> bool { RUNTIME.set(handle).is_ok() }
pub fn current() -> Option<RuntimeConfigHandle> { RUNTIME.get().cloned() }

impl AppState {
    pub fn runtime_config(&self) -> Option<RuntimeConfigHandle> { current() }
    pub fn config_view(&self) -> ConfigView<'_> {
        ConfigView::new(self.runtime_config(), &self.config)
    }
}
```

`ConfigView` is the only migration surface. Each section has one method that
prefers the snapshot and falls back to the boot value:

```rust
pub struct ConfigView<'a> {
    snapshot: Option<Arc<RuntimeConfig>>,
    boot: &'a Config,
}

impl<'a> ConfigView<'a> {
    pub fn models(&self) -> ModelSource<'a> {
        match &self.snapshot {
            Some(s) => ModelSource::Snapshot(s.model_catalog.models.clone()),
            None => ModelSource::Boot(&self.boot.models),
        }
    }
    pub fn default_model(&self) -> Option<Cow<'a, str>> { /* snapshot first */ }
    pub fn plugins(&self) -> PluginSource<'a> { /* ... */ }
    // one method per Section in runtime_config::snapshot::Section
}
```

**Function-level steps.**

1. Add `runtime_config_slot.rs` to `phoenix-api-kernel` (clear crate). Register
   it in `phoenix-api-kernel/src/lib.rs` (`pub mod runtime_config_slot;` +
   `pub use`). This compiles only after `RuntimeConfigHandle` exists in
   `phoenix-config` (gate G1).
2. Add `ConfigView`/`ModelSource`/`PluginSource` types in the same module. They
   depend only on `phoenix-config` and `Config`.
3. In `serve.rs`, call `phoenix_api_kernel::runtime_config_slot::install(handle)`
   right after the coordinator is built. This is the frozen serve edit (gate G6).
4. Migrate call sites section by section (see §4): each call site changes
   `state.config.<section>` to `state.config_view().<section>()`.
5. Once a section has zero direct reads, rename the field access in that
   section's adapter arm away and delete the fallback arm.
6. When `phoenix-api/src/lib.rs` is unfrozen (G5), add the field to
   `AppStateFields`, set it from `Extras` in `router_with_extras`, and delete
   the `RUNTIME` static (deletion gate: `rg 'runtime_config_slot::current'`
   returns only the module itself).

**Diff sketch (call site).**

```diff
- let mut models = state.config.models.iter().map(|model| {
+ let mut models = state.config_view().models().iter().map(|model| {
      json!({
          "id": model.id,
-         "provider": model.provider,
+         "provider": model.provider(),
      })
  }).collect::<Vec<_>>();
```

**Why the slot first.** `AppStateFields` is constructed by a struct literal in
`phoenix-api/src/lib.rs`; adding a field there cannot compile until that frozen
file is edited. The process-wide slot is read-only after install, keeps the
single-writer rule (it holds the same handle), and is deletable in one commit
once the field lands. It is an adapter, not the target.

**Acceptance.** No handler reads `state.config.models`, `state.config.plugins`
or `state.config.default_model` after Phase 1; `/api/models` reflects a
snapshot swap in the same process; in-flight requests keep their `Arc`.

### 2.2 (b) serve startup, watcher and shutdown ordering

**Current state** (`crates/hosts/phoenix-cli/src/server/serve.rs`):

| Line | Step |
|---|---|
| `196-206` | `run(config)` wraps `run_startup` with a startup phase tracker. |
| `255` | `_surreal_sidecar::start(&mut config)` - the store sidecar phase. |
| `262` | `model_config_plugin::load_handle()` - existing watched handle. |
| `269-273` | Register the handle as the provider-overlay source. |
| `274-289` | Spawn the existing model-config watcher. |
| `294-301` | Open `SurrealRepositories` from settings. |
| `380` | Bind the API listener. |
| `387-396` | Build the `ModelRouter` from the boot `config`. |
| `884` | Build tooling and the plugin host. |
| `1710-1717` | `router_with_extras(store, config.clone(), models, tools, ...)`. |
| `1728-1730` | Merge the canonical `/api/config/models` routes. |
| `1784-1794` | `supervise(server, shutdown_signal, cancellation, 30 s)`. |
| `1795-1796` | Cancel the model watcher, then the process cancellation. |
| `1838-1842` | Plugin host shutdown, storage shutdown, propagate results. |

**Target sequence.**

1. After `Config::load` (in `main`/`run`), build the boot snapshot once:
   `let boot = Arc::new(RuntimeConfig::from_boot(&config));`
2. Create `let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::from_boot(&config)));`
   and `let runtime = RuntimeConfigHandle::new(coordinator.clone(), boot);`.
3. Install the handle into the kernel slot (`runtime_config_slot::install`).
4. After the store sidecar starts and repositories are open (`:294-301`), load
   the persisted admin layer from `RuntimeConfigRepository::list_runtime_config`
   and, when non-empty, build a merged candidate and publish it through
   `coordinator.apply(candidate, ReloadSource::Boot)`. Invalid persisted rows
   are skipped with `config.reload.rejected`; boot must never fail because of a
   bad admin row.
5. Spawn the general watcher after the repositories phase (it needs resolved
   paths, not the DB):

```rust
let runtime_config_cancel = tokio_util::sync::CancellationToken::new();
let _runtime_watcher = match phoenix_config::model_config::discover() {
    Ok(sources) => Some(phoenix_config::runtime_config::spawn_watcher(
        WatchTargets::from_sources(&sources),
        ConfigLayers { environment: Layer::from_env(), ..Default::default() },
        coordinator.clone(),
        runtime_config_cancel.clone(),
        WatchParams::default(),
    )),
    Err(error) => {
        tracing::warn!(%error, "runtime config sources are unavailable; keeping the boot snapshot");
        None
    }
};
```

6. Keep the existing model-config watcher until `/api/config/models` is served
   from the snapshot. Two pollers over the same files are wasteful but safe:
   the old watcher feeds only the legacy handle; the coordinator snapshot is
   the authoritative value for every new consumer. Delete the old watcher in
   the same change that switches the canonical routes.
7. Pass `runtime` into `router_with_extras` (via `Extras`), `ModelRouter` and
   the plugin composition.
8. Shutdown order, replacing `1795-1796`:

```rust
let server_result = phoenix_runtime::supervise(...).await;
runtime_config_cancel.cancel();     // 1. stop config writers
model_config_cancel.cancel();       // 2. stop the legacy watcher
cancellation.cancel();              // 3. stop workers
drop(_runtime_watcher);             // 4. join the watcher thread
// ... join workers ...
let plugin_shutdown = plugin_host.shutdown().await;  // 5. plugins
let storage_shutdown = repos.shutdown().await;       // 6. storage
```

Rationale: the watcher must not publish into a coordinator whose consumers
are shutting down, and plugin reload must stop before the plugin host closes.
`RuntimeWatchHandle::drop` joins the thread, so the drop must be explicit and
before storage shutdown.

**Acceptance.** Startup with a switch off is byte-for-byte today's behaviour;
the watcher starts only after the sidecar phase; shutdown never deadlocks
(watcher join bounded by one poll interval; no watcher holds the writer lock
while sleeping).

### 2.3 (c) model router and `/api/models`

**Current state.** `ModelRouter` owns immutable `providers: Arc<HashMap<...>>`
and a resolved `default_model: Option<String>` (`router.rs:57-75`), built once
from `&Config` (`phoenix-models/src/lib.rs:75-81`, called at `serve.rs:387-396`).
`GET /api/models` reads `state.config.models` and `state.config.default_model`
(`phoenix-api/src/lib.rs:1774,1850-1956`).

**Target state.**

```rust
pub struct ModelRouter {
    providers: Arc<RwLock<HashMap<String, ProviderEntry>>>, // reconnect swap
    snapshot: Option<RuntimeConfigHandle>,                  // true-runtime reads
    catalog: RwLock<CatalogCache>,                           // version-keyed derivation
    // ... unchanged
}

struct CatalogCache { version: u64, registry: Arc<ModelRegistry> }
```

**Function-level steps.**

1. Add `runtime_catalog.rs` in `phoenix-models`: a pure function
   `derive_registry(&RuntimeConfig) -> (ModelRegistry, HashMap<String, ProviderDescriptor>)`
   plus a version-keyed cache. Unit-test it against a tempdir snapshot.
2. `ModelRouter::build` stores the handle and seeds the cache from the boot
   snapshot (version 0).
3. `ModelRouter::default_model()` (`router.rs:395`) reads
   `snapshot.workspace.default_model` then `snapshot.operator.default_model()`
   before the legacy `self.default_model`.
4. `ModelRouter::provider_for(model)` resolves the provider id through the
   snapshot catalog, then looks it up in the `RwLock` map.
5. `ReconnectSupervisor` rebuilds provider adapters when the providers section
   version changes and swaps the map under the write lock; in-flight calls hold
   the old `Arc<dyn ChatProvider>`.
6. `/api/models` and `/api/models/{id}` switch to
   `state.config_view().models()` and `state.config_view().default_model()`.
7. Add `GET /api/models?free=true` from the derived free index (Spec RC-MC-05)
   in the same module, not in the frozen handler file.

**Diff sketch.**

```diff
- pub fn default_model(&self) -> Option<&str> {
-     self.default_model.as_deref()
- }
+ pub fn default_model(&self) -> Option<String> {
+     if let Some(snapshot) = self.snapshot.as_ref().map(|h| h.snapshot()) {
+         return snapshot.workspace.default_model.clone()
+             .or_else(|| snapshot.operator.default_model().map(str::to_owned))
+             .or_else(|| self.default_model.clone());
+     }
+     self.default_model.clone()
+ }
```

**Acceptance.** Editing `models.toml` changes `/api/models` within 2 s with no
rebuild; a request that started before the swap still resolves through its
captured snapshot; a malformed file keeps the old catalog.

### 2.4 (d) provider clients - per-call secret resolution and failover

**Current state.** `apply_authority` resolves `api_key_env` to a `Secret` at
boot and freezes it in `Config.providers[].api_key`
(`model_authority.rs:240-264`). Provider adapters fall back to
`get_env_api_key(provider)` per call when the built option is empty
(`phoenix-ai-providers/src/providers/anthropic/mod.rs:415-418` and siblings),
but that path reads `std::env` directly and has no cache, pool or cooldown.
`EnvKeyResolver` is a sync `std::env::var` wrapper
(`declarative.rs:494-514`).

**Target state (uses Security as-is, no edits to its modules).**

```rust
// phoenix-models/src/credential_layer.rs (new)
pub struct ProviderCredentials {
    cache: Arc<SecretCache>,                       // secret_source.rs:312
    pools: RwLock<HashMap<String, Arc<CredentialPool>>>, // credential_pool.rs:69
}

pub struct CredentialPlan {
    provider: String,
    key: SecretRef,
    pool: Arc<CredentialPool>,
}
```

**Function-level steps.**

1. Extend the snapshot's provider section with `api_key_ref: Option<SecretRef>`
   derived from `ProviderEntry.api_key_env` (`SecretRef::env(name)`); a file or
   vault ref is added later behind the same field. `SecretRef` already exists in
   `phoenix-security` and `phoenix-config` depends on that crate.
2. `ProviderCredentials::plan(provider) -> Option<CredentialPlan>`: pick
   `pool.next()`; `None` means every key is cooling down.
3. `ProviderCredentials::resolve(plan) -> Result<Secret, SecretError>`:
   `cache.get_or_resolve(&plan.key).await` (single-flight, TTL 30 s,
   `secret_source.rs:343-377`).
4. Add a defaulted trait method so adapters can receive the resolved key
   without changing every implementation:

```rust
#[async_trait]
pub trait ChatProvider {
    async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse>;

    async fn complete_with_credentials(
        &self, req: &ChatRequest, credentials: &ProviderCredentials,
    ) -> PResult<ChatResponse> {
        let _ = credentials;
        self.complete(req).await
    }
}
```

5. `ModelRouter::try_model` builds the plan, resolves the secret, calls
   `complete_with_credentials`, and classifies the error:
   `Unauthorized` → `pool.report_failure(key, FailureKind::Unauthorized)`,
   `RateLimited` → `RateLimited`, success → `report_success(key)`. Retry with
   the next key, bounded by `pool.keys().len()`; then fall through to the
   existing fallback chain.
6. Admin key writes call `cache.invalidate(&secret_ref)` after the coordinator
   applies the new pool (`CredentialPool` is rebuilt from the snapshot section).
7. Boot compatibility: `Config.providers[].api_key` remains for the legacy
   path; the credential layer is consulted first when the snapshot carries a
   ref.

**Diff sketch (router).**

```diff
  for attempt in 0..max_attempts {
-     let adapter = self.provider_for(model)?;
-     match adapter.complete(&request).await {
+     let plan = credentials.plan(provider);
+     let key = match plan.as_ref() {
+         Some(plan) => credentials.resolve(plan).await?,
+         None => return Err(PhoenixError::provider(provider, "all keys are cooling down")),
+     };
+     let adapter = self.provider_for(model)?;
+     match adapter.complete_with_credentials(&request, &credentials).await {
          Ok(response) => {
+             if let Some(plan) = &plan { plan.pool.report_success(&plan.key); }
              return Ok(response);
          }
-         Err(error) => { tracing::warn!(%error, "attempt failed"); }
+         Err(error) => {
+             if let Some(kind) = classify_provider_error(&error) {
+                 if let Some(plan) = &plan { plan.pool.report_failure(&plan.key, kind); }
+             } else { return Err(error); }
+         }
      }
  }
```

**Acceptance (Spec V-07…V-09).** Rotating a key changes the next call; the old
key never appears in logs; a 401 fails over; all keys exhausted yields one
clear error; no unbounded retry.

### 2.5 (e) admin API - persist, audit, apply

**Current state.** No `/api/admin/config` routes exist in `phoenix-api`. The
storage side is committed as RuntimeStore: migration `0103_runtime_config.surql`
(`runtime_config` + append-only `runtime_config_audit`) and
`RuntimeConfigRepository::{list,get,put_runtime_config,append_config_audit,list_config_audit}`
(`runtime_config_repository.rs:19-58`), including
`redact_secrets_in_value` (`:70-120`). The repository has optimistic
`expected_version` and writes the audit row in the same operation.

**New file** `crates/hosts/phoenix-api/src/routes/admin_config.rs`:

```rust
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/config", get(list_sections))
        .route("/api/admin/config/status", get(status))
        .route("/api/admin/config/reload", post(force_reload))
        .route("/api/admin/config/{section}", put(put_runtime_config))
        .route("/api/admin/providers/{id}/keys", get(list_keys).post(add_key))
        .route("/api/admin/providers/{id}/keys/{key_ref}", delete(remove_key))
}
```

**`put_runtime_config` algorithm (function level).**

```rust
async fn put_runtime_config(
    State(state): State<AppState>,
    principal: Principal,
    Path(section): Path<String>,
    Json(body): Json<PutSection>,          // { value, expected_version }
) -> Result<Json<AppliedSection>, ApiError> {
    require_owner_or_operator(&principal)?;                    // 1. authz
    let section = Section::parse(&section)?;                   // 2. known section
    let repo = state.runtime_config_repository()?;            // 3. 0103 repo
    let scope = owner_scope(&principal);
    let current = repo.get_runtime_config(&scope, section.as_str()).await?; // 4.
    if body.expected_version != current.as_ref().map(|r| r.version) {
        return Err(ApiError::conflict(current.map(|r| r.version)));         // 5. 409
    }
    let candidate = candidate_with_admin_section(                 // 6. merge
        &state.runtime_config().snapshot(), section, &body.value)?;
    let issues = candidate.validate();                            // 7. validate
    if !issues.is_empty() { return Err(ApiError::unprocessable(issues)); }
    let redacted = redact_secrets_in_value(&body.value);          // 8. redact
    let row = repo.put_runtime_config(                            // 9. persist+audit
        &scope, section.as_str(), &redacted, body.expected_version,
        "admin_api", principal.id(),
    ).await?;
    match state.runtime_config().coordinator()
        .apply(candidate, ReloadSource::AdminApi) {               // 10. publish
        Ok(applied) => Ok(Json(AppliedSection::from(applied, row.version))),
        Err(rejected) => Err(ApiError::reload_rejected(rejected, row.version)), // 11.
    }
}
```

Rules:

- Step 7 before step 9: a value that cannot validate is never persisted.
- Step 10 after step 9: durable write first; a rejected publish leaves the row
  stored. Boot must therefore skip invalid admin rows (§2.2 step 4), and the
  response reports `stored_version` so the operator can fix it.
- `GET` handlers return `{ section, version, value }` with secret-like fields
  replaced by `[REDACTED]`; provider key reads return `{ ref, hint, status }`
  only, never `expose()`.
- `force_reload` re-reads files through the watcher's
  `reload_from_targets` path; it cannot override precedence.
- Mount the router in `router_with_extras` (frozen file, gate G5) behind the
  existing auth middleware so `Principal` is populated.

**Extras/AppState plumbing.** Add
`runtime_config_repository: Option<Arc<dyn RuntimeConfigRepository>>` to
`Extras` (kernel, clear) and `runtime_config: RuntimeConfigHandle` to the
kernel slot. `serve.rs` fills both after repositories open.

**Acceptance (Spec V-13, V-14).** A stale version is 409 with no row and no
audit entry; a failed persistence is 5xx with no swap; every successful write
has exactly one audit row; no response body contains a secret value.

### 2.6 (f) plugin host - adopt PluginReload layered publish

**What PluginReload already provides** (`3343ae9e`): deterministic tree
fingerprint (`plugin_reload.rs:41-43`), `PluginLayer` named
`{plugin_id}@{fingerprint}` (`:205-215`), staged registration validated as a
whole (`:137-215`), publish under one lock (`:470-488`), old layers retained
(`:340-348`), and failed reloads keep the live layer (`:720-737`).

**Exact global registration blockers.**

| # | Blocker | Location |
|---|---|---|
| B1 | `PluginHost` is one boot-built instance; registrations are keyed by plugin id with no version dimension. | `crates/hosts/phoenix-host-composition/src/lib.rs:1044` |
| B2 | `ExternalPluginHost` registers hosted plugins by id into shared stores. | `crates/kernel/phoenix-plugins/src/host.rs:539-645` |
| B3 | `DEFAULT_STATE_STORE: OnceLock<Arc<dyn PluginStateStore>>` - first set wins, process-wide. | `crates/kernel/phoenix-plugins/src/registry.rs:352-360` |
| B4 | `plugin_config = config.plugins.clone()` is a boot clone. | `crates/hosts/phoenix-host-composition/src/lib.rs:705` |
| B5 | `plugin_composition` is passed once into composition. | `crates/hosts/phoenix-host-composition/src/lib.rs:1325` |
| B6 | Route contributions are mounted once into the axum router. | `crates/hosts/phoenix-cli/src/server/serve.rs:1459-1479` |
| B7 | Tool dispatch goes through a global `OnceLock` table. | `crates/plugins/tools/phoenix-tools/src/handlers.rs:753` |
| B8 | `PluginHost::service::<T>()` resolves boot registrations by type; no generation. | `serve.rs:906,1065,1128,1328,1528,1559` |
| B9 | `plugin_statuses: Vec<PluginStatus>` is built at boot. | `serve.rs:884` |

**Versioned-key design.**

```rust
// phoenix-plugins/src/plugin_registry_handle.rs (new)
pub struct PluginRegistryHandle {
    live: RwLock<BTreeMap<String, String>>,          // plugin id -> layer name
    layers: RwLock<BTreeMap<String, Arc<PluginLayer>>>, // layer name -> layer
}
impl PluginRegistryHandle {
    pub fn live(&self, id: &str) -> Option<Arc<PluginLayer>>;
    pub fn publish(&self, layer: Arc<PluginLayer>);  // swaps one id atomically
    pub fn by_name(&self, layer: &str) -> Option<Arc<PluginLayer>>;
}
```

Mapping from blocker to design:

| Blocker | Fix |
|---|---|
| B1/B2 | `PluginHost` holds `Arc<PluginRegistryHandle>`; every lookup goes through `live(id)` and then asks the layer. Registration is per layer, not per id. |
| B3 | Delete the global: `Registry::new(state_store)` takes the store explicitly; state keys are `(layer_name, key)` so an old layer's state survives a swap. |
| B4/B5 | Stage each plugin with the activation from the current snapshot (`RuntimeConfig.plugins`) at reload time, not the boot clone. |
| B6 | Keep one stable route namespace per plugin id; the handler resolves `live(id)` per request. No router rebuild on publish. |
| B7 | Tool table entries are `(plugin id, tool name) -> layer name`; dispatch resolves the live layer and falls back to the layer captured by the caller. |
| B8 | `service::<T>(id)` resolves `live(id)` then the layer's service map; reconnect-class services are rebuilt by `ReconnectSupervisor`. |
| B9 | Status is derived from `PluginRegistryHandle` on read. |

**Function-level steps.**

1. Land `PluginRegistryHandle` (new file) and unit tests; register it in
   `phoenix-plugins/src/lib.rs` only after G3.
2. Change `Registry`'s state-store construction from the `OnceLock` to an
   explicit parameter; keep a deprecated shim for one release of call sites.
3. Make `PluginHost::new` take the handle; route `service`, `route_contributions`
   and `tools` through it.
4. Implement `PluginLoader` for the in-process host and the external host so
   `PluginReloader::reload(id)` can stage them.
5. Subscribe the reloader to coordinator events for `PluginEnablement`; on a
   change, reload each affected id and publish.
6. Replace the boot mount loop in `serve.rs` with the stable dispatcher
   (frozen file, gate G6).
7. Retirement: keep at most N old layers per id; drop a layer when its `Arc`
   strong count is 1 (registry only).

**Acceptance (Spec V-10, V-11).** Enabling a plugin exposes its tools without
restart; a broken import keeps the old tools serving; disabling removes the
tools on the next call; a route contributed by an old layer is unreachable once
the new layer is live.

### 2.7 (g) supervisor/serve handshake for reload events

**Current state.** The supervisor restarts on exit according to policy
(`supervisor.rs:113-135`): a schema-incompatible exit (`78`) is terminal; a
clean exit under `on-failure` is not restarted. Health probing reads
`/api/ready` then `/api/health` and only classifies the HTTP status
(`health.rs:76-88`); the body is summarized, not parsed. There is no reload or
restart-request channel.

**Design.** A deliberate restart is an exit-code handshake, not a body parse:

1. Add `pub const EXIT_RESTART_REQUESTED: i32 = 75;` to
   `phoenix-supervisor/src/lib.rs`.
2. `restart_decision` treats 75 as `restart = true` regardless of policy,
   `terminal = false`, and marks it deliberate so the crash-loop journal and
   backoff attempt are not incremented.
3. `serve.rs` owns `RestartCoordinator` (new file):
   - `request(reason)` sets an `AtomicBool` when a restart-bound section is
     applied (ports, migrations, store sidecar, binary, health interval).
   - It exposes `restart_required()` to `/api/ready` and
     `/api/admin/config/status`.
   - It waits for `in_flight_runs == 0` (existing run gauge) or a bounded drain
     timeout (30 s), then cancels the process token.
4. `run_startup` returns `Err(RestartRequested)` after the supervised server
   stops; `run` maps it to `std::process::exit(75)`.
5. Supervisor restarts the process once; the persisted admin value is applied
   at boot by §2.2 step 4. A crash-loop guard refuses a second restart request
   for the same stored version within one window.

`/api/ready` payload (informational, for operators and the UI):

```json
{ "ready": true, "restart_required": false, "pending_reconnect": [], "config_version": 7 }
```

**Acceptance (Spec V-14).** Writing a port change returns
`applies_on_restart`; the running port is unchanged; the process restarts
exactly once and comes back on the new port; `on-failure` policy does not
classify the deliberate exit as a crash.

---

## 3. Ordering and conflict rules

### 3.1 The verification queue

Every `wip(...)` commit on `main` is unverified until a Cargo command records
green output for it. At the time of writing the queue includes (newest first)
`73f58008`, `708dd1c3`, `3343ae9e`, `261f1d14`, `8fb47fc8`, `f4240b08`,
`4b6d921e`, `1864d8fc`, `25973b24`, `262ffa2c`, `44e8dbed`, `7132cd92`,
`2678b096`, `b533cc10`, `893bb2f6`, `a42b1c09`, `51f7edcc`, plus any older wip
still without recorded evidence. The queue is ordered oldest-first for
verification; a commit's command must run before edits land in its crate.

### 3.2 Why edits contaminate evidence

A Cargo command compiles the whole package graph of the selected packages from
the current working tree. If commit X is being verified and its files carry new
edits, a failure cannot be attributed to X or to the new edit, and a pass does
not prove X alone. Therefore:

- **Gate before edit.** Run the queued commit's command and record the exact
  command plus output before touching its crate.
- **One cargo at a time.** `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`; subagents
  serialize through a lock note in `docs/superpowers/plans/`.
- **New files are not compiled until declared.** Rust only compiles modules
  reachable from the crate root, so an undeclared `foo.rs` is inert and safe to
  author, but it cannot be tested or claimed.
- **Docs are always safe.**

### 3.3 Frozen files (hard stop)

These four files are in the queue and are frozen until their command reports:

| File | Queued commit | Gate command (to be run by the controller) |
|---|---|---|
| `crates/hosts/phoenix-cli/src/server/serve.rs` | `893bb2f6` | `cargo check -p phoenix-cli -j 1` |
| `crates/hosts/phoenix-api/src/lib.rs` | `f4240b08` | `cargo check -p phoenix-api -j 1` |
| `crates/hosts/phoenix-cli/src/server/store.rs` | `51f7edcc` | `cargo check -p phoenix-cli -j 1` |
| `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs` | `2678b096` | `cargo test -p phoenix-surreal-engine -j 1` |

No task in this plan edits them before the gate. The gates are recorded as
G5 (phoenix-api), G6 (serve/store), G10 (surreal-engine).

### 3.4 What may start now vs what must wait

| Work | May start now? | Reason |
|---|---|---|
| This document | Yes (done) | Docs only. |
| Inert new files (not declared by `mod`) in queued crates: `runtime_config/handle.rs`, `runtime_config/view.rs`, `phoenix-api/src/routes/admin_config.rs`, `phoenix-plugins/src/plugin_registry_handle.rs`, `phoenix-models/src/credential_layer.rs` | Yes, author only | Not compiled until declared; no evidence is claimed. |
| `phoenix-api-kernel` `runtime_config_slot.rs` | After G1 | The crate compiles `phoenix-config`, which is queued. |
| Registering any inert file (`mod` line) | After its crate's gate | Registration makes it part of the compiled crate. |
| Unit tests for RuntimeConfig modules | After G1 | `cargo test -p phoenix-config` would mix queue and new code. |
| Security credential tests | After G2 | `phoenix-security` is queued (`708dd1c3`, harness-only evidence today). |
| Plugin registry changes | After G3 | `phoenix-plugins` is queued (`3343ae9e`). |
| Storage/admin repository wiring | After G4 | `phoenix-storage-surrealdb` is queued (`73f58008`). |
| Admin routes mount, AppState field | After G5 | `phoenix-api/src/lib.rs` is frozen. |
| serve startup/shutdown wiring | After G6 | `serve.rs`/`store.rs` are frozen. |
| Supervisor restart code | After G7 | `phoenix-supervisor` is queued (`b533cc10`). |
| Model router snapshot reads | After G8 | `phoenix-models` is queued (`25973b24`). |
| Plugin host composition | After G9 | `phoenix-host-composition` is queued (`44e8dbed`). |

### 3.5 Gate protocol

1. Run the gate command with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.
2. Record `command`, `exit code`, `tree hash` (`git rev-parse HEAD` plus
   `git status --short`), and the summarized output in the evidence log
   (`docs/superpowers/plans/2026-12-06-runtime-config-gates.md`, to be created
   by the first gate task).
3. Only then edit the crate. Any edit after a gate invalidates that gate for
   later claims; re-run it before claiming completion.

---

## 4. Migration of the 107 boot-time reads

Inv counts 107 boot-time mechanisms: model catalog 16, operator 5, provider
credentials 5, plugins 14, workspace 43, database 17, feature flags 7.

### 4.1 Adapter architecture

One accessor per section, three possible sources:

```rust
pub enum SectionSource<'a, T> {
    Snapshot(T),        // fully migrated: snapshot owns the value
    Boot(&'a T),        // not migrated: boot Config still owns it
    RestartBound(&'a T),// documented exception: boot is the only correct source
}
```

`ConfigView` (§2.1) returns the right variant per section. A call site never
branches on the source; it asks the adapter.

### 4.2 Phased adapter table

| Inv section | Boot count | Adapter (ConfigView method) | Compatibility accessor | Deletion gate (zero-dependents proof) |
|---|---:|---|---|---|
| Model catalog (MC) | 16 | `models()`, `providers()`, `default_model()` | `ModelSource::{Snapshot,Boot}` | `rg 'state\.config\.models\|state\.config\.providers\|state\.config\.default_model' crates/hosts` empty; V-04/V-05 pass |
| Operator selections (OS) | 5 | `operator()` | `OperatorSource` | `rg 'config\.default_model_id\(\)\|state\.config\.default_model'` only in the adapter; V-06 |
| Provider credentials (PC) | 5 | `credentials()` | `CredentialSource` | `rg '\.api_key\.expose\(\)' crates/hosts` empty outside the provider boundary; V-07…V-09 |
| Plugin catalog (PL) | 14 | `plugins()`, `plugin_composition()` | `PluginSource` | `rg 'config\.plugins\|config\.plugin_composition' crates/hosts` only in the adapter; V-10/V-11 |
| Workspace settings (WS) | 43 | split: `security()`, `limits()`, `observability()`, `tools()`, `server_config()` | one source per subsection | per-subsection `rg` empty; V-13/V-14 |
| Database (DB) | 17 | `restart_bound_database()` | `RestartBound(&DatabaseSettings)` | documented exception: never runtime (Spec RC-RB-03/04) |
| Feature flags (FF) | 7 | `flag(name)` | `FlagSource` | per-flag `rg` empty for runtime flags; compiled flags stay `RestartBound` |

Counts: 16 + 5 + 5 + 14 + 43 + 17 + 7 = 107.

### 4.3 Per-section migration procedure (worked example: model catalog)

1. **Adapter.** Add `ConfigView::models()` returning
   `ModelSource::Snapshot(Arc<ModelsConfig>)` when a snapshot exists, else
   `ModelSource::Boot(&Config.models)`.
2. **Call sites.** Convert one file at a time; each conversion is a separate
   commit with its own test. Example targets: `/api/models` handler, model
   detail handler, agent runner construction, bot model config.
3. **Shadow compare (optional, one release).** In debug builds, log a
   mismatch event when the snapshot and boot views disagree for a request;
   never change behaviour from the shadow path.
4. **Zero-dependents proof.**
   - `rg -n 'state\.config\.models' crates/` returns nothing.
   - The boot field is private (`boot_config`) so any direct read fails to
     compile.
   - The `ModelSource::Boot` arm is deleted; `cargo check -p phoenix-api -j 1`
     proves no path needs it.
   - The spec verification row passes with recorded output.
5. **Deletion.** Remove the arm and, when the whole section is migrated, the
   boot copy of that section from `AppStateFields` (a `Config` field is
   all-or-nothing; the final deletion is the `boot_config` field itself once
   only restart-bound sections remain).

### 4.4 Restart-bound exceptions

Database endpoint/auth (17), ports, migrations, store sidecar, OS task
registration and compiled flags are `RestartBound` by Spec §15. They migrate to
`RestartBound(&T)` so the adapter table is complete, but their deletion gate is
"the admin API reports `applies_on_restart`" (V-14), not live reload. They must
never be fed from the snapshot into a running connection.

---

## 5. Testing strategy per layer

Environment for every command:

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
# one cargo at a time, always -j 1
```

### 5.1 Layer 1 - unit (exists)

| Suite | Command | Expected count |
|---|---|---|
| Runtime config snapshot/coordinator/precedence/watch | `cargo test -p phoenix-config runtime_config -j 1` | 26 tests (`261f1d14`) |
| Secret sources + cache | `cargo test -p phoenix-security secret_source -j 1` | part of 32 (`708dd1c3`) |
| Credential pool | `cargo test -p phoenix-security credential_pool -j 1` | part of 32 |
| Plugin staged reload | `cargo test -p phoenix-plugins plugin_reload -j 1` | 12 tests (`3343ae9e`) |
| Runtime config repository | `cargo test -p phoenix-storage-surrealdb runtime_config -j 1` | needs a real SurrealDB namespace |

New unit tests: `handle`/`view` (source selection and fallback), admin handler
with a mock repository (409/422/5xx/no-swap), credential plan (rotation,
cooldown, all-exhausted), `PluginRegistryHandle` (publish swaps only one id,
old layer remains).

### 5.2 Layer 2 - integration (in-process router + tempdir)

Pure config integration needs no database:

```rust
let dir = tempfile::tempdir()?;
std::fs::write(dir.path().join("models.toml"), MODELS)?;
// PHOENIX_MODELS_CONFIG_FILE / PROVIDERS / OPERATOR point at the tempdir
let coordinator = ConfigCoordinator::new(RuntimeConfig::from_boot(&Config::default()));
let handle = RuntimeConfigHandle::new(coordinator.clone());
let app = phoenix_api::router_with_extras(/* in-memory store stubs */);
let watcher = spawn_watcher(WatchTargets { ... }, ConfigLayers::default(), coordinator, cancel, fast_params);
// GET /api/models, mutate the file, poll until the new model appears
```

Command: `cargo test -p phoenix-api runtime_config_integration -j 1` (needs the
test-only `Router` construction already used at `phoenix-api/src/lib.rs:6461`).

Admin-store integration must use a real SurrealDB service with an isolated
namespace, never an embedded engine (root `AGENTS.md`):

```powershell
$env:PHOENIX_SURREAL_ENDPOINT='ws://127.0.0.1:8000'
$env:PHOENIX_SURREAL_NAMESPACE='runtime_config_test'
$env:PHOENIX_SURREAL_DATABASE='integration'
cargo test -p phoenix-storage-surrealdb runtime_config -j 1
```

### 5.3 Layer 3 - live E2E matrix (Plan's matrix)

Build once: `cargo build -p phoenix-cli -j 1`; binary at
`C:\phx-t\debug\phoenix.exe`. Start with a temporary home and isolated
namespace, then run the plan's 8 rows:

| # | Row | Observation |
|---|---|---|
| 1 | Add a model to `models.toml` | appears in `/api/models` within 2 s |
| 2 | Malformed `models.toml` | old catalog stays, `config.reload.rejected`, HTTP 200 |
| 3 | Rotate a provider key via admin API | next call uses it; response bodies never include it |
| 4 | Remove the only key | clear provider error, no panic |
| 5 | Edit operator default model | new runs use it; in-flight runs keep theirs |
| 6 | Enable a plugin | tools appear; broken import keeps the old version |
| 7 | Restart the service | runtime writes persisted and re-applied in precedence order |
| 8 | Full gate | `cargo test` for touched crates + frontend settings suites + typecheck |

Record for every row: request, status, body (redacted), log lines, and
PASS/FAIL with a task id.

### 5.4 Evidence rules

- A test listed here is required, not passing.
- Never weaken or delete a test to make a row pass.
- Every claim includes the exact command and its output summary.

---

## 6. Risk register and rollback

### 6.1 Risks

| ID | Risk | Impact | Mitigation | Detection |
|---|---|---|---|---|
| R1 | Two watchers (legacy model-config + runtime) disagree | Medium | Snapshot is authoritative for new consumers; legacy watcher feeds only `/api/config/models`; delete it when routes switch | Shadow-compare mismatch event |
| R2 | Secret leaks through snapshot, admin read or logs | Critical | `SecretRef` only in snapshot; `Secret` has no value `Display`/`Serialize`; `redact_secrets_in_value` before persistence; redaction tests | V-12, log scan |
| R3 | Reconnect storm (provider rebuild loop) | High | One `ReconnectSupervisor`, generation-keyed, debounced; rebuild only on section version change | `config.reconnect` event rate |
| R4 | Plugin old layers exhaust memory | Medium | Bounded retention; drop when `Arc` strong count is 1; metrics per id | Layer count metric |
| R5 | Invalid admin row poisons boot | High | Boot validates each row and skips invalid ones with an event; never fails startup | `config.reload.rejected` at boot |
| R6 | Frozen-file merge conflicts between subagents | High | File ownership table (§7.3); gate-before-edit | `git status` collision |
| R7 | Concurrent cargo OOM / lock contention | High | One cargo at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`, lock note | Lock file age |
| R8 | Test evidence contaminated by parallel edits | High | §3.2 gate-before-edit; record tree hash with every gate | Evidence log |
| R9 | Restart loop from `EXIT_RESTART_REQUESTED` | High | Supervisor marks it deliberate, no crash-loop increment, one restart per stored version | `restart.decision` events |
| R10 | Long-lived consumers keep a stale snapshot | Medium | Documented: in-flight work keeps its `Arc`; new work reads per request/run/tick | Version in run metadata |
| R11 | `from_boot` loses legacy fields the typed schema cannot express | High | Differential test boot view vs snapshot view; keep the boot fallback until equal | Shadow compare |
| R12 | Old plugin layer still serves a route after replacement | Medium | Route dispatch resolves the live layer per request; old layer only for in-flight calls | Route test |
| R13 | Watcher dies silently on file replacement | Medium | Existing backoff + `config.watch.unavailable`; supervised? keep thread self-healing (`watch.rs:475-497`) | Warning event |
| R14 | Admin optimistic version races with the file watcher | Medium | Coordinator serializes apply; 409 on stale row version; rejection reports kept version | 409 rate |

### 6.2 Rollback per phase

| Phase | Rollback | Effect |
|---|---|---|
| P0 adapter/slot | Remove the slot install; delete `ConfigView` call-site conversions (each is a small commit) | Boot behaviour returns |
| P1 watcher + `/api/models` | Set `PHOENIX_RUNTIME_CONFIG=0` (proposed switch) or stop spawning the watcher | Boot snapshot serves |
| P2 credentials | Use the legacy `Config.providers[].api_key` path (credential layer returns `None`) | Boot keys serve |
| P3 admin API | Unmount the router; stored rows are ignored by the old path | No runtime writes |
| P4 plugins | Keep the boot `PluginHost` path; do not publish layers | Restart-only plugin changes |
| P5 supervisor restart | Remove the exit-code handling; deliberate exit becomes a normal restart | Restart policy as today |

Rollback triggers: repeated rejections, latency regression, any secret in a
response or log, a failing verification row.

---

## 7. Sequenced implementation backlog

### 7.1 Gates

| Gate | Command (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) | Unblocks |
|---|---|---|
| G1 | `cargo test -p phoenix-config runtime_config` | RuntimeConfig registration, kernel slot |
| G2 | `cargo test -p phoenix-security secret_source credential_pool` | Credential layer |
| G3 | `cargo test -p phoenix-plugins plugin_reload` | Plugin registry handle |
| G4 | `cargo test -p phoenix-storage-surrealdb runtime_config` (real SurrealDB namespace) | Admin repository wiring |
| G5 | `cargo check -p phoenix-api` | `phoenix-api/src/lib.rs` unfreezes |
| G6 | `cargo check -p phoenix-cli` | `serve.rs`/`store.rs` unfreeze |
| G7 | `cargo test -p phoenix-supervisor` | Restart handshake |
| G8 | `cargo test -p phoenix-models` | Router snapshot reads |
| G9 | `cargo test -p phoenix-host-composition` | Plugin host composition |
| G10 | `cargo test -p phoenix-surreal-engine` | DB connection file unfreezes |

### 7.2 Tasks

| ID | Task | Depends | Files owned | Deliverable / gate |
|---|---|---|---|---|
| T0.1 | This architecture document | - | `docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md` | Committed doc |
| T0.2 | Author `RuntimeConfigHandle` (inert) | G1 to register | `crates/kernel/phoenix-config/src/runtime_config/handle.rs` | Source only; no `mod` |
| T0.3 | Author `ConfigView` sources (inert) | G1 to register | `crates/kernel/phoenix-config/src/runtime_config/view.rs` | Source only |
| T0.4 | Author admin routes (inert) | G5 to register | `crates/hosts/phoenix-api/src/routes/admin_config.rs` | Source only |
| T0.5 | Author `PluginRegistryHandle` (inert) | G3 to register | `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs` | Source only |
| T0.6 | Author credential layer (inert) | G8 to register | `crates/plugins/models/phoenix-models/src/credential_layer.rs` | Source only |
| T1.1 | Register handle/view + unit tests | G1 | `runtime_config/{mod,handle,view}.rs` | `cargo test -p phoenix-config runtime_config` |
| T1.2 | Kernel slot + `ConfigView` plumbing | G1 | `crates/hosts/phoenix-api-kernel/src/{lib,runtime_config_slot}.rs` | `cargo check -p phoenix-api-kernel` |
| T1.3 | serve: coordinator, watcher, shutdown order, slot install | G6 | `crates/hosts/phoenix-cli/src/server/{serve.rs,runtime_config.rs}` | `cargo check -p phoenix-cli` |
| T1.4 | `/api/models` + model detail read the snapshot | G5 | `crates/hosts/phoenix-api/src/lib.rs` | V-04/V-05 |
| T1.5 | Model router snapshot catalog | G8 | `crates/plugins/models/phoenix-models/src/{router,runtime_catalog}.rs` | V-04 |
| T2.1 | Credential plan + failover in router | G2, G8 | `crates/plugins/models/phoenix-models/src/credential_layer.rs`, `router.rs` | V-07…V-09 |
| T2.2 | Per-call key hook in provider adapters | G2 | `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs` | V-07 |
| T2.3 | Admin key routes + cache invalidation | G4, G5 | `crates/hosts/phoenix-api/src/routes/admin_config.rs` | V-07…V-09 |
| T3.1 | Admin config routes (list/put/status/reload) | G4, G5 | `crates/hosts/phoenix-api/src/routes/admin_config.rs` | V-13/V-14 |
| T3.2 | Boot admin-layer load + invalid-row skip | G4, G6 | `crates/hosts/phoenix-cli/src/server/{serve,runtime_config}.rs` | V-13 |
| T4.1 | Plugin registry handle + host adoption | G3, G9 | `crates/kernel/phoenix-plugins/src/{registry,plugin_registry_handle}.rs`, `crates/hosts/phoenix-host-composition/src/lib.rs` | V-10 |
| T4.2 | Stable plugin route/tool dispatch | G3, G6 | `crates/hosts/phoenix-cli/src/server/serve.rs`, `crates/plugins/tools/phoenix-tools/src/handlers.rs` | V-10/V-11 |
| T5.1 | Supervisor restart-request exit code | G7 | `crates/hosts/phoenix-supervisor/src/{lib,supervisor}.rs` | V-14 |
| T5.2 | `RestartCoordinator` + drain | G6, G7 | `crates/hosts/phoenix-cli/src/server/{restart_coordinator.rs,serve.rs}` | V-14 |
| T6.1 | Section-by-section migration (one task per section) | T1.2, T1.4 | call-site files per §4.2 | §4 deletion gates |
| T6.2 | Delete `boot_config` and the kernel slot | T6.1 | `phoenix-api-kernel/src/lib.rs`, `phoenix-api/src/lib.rs` | `rg` proof + full matrix |

### 7.3 Parallel-safe set at the time of writing

Only tasks that do not compile into a queued crate can run in parallel now:

| Task | File | Constraint |
|---|---|---|
| T0.1 | this doc | Done |
| T0.2 | `crates/kernel/phoenix-config/src/runtime_config/handle.rs` | Inert file; do not add `mod handle;` before G1 |
| T0.3 | `crates/kernel/phoenix-config/src/runtime_config/view.rs` | Inert file; do not add `mod view;` before G1 |
| T0.4 | `crates/hosts/phoenix-api/src/routes/admin_config.rs` | Inert file; do not add `mod admin_config;` before G5 |
| T0.5 | `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs` | Inert file; do not add `mod` before G3 |
| T0.6 | `crates/plugins/models/phoenix-models/src/credential_layer.rs` | Inert file; do not add `mod` before G8 |

Everything else waits for its gate. The five inert-file tasks own disjoint
files; one cargo runner may also work through the gates while they are
authored, provided it is the only cargo process.

### 7.4 File ownership map (collision rule)

| File | Owner task |
|---|---|
| `runtime_config/{mod,handle,view}.rs` | T1.1 (T0.2/T0.3 author only) |
| `phoenix-api-kernel/src/{lib,runtime_config_slot}.rs` | T1.2 |
| `phoenix-cli/src/server/{serve,runtime_config}.rs` | T1.3, then T3.2, T4.2, T5.2 sequentially |
| `phoenix-api/src/lib.rs` | T1.4, then T2.3/T3.1 mount |
| `phoenix-api/src/routes/admin_config.rs` | T2.3, T3.1 (T0.4 author only) |
| `phoenix-models/src/{router,runtime_catalog,credential_layer}.rs` | T1.5, then T2.1 |
| `phoenix-plugins/src/{registry,plugin_registry_handle}.rs` | T4.1 |
| `phoenix-host-composition/src/lib.rs` | T4.1 |
| `phoenix-supervisor/src/{lib,supervisor}.rs` | T5.1 |

One owner per file at a time; handoff happens only after the owner task's
commit and gate are recorded.

---

*End of architecture document. Nothing here is a claim that a gate has run.*
