# Configuration read inventory (runtime-config Phase 0)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. Scope: Rust workspace `crates/` (all crates, including
tests and examples; test-only sites are marked or excluded).
Plan: `docs/superpowers/plans/2026-12-06-runtime-configuration-plan.md` Phase 0.
Method: `rg` over `crates/**/*.rs` for `Config::load`, `from_env`,
`std::env::var`, `operator`, `models.toml`, `providers.toml`, `phoenix.toml`,
`OnceLock`, `LazyLock`, `static … Config`, `watch`, `notify`, `model_config/watch`,
then context reads of every config-bearing file.
No source file was edited and no `cargo` command was run for this audit.

## Classification key

| Class | Meaning |
|---|---|
| **BOOT-TIME** | Read once during startup, cached in a static, or copied into a long-lived struct (`Config` in `AppState`, `AgentRunner`, `ModelRouter`, `SurrealConfig`, …). A change requires restart (or a new process/CLI invocation). |
| **PER-REQUEST** | Re-read on each call/request/operation from the environment, a file, or a database; no process-wide cache. |
| **WATCHED** | Already refreshed by a watcher (today: the model-config watcher feeding `ModelConfigHandle`). |

Counting convention: one row = one mechanism (a row may list several lines of
one file). Counts in the summary are rows, not raw line hits. Where a
mechanism is listed in another section for context it is cross-referenced, not
counted twice. CLI `Config::load()` calls are per CLI invocation, so they are
BOOT-TIME for the process that runs them.

## Summary

| Section | BOOT-TIME | PER-REQUEST | WATCHED | Total |
|---|---:|---:|---:|---:|
| 1. Model catalog | 16 | 7 | 7 | 30 |
| 2. Operator selections | 5 | 1 | 2 | 8 |
| 3. Provider credentials / secrets | 5 | 18 | 0 | 23 |
| 4. Plugin catalog | 14 | 0 | 0 | 14 |
| 5. Workspace settings | 43 | 12 | 0 | 55 |
| 6. Database endpoint / auth | 17 | 5 | 0 | 22 |
| 7. Feature flags | 7 | 12 | 0 | 19 |
| **Total** | **107** | **55** | **9** | **171** |

Headline: the model-config *files* are watched, but the watched value
(`ModelConfigHandle`) is only consumed directly by the provider-overlay seam and
`/api/config/models`. Every other consumer reads the boot-time `Config`
snapshot, so the watcher currently changes far less than it appears to.

## Existing watcher infrastructure

| Infrastructure | Location | What it refreshes | Covers config? |
|---|---|---|---|
| Model-config watcher | `crates/kernel/phoenix-config/src/model_config/watch.rs:172-188`; spawned `crates/hosts/phoenix-cli/src/server/serve.rs:274-289` | Polls `(len, mtime)` every 250 ms, 1 s debounce, SHA-256 gate → `ReloadSink::reload` | **Yes** — `models.toml`, `providers.toml`, `operator.toml` |
| Model-config service | `crates/kernel/phoenix-config/src/model_config/service.rs:21,46-166` | `Arc<RwLock<ModelConfig>>` snapshot, atomic swap on reload, generation counter | **Yes** — the only live config value |
| Provider overlay seam | `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:143-154`; registered `serve.rs:269-273` | `OnceLock<Arc<dyn ProviderOverlaySource>>` pointing at the handle | **Partly** — provider construction sees the live snapshot; presets/env-name caches do not |
| Canonical model routes | `crates/hosts/phoenix-cli/src/server/serve.rs:1728` | `/api/config/models`, `/api/config/models/reload` over the handle | **Yes** |
| Surreal live collaboration watcher | `crates/platform/storage/phoenix-storage-live/src/live_hub.rs:649`; spawned `serve.rs:1670-1701` | DB changefeed for collaboration | No |
| Superagent realtime watcher | `crates/plugins/proactive/phoenix-superagent/src/realtime.rs:90-194` | SurrealDB `LIVE SELECT` for tickets/effects | No |
| Roaming trust revocation watcher | `crates/platform/runtime/phoenix-runtime/src/roaming/node.rs:176-258` | Reloads the trust store when it changes | Security-adjacent precedent |
| File-search watcher (TUI) | `crates/plugins/desktop/phoenix-agent-terminal-ui/src/autocomplete/file_index.rs:187-191` (`notify`) | Filesystem index | No |
| Proactive changefeed watcher | `crates/plugins/memory/phoenix-graph-engine/src/proactive.rs:37` | Memory changefeed | No |

There is **no** watcher for `phoenix.toml`, for the `Config` value built from
`operator.toml`/`models.toml`/`providers.toml`, for plugin enablement, or for
provider key env vars.

## Compiled constants (`MODEL_COUNT`)

- Definition: `crates/contracts/phoenix-model-config/src/rules_generated.rs:70`
  (`pub const MODEL_COUNT: usize = 8875;`), plus `PROVIDER_COUNT = 232` at
  line 71. Generated from `config/spec/model-config-invariants.json` by
  `scripts/generate-model-rules.mjs:172` (Rust) and `:142` (JS twin
  `scripts/lib/model-rules.generated.mjs:71`).
- Consumption: **none in Rust.** `rg MODEL_COUNT` over `crates/` returns only
  the definition. `validate.rs:13,1531` and `commands/config/models.rs:26`
  consume `rules_generated::CODES`, not the counts. The JS twin is consumed by
  `scripts/check-model-config.mjs` and `scripts/generate-model-config.mjs`
  (`EXPECTED_MODEL_COUNT`), and `config/generated/catalog-manifest.json:7,13`
  carries `model_count: 8875` (asserted by `tests/qa-gates/model-config.test.mjs:82,84`).
- Runtime equivalents already exist: `crates/hosts/phoenix-host-composition/src/model_config_plugin.rs:205`
  (`catalog.len()` for `/api/config/models`) and the compiled catalog in
  `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs:4437-4450`.

## 1. Model catalog

| ID | File:line | What it reads | Class |
|---|---|---|---|
| MC-01 | `crates/kernel/phoenix-config/src/model_config/locator.rs:139,147-153` | `PHOENIX_MODELS_CONFIG_FILE`, `PHOENIX_PROVIDERS_CONFIG_FILE`, `PHOENIX_OPERATOR_CONFIG_FILE`, `PHOENIX_HOME`, `APPDATA`, `XDG_CONFIG_HOME`, `HOME` → source paths, resolved on every `discover()` | BOOT-TIME |
| MC-02 | `crates/kernel/phoenix-config/src/model_config/loader.rs:238-263` | `SNAPSHOT_CACHE`: one-entry memo of the generation-1 snapshot keyed by `(path, len, mtime)`; self-invalidates on file change | WATCHED |
| MC-03 | `crates/kernel/phoenix-config/src/model_config/loader.rs:257` | `load()`: discover + cached snapshot; every `Config::load` reaches it via `apply_authority` | WATCHED |
| MC-04 | `crates/kernel/phoenix-config/src/model_config/loader.rs:267-331` | `load_from()`: bounded read → parse → validate → resolve of models/providers/operator; the watcher reload path bypasses the cache | WATCHED |
| MC-05 | `crates/kernel/phoenix-config/src/model_config/watch.rs:172-188` | `spawn_watcher`: 250 ms poll, 1 s debounce, hash gate, cooperative cancel | WATCHED |
| MC-06 | `crates/kernel/phoenix-config/src/model_config/service.rs:21,46-166` | `MODEL_CONFIG_SERVICE` + `ModelConfigHandle` (`Arc<RwLock<ModelConfig>>`), swapped atomically on reload | WATCHED |
| MC-07 | `crates/kernel/phoenix-config/src/model_authority.rs:130-375` | `apply_authority` bridges the snapshot into `Config.providers/models/default_model/evolution/harness` on every `Config::load` | BOOT-TIME |
| MC-08 | `crates/kernel/phoenix-config/src/lib.rs:3351-3364` | `PRESETS_FROM_AUTHORITY: OnceLock<RuntimePresetIndex>`; provider presets built once and never invalidated | BOOT-TIME |
| MC-09 | `crates/kernel/phoenix-config/src/lib.rs:3459-3483` | `runtime_preset_index`: `model_config::load()` (or `providers.toml` parsed as TOML) | BOOT-TIME |
| MC-10 | `crates/kernel/phoenix-config/src/catalog_loader.rs:28-36,71-115` | Legacy `MODEL_CATALOG_TEXT` / `PROFILE_CATALOG_TEXT` `OnceLock`s; `PHOENIX_MODEL_CATALOG_FILE`, `PHOENIX_PROFILE_CATALOG_FILE` | BOOT-TIME |
| MC-11 | `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:29-41` | `PHOENIX_MODEL_CONFIG_V2` per call | PER-REQUEST |
| MC-12 | `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:54-67` | `PHOENIX_MODEL_CATALOG_FILE` override + ancestor search for `config/generated/model-catalog.json` | PER-REQUEST |
| MC-13 | `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:237-250` | `COMPILED: LazyLock<Vec<Model>>` compiled transport templates | BOOT-TIME |
| MC-14 | `crates/plugins/models/phoenix-models/src/model_catalog/chain.rs:145-153,170-211` | `ModelCatalog::resolve` re-reads the generated JSON catalog from disk on every call (deliberate hot reload) | PER-REQUEST |
| MC-15 | `crates/plugins/models/phoenix-models/src/model_catalog/chain.rs:60,126,250-265` | `hourly_loop: OnceLock<()>` hourly catalog refresh | BOOT-TIME |
| MC-16 | `crates/plugins/models/phoenix-models/src/model_catalog/cache.rs:384-388` | `CATALOG_CACHE_BACKEND` / `MEMORY_CATALOG_CACHE` `OnceLock`s | BOOT-TIME |
| MC-17 | `crates/plugins/models/phoenix-models/src/model_catalog/bundled.rs:21-34` | `PI_PACKAGE_DIR` (fallback: executable dir) for bundled assets | PER-REQUEST |
| MC-18 | `crates/plugins/models/phoenix-models/src/model_catalog/phoenix_inference.rs:33-49` | `PHOENIX_INFERENCE_BASE_URL` (fallback constant) | PER-REQUEST |
| MC-19 | `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs:4437-4450` | `CATALOG: LazyLock<ProviderCatalog>` from compiled `RAW_MODELS` | BOOT-TIME |
| MC-20 | `crates/plugins/agents/phoenix-ai-types/src/registry.rs:30-33` | `REGISTRY: OnceLock<RwLock<HashMap<..>>>` provider registry (mutable at runtime) | BOOT-TIME |
| MC-21 | `crates/plugins/models/phoenix-model-providers/src/providers/declarative_loader.rs:23-41` | `CONFIG_PROVIDER_DEFINITIONS: OnceLock<Vec<..>>`; `PHOENIX_PROVIDER_CATALOG_DIR` | BOOT-TIME |
| MC-22 | `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:143-154` | `RUNTIME_OVERLAY_SOURCE: OnceLock<Arc<dyn ProviderOverlaySource>>` pointing at the watched handle | WATCHED |
| MC-23 | `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:86-96` | `PHOENIX_MODEL_CONFIG_V2` per call | PER-REQUEST |
| MC-24 | `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs:26-44,51-66` | `ACTIVE_REGISTRY: Lazy<RwLock<Result<..>>>`, `DEFAULT_ACTIVATION: OnceLock<bool>`, `PHOENIX_MODEL_CATALOG_FILE`, `PHOENIX_MODEL_CONFIG_V2` | BOOT-TIME |
| MC-25 | `crates/contracts/phoenix-provider-contracts/src/canonical/catalog.rs:23-45` | `PHOENIX_PROVIDER_METADATA_FILE` / `config/providers.toml` metadata behind `once_cell::Lazy` | BOOT-TIME |
| MC-26 | `crates/contracts/phoenix-provider-contracts/src/canonical.rs:109` | `PHOENIX_MAPPING_REPORT_FILE` diagnostic report target | BOOT-TIME |
| MC-27 | `crates/contracts/phoenix-provider-contracts/src/model.rs:16-19` | `PHOENIX_CONTEXT_LIMIT` override read per call | PER-REQUEST |
| MC-28 | `crates/contracts/phoenix-model-config/src/rules_generated.rs:70-71` | Compiled `MODEL_COUNT = 8875`, `PROVIDER_COUNT = 232` | BOOT-TIME |
| MC-29 | `crates/hosts/phoenix-host-composition/src/model_config_plugin.rs:192-211` | `/api/config/models` reports `catalog.len()` from the watched handle | WATCHED |
| MC-30 | `crates/hosts/phoenix-api/src/lib.rs:1774,1850-1956` | `/api/models` reads `state.config.models` / `default_model` (boot snapshot) | BOOT-TIME |

## 2. Operator selections

`operator.toml` itself is one of the three sources read by MC-01…MC-05; its
*selections* are consumed as follows.

| ID | File:line | What it reads | Class |
|---|---|---|---|
| OS-01 | `crates/kernel/phoenix-config/src/model_authority.rs:136-199` | Operator profile `default_model` wins for default selection, applied on every `Config::load` | BOOT-TIME |
| OS-02 | `crates/kernel/phoenix-config/src/lib.rs:3075-3086` | `PHOENIX_LLM_PROFILE` selects the `llm.yaml` profile | BOOT-TIME |
| OS-03 | `crates/kernel/phoenix-config/src/lib.rs:4770-4779` | `default_model_id()`: the single default-model resolver over `Config` fields | BOOT-TIME |
| OS-04 | `crates/kernel/phoenix-config/src/lib.rs:4783-4791` | `validate_model_id()` against configured models | BOOT-TIME |
| OS-05 | `crates/hosts/phoenix-cli/src/server/serve.rs:614,626` | Operator preferences via `upsert_operator_pref` / `get_operator_pref` (SurrealDB) | PER-REQUEST |
| OS-06 | `crates/hosts/phoenix-cli/src/commands/config/models.rs:88-98` | `PHOENIX_MODEL_CONFIG_ROOT`, `PHOENIX_CONFIG_DIR` for CLI model commands | BOOT-TIME |
| OS-07 | `crates/hosts/phoenix-cli/src/server/serve.rs:1728` | Canonical `/api/config/models` + `/reload` router over the watched handle | WATCHED |
| OS-08 | `crates/hosts/phoenix-host-composition/src/model_config_plugin.rs:247-265` | Service-key registration at plugin activation (one handle per process) | WATCHED |

## 3. Provider credentials / secrets

| ID | File:line | What it reads | Class |
|---|---|---|---|
| PC-01 | `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:72-80` | `ENV_REGISTRY: OnceLock<EnvRegistry>`: canonical env names from `providers.toml` | BOOT-TIME |
| PC-02 | `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:110-135` | `PHOENIX_PROVIDERS_CONFIG_FILE` + ancestor search for `providers.toml` | BOOT-TIME |
| PC-03 | `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:280-340` | Env presence checks for a provider's key vars (`GOOGLE_*` special cases) | PER-REQUEST |
| PC-04 | `crates/platform/security/phoenix-security/src/secret.rs:12-31,133-138` | `${VAR}` expansion and `Secret::from_env` per resolution | PER-REQUEST |
| PC-05 | `crates/platform/security/phoenix-security/src/secret.rs:286-305` | Auth-store path from `PHOENIX_HOME`/`APPDATA`/`XDG_CONFIG_HOME`/`HOME` | PER-REQUEST |
| PC-06 | `crates/platform/security/phoenix-security/src/secret.rs:103-131` | `phoenix-auth:<provider>` reads the auth-store JSON per resolve | PER-REQUEST |
| PC-07 | `crates/platform/security/phoenix-security/src/credentials.rs:21-30` | `PHOENIX_CREDENTIAL_KEY` per decrypt | PER-REQUEST |
| PC-08 | `crates/platform/security/phoenix-security/src/secrets/plan.rs:101` | `RefSource::Env` lookup per plan resolution | PER-REQUEST |
| PC-09 | `crates/hosts/phoenix-api-execution/src/parity_compat.rs:26-35` | `PHOENIX_CREDENTIAL_KEY` per encrypt | PER-REQUEST |
| PC-10 | `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs:117,1098-1100` | `PHOENIX_CREDENTIAL_KEY`, `PHOENIX_WEBHOOK_SECRET` | PER-REQUEST |
| PC-11 | `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs:1146-1153,1362-1369,1541-1549,1738,1891` | Provider `api_key_env` values, masked keys, `PHOENIX_CREDENTIAL_KEY` presence | PER-REQUEST |
| PC-12 | `crates/hosts/phoenix-api/src/lib.rs:2051` | Provider key presence check via `std::env::var` | PER-REQUEST |
| PC-13 | `crates/hosts/phoenix-api/src/lib.rs:5678,5828-5842` | Clones boot `state.config` then overlays `api_key_env` / credential refs per request | PER-REQUEST |
| PC-14 | `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/peer_repository.rs:19-29,71-79` | `PHOENIX_CREDENTIAL_KEY` per encrypt/decrypt | PER-REQUEST |
| PC-15 | `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:508-559` | `EnvKeyResolver`, `${VAR}` and `*_STREAMING` expansion per provider construction | PER-REQUEST |
| PC-16 | `crates/plugins/agents/phoenix-ai-providers/src/providers/google_vertex.rs:57-89` | `GOOGLE_CLOUD_API_KEY/PROJECT/LOCATION`, `GOOGLE_OAUTH_ACCESS_TOKEN` | PER-REQUEST |
| PC-17 | `crates/plugins/agents/phoenix-ai-providers/src/providers/bedrock/auth.rs:20`; `.../bedrock/mod.rs:197,210,486-489` | AWS profile/region/keys, bearer token, `AWS_BEDROCK_SKIP_AUTH` | PER-REQUEST |
| PC-18 | `crates/plugins/agents/phoenix-ai-providers/src/providers/azure_openai_responses.rs:61,126,136,143` | Deployment map, `AZURE_OPENAI_API_VERSION/BASE_URL/RESOURCE_NAME` | PER-REQUEST |
| PC-19 | `.../openai_completions/mod.rs:241`, `.../anthropic/mod.rs:173`, `.../openai_responses.rs:35` | `PI_CACHE_RETENTION` | PER-REQUEST |
| PC-20 | `crates/plugins/models/phoenix-model-providers/src/providers/openai_live.rs:210-216` | `OPENAI_API_KEY` for the realtime client | PER-REQUEST |
| PC-21 | `crates/plugins/agents/phoenix-ai-utils/src/utils_inner/http.rs:10-30` | Shared reqwest clients via `OnceLock` | BOOT-TIME |
| PC-22 | `crates/plugins/agents/phoenix-ai-utils/src/utils_inner/tls.rs:6-55` | Native/extra certs and WS config `LazyLock` (`NODE_EXTRA_CA_CERTS`) | BOOT-TIME |
| PC-23 | `crates/hosts/phoenix-cli/src/config/auth.rs:9,205-215` | `Config::load` + `PHOENIX_<NAME>` credential override | BOOT-TIME |

## 4. Plugin catalog

| ID | File:line | What it reads | Class |
|---|---|---|---|
| PL-01 | `crates/kernel/phoenix-config/src/lib.rs:147-149` | `plugins: BTreeMap<String, PluginActivation>` + `plugin_composition` from `phoenix.toml` | BOOT-TIME |
| PL-02 | `crates/kernel/phoenix-config/src/lib.rs:1887-1893` | `plugin_composition` validation during `Config::load` | BOOT-TIME |
| PL-03 | `crates/kernel/phoenix-plugins/src/host.rs:1326-1349` | Plugin dir from `PHOENIX_PLUGIN_DIR`, `PHOENIX_HOME`, `APPDATA`, `XDG_CONFIG_HOME`, `HOME` | BOOT-TIME |
| PL-04 | `crates/hosts/phoenix-host-composition/src/lib.rs:677` | Default plugin directory filter | BOOT-TIME |
| PL-05 | `crates/hosts/phoenix-host-composition/src/lib.rs:682-701` | External plugin catalog load + verified mount | BOOT-TIME |
| PL-06 | `crates/hosts/phoenix-host-composition/src/lib.rs:705` | `plugin_config = config.plugins.clone()` | BOOT-TIME |
| PL-07 | `crates/hosts/phoenix-host-composition/src/lib.rs:1325` | `&config.plugin_composition` passed into composition | BOOT-TIME |
| PL-08 | `crates/hosts/phoenix-host-composition/src/lib.rs:1593` | Activation looked up per plugin id | BOOT-TIME |
| PL-09 | `crates/hosts/phoenix-host-composition/src/plugin_surface.rs:106` | `config.plugins.get(id)` per inspection call (reads the boot snapshot) | BOOT-TIME |
| PL-10 | `crates/kernel/phoenix-plugins/src/registry.rs:352-353` | `DEFAULT_STATE_STORE: OnceLock<Arc<dyn PluginStateStore>>` | BOOT-TIME |
| PL-11 | `crates/hosts/phoenix-cli/src/config/plugins.rs:61,184-191` | CLI plugin list/activation reads `Config` + plugin dir | BOOT-TIME |
| PL-12 | `crates/hosts/phoenix-cli/src/server/serve.rs:1311,1390,1413,1486,1712` | Boot `Config` clones handed to plugin/runtime wiring | BOOT-TIME |
| PL-13 | `crates/kernel/phoenix-plugins/src/composition.rs:84` | Composition profile application | BOOT-TIME |
| PL-14 | `crates/plugins/proactive/phoenix-superagent-core/src/plugins/catalog.rs:131-132` | Compiled plugin catalog entry (notify-rs watcher descriptor) | BOOT-TIME |

## 5. Workspace settings

Covers `phoenix.toml` sections (server, tools, commands, agent, security,
permissions, memory, …), identity/endpoint/version/defaults files, home and
`.env` discovery, and per-feature path/policy env vars.

| ID | File:line | What it reads | Class |
|---|---|---|---|
| WS-01 | `crates/kernel/phoenix-config/src/lib.rs:85-166` | Every `Config` section parsed from `phoenix.toml` (server, database, providers, models, tools, security, plugins, …) | BOOT-TIME |
| WS-02 | `crates/kernel/phoenix-config/src/lib.rs:1595-1641` | `Config::load` / `load_with_options` (discovery, TOML layers, env finalize, validate) | BOOT-TIME |
| WS-03 | `crates/kernel/phoenix-config/src/lib.rs:1845-1867` | `PHOENIX_CONFIG` and candidate `phoenix.toml` paths | BOOT-TIME |
| WS-04 | `crates/kernel/phoenix-config/src/lib.rs:1822-1843` | Profile file path under the Phoenix home dir | BOOT-TIME |
| WS-05 | `crates/kernel/phoenix-config/src/lib.rs:1673-1679` | `PHOENIX_SERVICE_STARTUP_GRACE_SECONDS` override | BOOT-TIME |
| WS-06 | `crates/kernel/phoenix-config/src/lib.rs:1762-1766` | `PHOENIX_HOST`, `PHOENIX_PORT` topology overrides | BOOT-TIME |
| WS-07 | `crates/kernel/phoenix-config/src/lib.rs:4483-4523` | `load_dotenv`: `PHOENIX_ENV_FILE` or `.env` + home `.env` | BOOT-TIME |
| WS-08 | `crates/kernel/phoenix-config/src/lib.rs:4511-4518` | Dotenv only sets variables that are not already set | BOOT-TIME |
| WS-09 | `crates/kernel/phoenix-config/src/lib.rs:4525-4537` | `phoenix_home_dir()`: `PHOENIX_HOME`/`APPDATA`/`XDG_CONFIG_HOME`/`HOME`, uncached | PER-REQUEST |
| WS-10 | `crates/kernel/phoenix-config/src/ports.rs:57,103-154` | `ENDPOINTS: OnceLock<Endpoints>` from `endpoints.json` + `PHOENIX_HOST/PORT`, `*_PORT` | BOOT-TIME |
| WS-11 | `crates/kernel/phoenix-config/src/owner.rs:114,158-225` | `OWNER: OnceLock<OwnerConfig>` from `owner.json` + `PHOENIX_LOCAL_OWNER_SCOPE`, `PHOENIX_LEGACY_OWNER`, `PHOENIX_OWNER_ROLE`, `PHOENIX_SESSION_COOKIE` | BOOT-TIME |
| WS-12 | `crates/kernel/phoenix-config/src/versions.rs:41,88-124` | `VERSIONS: OnceLock<Versions>` from `versions.json` + `PHOENIX_*_VERSION` | BOOT-TIME |
| WS-13 | `crates/kernel/phoenix-config/src/defaults.rs:26-55` | `CACHE: OnceLock<Mutex<HashMap<..>>>` of `config/defaults/*.toml`; `PHOENIX_DEFAULTS_DIR` | BOOT-TIME |
| WS-14 | `crates/kernel/phoenix-config/src/profile.rs:139-160` | `llm.yaml` provider-profile registry loaded once | BOOT-TIME |
| WS-15 | `crates/hosts/phoenix-cli/src/main.rs:71,78` | Process entry: `load_dotenv()` then `Config::load()` | BOOT-TIME |
| WS-16 | `crates/hosts/phoenix-cli/src/server/serve.rs:196,209` | `run(config)` / `serve(config)` receive the boot `Config` | BOOT-TIME |
| WS-17 | `crates/hosts/phoenix-cli/src/server/app_server.rs:44,104,177,183` | `Config::load` per app-server entry point | BOOT-TIME |
| WS-18 | `crates/hosts/phoenix-cli/src/server/acp.rs:23,38` | `Config::load` per ACP entry point | BOOT-TIME |
| WS-19 | `crates/hosts/phoenix-cli/src/server/tray.rs:54-63,76-80` | `PHOENIX_CONFIG`/`phoenix.toml` workspace selection; `Config::load` for the server port | BOOT-TIME |
| WS-20 | `crates/hosts/phoenix-cli/src/server/service.rs:261,590,820,863,915,977,1038,1080,1324,1511` | `Config::load` in service install/uninstall/status/paths/log-retention paths | BOOT-TIME |
| WS-21 | `crates/hosts/phoenix-supervisor/src/state.rs:60-75` | `PHOENIX_HOME`/`APPDATA`/`XDG_STATE_HOME`/`HOME` state dir, uncached | PER-REQUEST |
| WS-22 | `crates/hosts/phoenix-supervisor/src/service.rs:416-442` | Config dirs for the supervisor registration | BOOT-TIME |
| WS-23 | `crates/hosts/phoenix-host-composition/src/lib.rs:14-22` | Phoenix home directory for composition | BOOT-TIME |
| WS-24 | `crates/hosts/phoenix-cli/src/commands/config.rs:45-71,470` | `PHOENIX_CONFIG_DIR`, `PHOENIX_HOME`, `APPDATA`, `PHOENIX_ENDPOINTS_FILE` | BOOT-TIME |
| WS-25 | `crates/hosts/phoenix-api-kernel/src/lib.rs:131-138` | `AppStateFields.config: Config` — the immutable snapshot every API handler clones | BOOT-TIME |
| WS-26 | `crates/hosts/phoenix-api/src/lib.rs:4489` | `state.config.security.workspace_roots` per request (boot snapshot) | BOOT-TIME |
| WS-27 | `crates/hosts/phoenix-api/src/lib.rs:1570-1597` | Frontend dir from `PHOENIX_FRONTEND_DIR`, `APPDATA`, `PHOENIX_HOME` | BOOT-TIME |
| WS-28 | `crates/platform/security/phoenix-security/src/execpolicy/layers.rs:25-56` | Exec-policy rules dirs from `APPDATA`, `XDG_CONFIG_HOME`, `HOME`, `PROGRAMDATA` per load | PER-REQUEST |
| WS-29 | `crates/platform/security/phoenix-sandbox/src/windows.rs:68` | `PHOENIX_SANDBOX_HELPER` per sandbox setup | PER-REQUEST |
| WS-30 | `crates/platform/security/phoenix-sandbox/src/windows.rs:359-363` | `PHOENIX_SANDBOX_POLICY` JSON per sandboxed exec | PER-REQUEST |
| WS-31 | `crates/platform/security/phoenix-sandbox/src/state.rs:4-19` | Sandbox state dir from `PHOENIX_HOME`/`APPDATA`/`XDG_STATE_HOME`/`HOME`, uncached | PER-REQUEST |
| WS-32 | `crates/plugins/desktop/phoenix-tui/src/permissions/mod.rs:901-907` | `PHOENIX_PERMISSIONS_DIR` / home permissions dir per call | PER-REQUEST |
| WS-33 | `crates/plugins/tools/phoenix-skills/src/lib.rs:433-439` | Skills config dir from `PHOENIX_HOME`/`APPDATA`/`XDG_CONFIG_HOME`/`HOME` | PER-REQUEST |
| WS-34 | `crates/plugins/tools/phoenix-skills/src/bundled.rs:12` | `BUNDLED_CACHE: OnceLock<Vec<Skill>>` | BOOT-TIME |
| WS-35 | `crates/plugins/scheduling/phoenix-recipes/src/loader.rs:53,82-93` | Recipe path from `PHOENIX_RECIPE_PATH` / home dirs | PER-REQUEST |
| WS-36 | `crates/plugins/scheduling/phoenix-recipes/src/loader.rs:245-249` | `RECIPE_BACKEND` / `MEMORY_RECIPES` `OnceLock`s | BOOT-TIME |
| WS-37 | `crates/plugins/tools/phoenix-voice/src/lib.rs:120,138-170` | `VOICE_CATALOG`, `VOICEBOX_BASE_URL` `OnceLock`s (`PHOENIX_VOICEBOX_URL`, `PHOENIX_ENDPOINTS_FILE`) | BOOT-TIME |
| WS-38 | `crates/kernel/phoenix-core/src/redact.rs:502-535` | `REDACTION_CONFIG: OnceLock<ResolvedConfig>` from `PHOENIX_SECURITY_REDACTION_FILE` or `config/security-redaction.json` | BOOT-TIME |
| WS-39 | `crates/kernel/phoenix-core/src/i18n.rs:163-179` | Locale from `PHOENIX_LANG`, `LC_ALL`, `LC_MESSAGES`, `LANG` per call | PER-REQUEST |
| WS-40 | `crates/plugins/agents/phoenix-context-management/src/templates.rs:9` | `TEMPLATES: OnceLock<HashMap<String, String>>` | BOOT-TIME |
| WS-41 | `crates/platform/storage/phoenix-storage-attachments/src/bucket_store.rs:20` | `PHOENIX_BUCKET_DIR` (fallback `C:/phoenix-bucket`) per call | PER-REQUEST |
| WS-42 | `crates/plugins/tools/phoenix-tools/src/handlers.rs:753` | `TABLE: OnceLock<Vec<(&str, &dyn ToolHandler)>>` | BOOT-TIME |
| WS-43 | `crates/plugins/tools/phoenix-mcp/src/servers/memory/mod.rs:31-34` | `MCP_MEMORY_STORE` / `MEMORY_MCP_FALLBACK` `OnceLock`s | BOOT-TIME |
| WS-44 | `crates/plugins/tools/phoenix-mcp/src/servers/memory_substrate.rs:43` | `PHOENIX_MEMORY_OWNER` per call | PER-REQUEST |
| WS-45 | `crates/plugins/work/phoenix-company-workspace/src/blueprint.rs:39` | `BLUEPRINTS: OnceLock<Vec<CompanyBlueprint>>` | BOOT-TIME |
| WS-46 | `crates/plugins/work/phoenix-company/src/domain/archetype.rs:13` | `ARCHETYPES: OnceLock<Vec<CompanyArchetype>>` | BOOT-TIME |
| WS-47 | `crates/hosts/phoenix-cli/src/commands/config.rs:470` | Generic env-name lookup helper for `config show` | BOOT-TIME |
| WS-48 | `crates/hosts/phoenix-api/src/lib.rs:1802` | `state.config.database.url` per request (boot snapshot) | BOOT-TIME |
| WS-49 | `crates/kernel/phoenix-config/src/lib.rs:2599-2610` | `security.workspace_roots` existence validation at load | BOOT-TIME |
| WS-50 | `crates/hosts/phoenix-cli/src/config/*` (`secrets.rs:21`, `plugins.rs:184`, `models.rs:5,52`, `mcp.rs:6,44,68,112,154`, `features.rs:424`, `auth.rs:9`) | CLI config subcommands re-load `Config` | BOOT-TIME |
| WS-51 | `crates/hosts/phoenix-cli/src/governance/*` (`repair.rs:19,56`, `jobs.rs:9`, `insights.rs:263`, `estop.rs:27,73,90`, `effects.rs:6,53`, `captures.rs:7`, `automations.rs:31`, `audit.rs:11`) | CLI governance subcommands re-load `Config` | BOOT-TIME |
| WS-52 | `crates/hosts/phoenix-cli/src/cognitive/*` (`recipe_run.rs:15,32,46`, `memory.rs:437`, `letta.rs:13`, `harness.rs:15`, `evolution.rs:22`, `context.rs:6,72,139`) | CLI cognitive subcommands re-load `Config` | BOOT-TIME |
| WS-53 | `crates/hosts/phoenix-cli/src/ops/*` (`threads.rs:27`, `sessions.rs:18,65,114`, `queue.rs:6`, `board.rs:6,65`, `kanban.rs:27`, `bots.rs:9`, `capabilities.rs:212`, `apply.rs:29`, `sandbox.rs:201`, `exec.rs:61,68`, `doctor.rs:84`) | CLI ops subcommands re-load `Config` | BOOT-TIME |
| WS-54 | `crates/hosts/phoenix-cli/src/workspace/*` (`trace.rs:8`, `backup.rs:75`, `artifacts.rs:6`) | CLI workspace subcommands re-load `Config` | BOOT-TIME |
| WS-55 | `crates/hosts/phoenix-cli/src/commands/tui.rs:14` | TUI command entry re-loads `Config` | BOOT-TIME |

## 6. Database endpoint / auth

| ID | File:line | What it reads | Class |
|---|---|---|---|
| DB-01 | `crates/platform/storage/phoenix-surreal-engine/src/config.rs:46-77` | `apply_env_overrides`: `PHOENIX_SURREAL_ENDPOINT/PATH/NAMESPACE/DATABASE/USERNAME/PASSWORD` | BOOT-TIME |
| DB-02 | `crates/platform/storage/phoenix-surreal-engine/src/config.rs:79-93` | `resolve_credentials`: `env:`/`file:` references for username/password | BOOT-TIME |
| DB-03 | `crates/platform/storage/phoenix-surreal-engine/src/config.rs:145-169` | `SurrealEndpoint::from_environment`: `PHOENIX_SURREAL_ENDPOINT`, `PHOENIX_ENDPOINTS_FILE`, `endpoints.json` | PER-REQUEST |
| DB-04 | `crates/platform/storage/phoenix-surreal-engine/src/config.rs:219-224` | `non_empty_var` helper (uncached env read) | PER-REQUEST |
| DB-05 | `crates/platform/storage/phoenix-surreal-engine/src/config.rs:300-340` | `SurrealConfig::from_settings` falls back to `from_environment` | BOOT-TIME |
| DB-06 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:52-58` | `PHOENIX_SCHEMA_MIGRATE_ON_START` (`validate` vs apply) | BOOT-TIME |
| DB-07 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:99-103` | `PHOENIX_LEGACY_SCHEMA_INIT` | BOOT-TIME |
| DB-08 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:105-136` | `PHOENIX_OWNER_FILE`, `PHOENIX_HOME`, `APPDATA`, `HOME`, exe dir → `owner.json` candidates, per call | PER-REQUEST |
| DB-09 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:194-204` | `PHOENIX_LOCAL_OWNER_SCOPE`, `PHOENIX_LEGACY_OWNER` overrides | PER-REQUEST |
| DB-10 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:213-221` | `configured_owner()` re-resolves env + `owner.json` on every call (no cache) | PER-REQUEST |
| DB-11 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:223-247` | `PHOENIX_RETENTION_EVENT_DAYS`, `PHOENIX_RETENTION_MESSAGE_DAYS` | BOOT-TIME |
| DB-12 | `crates/kernel/phoenix-config/src/lib.rs:1879-1886` | `Config::validate` calls `SurrealConfig::from_settings` | BOOT-TIME |
| DB-13 | `crates/hosts/phoenix-cli/src/server/serve.rs:294-301` | `from_settings` + open Surreal repositories | BOOT-TIME |
| DB-14 | `crates/hosts/phoenix-cli/src/server/store.rs:76` | `PHOENIX_SURREAL_ENDPOINT` for the datastore task | BOOT-TIME |
| DB-15 | `crates/platform/durable/phoenix-durable-plugin/src/plugin.rs:94-119` | `configured_surreal_endpoint` (`PHOENIX_SURREAL_ENDPOINT`, `PHOENIX_ENDPOINTS_FILE`, `endpoints.json`) | BOOT-TIME |
| DB-16 | `crates/platform/storage/phoenix-storage-schema/src/migrations.rs:124-134` | `PHOENIX_STORAGE_CONSOLIDATION` boot opt-in | BOOT-TIME |
| DB-17 | `crates/platform/storage/phoenix-storage-schema/src/migrations.rs:745-755,1442` | `PHOENIX_MIGRATION_REBASELINE` | BOOT-TIME |
| DB-18 | `crates/platform/storage/phoenix-storage-schema/src/execution_schema.rs:10` | `EXECUTION_SCHEMA_CACHE: OnceLock<Vec<&'static str>>` | BOOT-TIME |
| DB-19 | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:2093-2094` | `MIGRATION_EVENT_CAPTURE: OnceLock<MigrationEventCapture>` | BOOT-TIME |
| DB-20 | `crates/hosts/phoenix-api/src/lib.rs:1802` | `state.config.database.url` per request (boot snapshot) | BOOT-TIME |
| DB-21 | `crates/hosts/phoenix-cli` DB entry points (`workspace/db.rs:17`, `workspace/backup.rs:7,75`, `governance/repair.rs:8`, `jobs.rs:14`, `insights.rs:268`, `estop.rs:8`, `audit.rs:19`, `ops/threads.rs:13`, `sessions.rs:7`, `config/auth.rs:10`, `cognitive/memory.rs:24,357`, `ops/exec.rs:335`, `doctor.rs:283,516,690`, `capabilities.rs:200,1172`) and `crates/plugins/memory/phoenix-memory-cognition-engine/src/cognition_engine/core/service.rs:690` | `SurrealConfig::from_settings` per command/service construction | BOOT-TIME |
| DB-22 | `crates/plugins/proactive/phoenix-superagent/src/realtime.rs:283` | `PHOENIX_SURREAL_ENDPOINT` when starting the realtime watcher | BOOT-TIME |

## 7. Feature flags

Database-related flags are counted in section 6 (`DB-06`, `DB-07`, `DB-16`,
`DB-17`) and are not duplicated here.

| ID | File:line | What it reads | Class |
|---|---|---|---|
| FF-01 | `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:29-41` | `PHOENIX_MODEL_CONFIG_V2` | PER-REQUEST |
| FF-02 | `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:86-96` | `PHOENIX_MODEL_CONFIG_V2` | PER-REQUEST |
| FF-03 | `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs:63-66` | `PHOENIX_MODEL_CONFIG_V2` | PER-REQUEST |
| FF-04 | `crates/kernel/phoenix-core/src/cost.rs:172-184` | `PHOENIX_MODEL_CONFIG_V2` | PER-REQUEST |
| FF-05 | `crates/plugins/protocols/phoenix-acp/src/core/mod.rs:155-184` | `PHOENIX_COLLABORATION_A2A_USE_CORE`, `PHOENIX_PROTOCOLS_ACP_USE_CORE` (cached in `AtomicI8` slots) | BOOT-TIME |
| FF-06 | `crates/hosts/phoenix-cli/src/server/service.rs:41,1093` | `PHOENIX_SERVICE_FORCE` | BOOT-TIME |
| FF-07 | `crates/contracts/phoenix-provider-contracts/src/retry.rs:239` | `PHOENIX_PROVIDER_SKIP_BACKOFF` | PER-REQUEST |
| FF-08 | `crates/platform/security/phoenix-sandbox-proxy/src/proxy/env.rs:33,90` | `PHOENIX_NETWORK_ALLOW_LOCAL_BINDING` | PER-REQUEST |
| FF-09 | `crates/plugins/models/phoenix-models/src/model_catalog/offline.rs:2-10` | `PI_OFFLINE` | PER-REQUEST |
| FF-10 | `crates/plugins/agents/phoenix-ai-providers/src/providers/openai_completions/mod.rs:241` | `PI_CACHE_RETENTION` | PER-REQUEST |
| FF-11 | `crates/plugins/agents/phoenix-ai-providers/src/providers/anthropic/mod.rs:173` | `PI_CACHE_RETENTION` | PER-REQUEST |
| FF-12 | `crates/plugins/agents/phoenix-ai-providers/src/providers/openai_responses.rs:35` | `PI_CACHE_RETENTION` | PER-REQUEST |
| FF-13 | `crates/plugins/agents/phoenix-ai-providers/src/providers/bedrock/mod.rs:277` | `PI_CACHE_RETENTION` | PER-REQUEST |
| FF-14 | `crates/plugins/desktop/phoenix-tui-render/src/support/color.rs:13,28-36` | `PHOENIX_GLYPH_SAFE_MODE` cached in `OnceLock<ColorCapability>` | BOOT-TIME |
| FF-15 | `crates/plugins/memory/phoenix-memory-letta/src/letta/dreaming.rs:72,85` | `PHOENIX_DREAM_AUTO_APPLY`, `PHOENIX_DREAM_MODEL` | PER-REQUEST |
| FF-16 | `crates/kernel/phoenix-config/src/config_schema.rs:250` | `PHOENIX_EMIT_CONFIG_SCHEMA` | BOOT-TIME |
| FF-17 | `crates/hosts/phoenix-api/src/routes/models_quota_claims.rs:19-22,69-80` | `PHOENIX_QUOTA_CLAIMS_FILE`, cached in `CLAIMS: OnceLock<Value>` | BOOT-TIME |
| FF-18 | `crates/contracts/phoenix-agent-types/src/themes.rs:3` | `PHOENIX_THEME_JSON` compiled theme (`include_str!`) | BOOT-TIME |
| FF-19 | `crates/plugins/desktop/phoenix-agent-terminal-ui/src/theme.rs:881-889` | `PHOENIX_JSON` theme constant | BOOT-TIME |

## Highest-value reload targets (ranked)

Ranking by user-visible benefit (what actually changes without a restart),
number of boot-time readers affected, and risk.

1. **The `Config` snapshot itself** (`WS-01`, `WS-25`, `MC-07`, `MC-30`,
   `OS-01`, `OS-03`). `apply_authority` folds the model authority into `Config`
   only when `Config::load` runs, and `AppState.config` is an immutable boot
   value. The watcher updates `ModelConfigHandle` but the API, agent runner and
   model router keep the boot-time `models`, `providers` and `default_model`.
   Until `Config` is replaced by an atomically swapped runtime snapshot, the
   existing watcher cannot deliver the plan's acceptance criterion ("add a
   model → appears in `/api/models`"). Highest value by a wide margin.
2. **Provider API keys frozen in `Config.providers[].api_key`** (`PC-13`,
   `PC-15`, `PC-01`, `MC-07`). Keys are resolved from env/file at boot
   (`lib.rs:3761-3783`, `model_authority.rs:240-244`) and stored in the boot
   `Config`. Per-call env reads already exist on admin/test paths
   (`PC-03`…`PC-12`), but the running router uses the boot secret, so rotating a
   key still needs a restart. A `SecretRef` resolved at call time (plan Phase 2)
   is the second-highest-value change.
3. **Provider presets and provider-definition caches** (`MC-08`, `MC-09`,
   `MC-21`, `PC-01`, `MC-22`). `PRESETS_FROM_AUTHORITY`,
   `CONFIG_PROVIDER_DEFINITIONS` and `ENV_REGISTRY` are one-shot `OnceLock`s;
   a provider added or renamed in `providers.toml` is invisible until restart
   even though the file is watched.
4. **Plugin catalog and enablement** (`PL-01`…`PL-14`). Entirely boot-time:
   enabling/disabling a plugin or changing its activation needs a restart.
   Valuable (plan Phase 4) but a larger change because activation has side
   effects (tools, routes, services).
5. **Workspace settings** (`WS-01`, `WS-02`, `WS-25`, `WS-26`). Workspace
   roots, tool limits, commands and agent settings are frozen in `AppState`.
   Medium value: they change rarely, but re-reading a validated snapshot per
   request is cheap once target 1 exists.
6. **Database endpoint/auth** (`DB-01`…`DB-13`). Boot by nature (connection
   pool, migrations). `configured_owner()` already re-reads per call, which is
   the right pattern; endpoint/credential changes reasonably remain
   restart-scoped in this plan.
7. **Ports / owner / versions / defaults `OnceLock`s and `MODEL_COUNT`**
   (`WS-10`…`WS-13`, `MC-28`). Low churn, restart acceptable. `MODEL_COUNT`
   has no Rust consumer, so retiring it (plan Phase 5) is low-risk but yields no
   user-visible reload benefit by itself.

## Appendix: raw search counts and exclusions

Raw `rg` line hits over `crates/**/*.rs` (including tests):

| Pattern | Lines | Notes |
|---|---:|---|
| `Config::load(` | 65 | 64 in `phoenix-cli`, 1 test in `phoenix-durable-storage`; plus 4 `Config::load_with_options` in `phoenix-cli` |
| `from_env(` | 8 | `phoenix-config` model service, `phoenix-agent-types` update budget, provider helpers |
| `std::env::var` / `env::var(` / `env::var_os(` | 415 | Config-relevant subset is the tables above; the majority is presentation/platform noise |
| `OnceLock` / `LazyLock` / `lazy_static` | 300+ (truncated) | Only ~22 cache configuration; most are regexes, clients and per-process registries |
| `models.toml` / `providers.toml` / `phoenix.toml` / `operator.toml` | 112 | Mostly comments, error strings, tests and docs |
| `notify` / `watch(` / `Watcher` | 251 | Only the model-config watcher watches configuration (see the watcher table) |

Excluded as non-configuration noise (not row-listed):

- **Terminal/presentation detection**: `TERM`, `COLORTERM`, `TERM_PROGRAM`,
  `TMUX`, `KITTY_WINDOW_ID`, `COLORFGBG`, clipboard/editor/hyperlink probes in
  `phoenix-tui*`, `phoenix-agent-terminal-ui`, `phoenix-tui-render`,
  `phoenix-tui-palette`.
- **Standard path variables** used only to locate home directories:
  `HOME`, `USERPROFILE`, `HOMEDRIVE`/`HOMEPATH`, `ProgramFiles`, `PATH`,
  `SystemRoot` (the config-discovery uses of `PHOENIX_HOME`/`APPDATA`/
  `XDG_CONFIG_HOME`/`HOME` are listed above).
- **Subprocess environment passthrough**: `std::env::vars*()` in daemon launch,
  harness substrates and code-exec plugins.
- **Test fixtures and test-only env vars**: all `*_TEST_*`, `PHOENIX_TEST_*`,
  `temp_env_scope` blocks, and the test-only `Config::load`/`from_settings`
  sites (`phoenix-durable-storage/src/backend.rs:727`,
  `phoenix-storage-core-repos/src/repositories/unification.rs:939,961`,
  `phoenix-storage-misc-repos/src/repositories/bot_config_repository.rs:279,301`,
  `phoenix-api/src/lib.rs:8837`).
- **Build scripts** (`build.rs` env reads) are compile-time, not runtime
  configuration.
