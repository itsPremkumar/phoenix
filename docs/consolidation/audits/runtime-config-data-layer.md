# Runtime configuration opportunity analysis - data and asset layer

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. Status: **AUDIT ONLY - no cargo command was run and no source
file was edited for this document.** Evidence is file reads, `glob` and `rg`
over the working tree.

Scope: the DATA/ASSET layer of runtime configuration - `config/`, `seed/`,
`config/migrations/`, and every other TOML/JSON/MD/YAML file that runtime code
reads or that duplicates a fact the running system must know. This document
does not repeat the item-level analysis of its three inputs:

- Specification: `docs/superpowers/specs/2026-12-06-runtime-configuration-spec.md`
  (committed `e7f44c41`) - cited as **Spec** with its `RC-*` ids.
- Read inventory: `docs/consolidation/audits/config-read-inventory.md`
  (committed `85bdb01c`) - cited as **Inv** with its `MC-*`, `PC-*`, `OS-*`,
  `PL-*`, `WS-*`, `DB-*`, `FF-*` ids.
- Plan: `docs/superpowers/plans/2026-12-06-runtime-configuration-plan.md`
  (committed `81291f66`) - cited as **Plan**.

Repository constraints: root `AGENTS.md` (external SurrealDB only, no embedded
engine; `phoenix.toml`, `.env` and `operator.toml` are read-only to tooling;
evidence before success claims).

## How to read this document

One table row = one file or one explicitly enumerated group. Counts are rows,
not raw files; where a group contains several files the raw count is written in
the row. A file belongs to exactly one bucket:

| Bucket | Meaning |
|---|---|
| **A - TRUE RUNTIME** | Should reload live through the runtime snapshot; the next request/run/tick sees the new value. |
| **B - RECONNECT** | Runtime data whose change needs a component rebuilt or re-established (client, pool, router, watcher target), not a process restart. |
| **C - RESTART-BOUND BY NATURE** | Must not hot reload: migrations, ports, identity baked into DDL, compiled assets, the binary. |
| **D - DEV-ONLY / NOT PRODUCTION DATA** | Templates, seeds, fixtures, QA ledgers, editor schemas; should never be consumed by a production install. |
| **E - GENERATED CACHE** | Never hand-edited; regenerate from its authority. Being generated does not make it runtime input. |
| **F - DOCS** | Markdown that restates facts which should be generated or linked, not maintained by hand. |

Priority: **P0** correctness/security-critical or blocks the whole reload story;
**P1** high operator value or high drift risk; **P2** medium; **P3** low.

Raw footprint measured for this audit:

| Area | Files | Notes |
|---|---:|---|
| `config/` (recursive) | 62 | 9 root JSON/TOML/ENV files plus 33 migrations, 5 defaults, 3 themes, 2 catalog JSON, 3 generated, 9 QA, 4+1 schemas, 1 spec, 1 operator template |
| `seed/` (recursive) | 62 | 8 `.surql`, 1 importer, 1 README, 52 Markdown/TS/RS/JSON data files |
| `config/models.toml` | 1 | 4,329,910 B, 8,875 `[[models]]`, 9 aliases |
| `config/providers.toml` | 1 | 61,368 B, 232 `[[providers]]` |
| `config/generated/{model-catalog,model-pricing}.json` | 2 | 6,226,976 B and 1,104,198 B |

## Summary - bucket counts

| Bucket | Rows | Raw files represented (approx.) | Headline |
|---|---:|---:|---|
| A - true runtime | 8 | 12 | Only the two model authorities plus workspace/operator files belong here; none is fully live today. |
| B - reconnect | 2 | 2 | Endpoint topology and LLM profiles need a component rebuild, not a restart. |
| C - restart-bound by nature | 6 | 40 | 33 migrations plus owner identity and compiled assets. |
| D - dev-only | 19 | 75 | Seeds, templates, editor schemas, specs and QA authority files. |
| E - generated cache | 17 | 17 | Model catalog/pricing, QA manifests, generated Rust/JS rules, generated docs. |
| F - docs | 8 | 8 | Markdown that restates runtime counts and stale mechanisms. |
| **Total** | **60** | | |

Headline findings:

1. **Only `models.toml` and `providers.toml` are watched, and the watched value
   reaches only the provider-overlay seam and `/api/config/models`** (Inv
   headline, confirmed again here at file level). Every other data file is read
   through a boot `OnceLock` or the boot `Config`.
2. **The authorities already disagree with themselves.** `config/models.toml`
   header says 8,874 canonical ids while the file has 8,875 blocks;
   `config/providers.toml` header says 205 providers while the file has 232;
   `config/operator/models.example.toml` and `README.md` still say 8,874.
3. **The 33 migrations are correctly restart-bound**: embedded with
   `include_str!`, applied at startup, append-only enforced by checksum. They
   should never become runtime data.
4. **`seed/` is unsafe by default in production and is also misdocumented**:
   `seed/README.md` (and `import.ps1` itself) say the database launcher imports
   it, but no script in the tree calls it. If run, the first invocation writes
   demo/company/skill/config rows into whatever database the endpoint points
   at, with a per-user marker rather than a per-database one.
5. **The production package and the runtime path lookups disagree.** Packaging
   stages `config/models.toml` and `config/{model-catalog,model-pricing}.json`,
   but the locator searches `.phoenix/`, `$PHOENIX_HOME` or the compile-time
   `CARGO_MANIFEST_DIR/config`, and the catalog loader searches
   `config/generated/*.json`. This is a code-path observation, not a runtime
   test (see "Packaging path contract").

---

## A - TRUE RUNTIME

| ID | File/group | What it carries | Reader (code path) | Current reload behavior | Mechanism | Priority | Risk if it drifts |
|---|---|---|---|---|---|---|---|
| A1 | `config/models.toml` | 8,875 model facts (canonical id, upstream name, display name, context/max-output, cost per million with tiers, capabilities, tags, enabled) plus 9 global aliases | `phoenix-config/src/model_config/{locator,loader}.rs` (watched); `model_authority::apply_authority` into `Config.models` at boot (Inv MC-07); `/api/models` reads `state.config.models` (MC-30); `scripts/generate-model-config.mjs` produces the JSON caches | Watched by a 250 ms poll/1 s debounce/SHA gate, but the handle is consumed only by the provider overlay and `/api/config/models` | Coordinator snapshot swap (Spec RC-MC-01/02); admin `PUT /api/admin/config/model_catalog`; keep the existing watcher as the file source | P0 | New model invisible until restart; router and `/api/models` disagree with the live handle; stale header count (8,874 vs 8,875) already wrong |
| A2 | `config/providers.toml` | 232 provider identities: id, display name, one base URL, `api_key_env` NAME, wire protocol, auth type, aliases, enabled, `extra_env`, `[shared_env]` | Model-config loader; `CONFIG_PROVIDER_DEFINITIONS` `OnceLock` (`declarative_loader.rs`, Inv MC-21); `ENV_REGISTRY` `OnceLock` (`env_api_keys.rs`, PC-01); `PRESETS_FROM_AUTHORITY` `OnceLock` (MC-08); canonical catalog `Lazy` (MC-25) | Watched file, but every derived cache is one-shot and never invalidated | Generation-keyed caches; reconnect provider clients on base-URL/enable change; admin `PUT` | P0 | A provider added or renamed is invisible; a changed env name or URL stays wrong for the process lifetime; header says 205 while 232 exist |
| A3 | `config/security-redaction.json` | Secret prefixes, patterns and redaction settings used in logs/SSE | `phoenix-core/src/redact.rs:509` via `REDACTION_CONFIG` `OnceLock`; compiled fallbacks at `redact.rs:12` | First use, cached forever; file is not in the production package so fallbacks apply | Snapshot section; compile and validate regexes before swap; keep fallback on parse error | P2 | A new secret format is not redacted until restart; log/SSE leak |
| A4 | `config/defaults/*.toml` (5 files: service, memory, harness, autonomy, agent) | Serde default values for hundreds of keys | `phoenix-config/src/defaults.rs` `CACHE: OnceLock<Mutex<HashMap>>`; `PHOENIX_DEFAULTS_DIR` override (Inv WS-13) | Boot; a test asserts every Rust literal matches the TOML; directory is not shipped | Fold into the snapshot defaults section, or decide explicitly that compiled fallbacks are the production truth | P2 | TOML and Rust fallback disagree (only CI catches it); packaged install silently ignores operator edits |
| A5 | `config/catalogs/voice_models.json` | Per-engine STT/TTS model and voice defaults | `phoenix-voice/src/lib.rs` `VOICE_CATALOG` `OnceLock`; `VOICE_MODELS_FILE` override; shipped in the production package | First use, cached forever | Snapshot section with engine-key validation | P3 | New engine default not applied until restart |
| A6 | `config/catalogs/quota-claims.json` | Provider free-tier claims, tier labels, APEX mission budgets | `phoenix-api/src/routes/models_quota_claims.rs` `CLAIMS` `OnceLock`; `PHOENIX_QUOTA_CLAIMS_FILE`; CLI config commands also read it | First call, cached forever; file is not shipped | Workspace/snapshot section or keep as operator file; expose normalized read-only data | P3 | UI claims and mission budgets stale; packaged install returns an empty response |
| A7 | `phoenix.toml` (workspace layer) | Every workspace Config section (server, tools, security, permissions, memory, plugins, observability, delegation, ...) | `Config::load` (Inv WS-01/02) into `AppState.config` (WS-25) and dozens of boot clones | Boot only; there is no watcher for it | Spec RC-WS, RC-SEC, RC-LIM: workspace layer in the coordinator | P1 | Operator edits need a restart; this is the largest boot snapshot after the model authority |
| A8 | `commands.toml` (operator path) | Slash-command catalog | `phoenix-api-integrations/src/commands.rs:61` `CommandCatalog::load`; path from `defaults.commands_path` | Boot | Snapshot section with entry validation | P3 | Command edits need a restart |

## B - RECONNECT

| ID | File/group | What it carries | Reader (code path) | Current reload behavior | Mechanism | Priority | Risk if it drifts |
|---|---|---|---|---|---|---|---|
| B1 | `config/endpoints.json` | Host plus 8 ports: phoenix, dev_ui, surreal, ollama, lm_studio, vllm, peer_hints, otlp | `phoenix-config/src/ports.rs` `ENDPOINTS` `OnceLock` (Inv WS-10); `SurrealEndpoint::from_environment` per call (DB-03); `phoenix-durable-plugin` (DB-15); superagent realtime (DB-22); PowerShell `Phoenix.Config.ps1` | OnceLock for product endpoints; DB endpoint re-read per call; listener ports bound once | Split: listener ports are restart-bound (C subset), outbound/DB endpoints reconnect; validate one file into one snapshot | P1 | Two consumers see different ports; packaged install has no file so compiled fallbacks apply; the `phoenix`/`dev_ui` listeners cannot move without restart |
| B2 | `llm.yaml` (operator/workspace file, when present) | Provider profiles: base URLs, env names, active profile | `phoenix-config/src/profile.rs:139-160` loaded once; `PHOENIX_LLM_PROFILE` selects one (Inv OS-02) | Boot | Reconnect provider clients on change; validate every profile reference | P2 | Profile edits invisible until restart |

## C - RESTART-BOUND BY NATURE

| ID | File/group | What it carries | Reader (code path) | Current reload behavior | Mechanism | Priority | Risk if it drifts |
|---|---|---|---|---|---|---|---|
| C1 | `config/migrations/*.surql` (33 files; `0103_runtime_config.surql` is currently untracked) | Append-only DDL and data migrations, owner tokens `__PHOENIX_OWNER__`/`__PHOENIX_LEGACY_OWNER__` | `phoenix-storage-schema/src/migrations.rs` embeds every file with `include_str!`; `phoenix-surreal-engine/src/connection/mod.rs` verifies the ledger and applies pending versions at open | Compiled in; applied at startup; `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` refuses to start with pending migrations; `PHOENIX_MIGRATION_REBASELINE=1` is the only audited re-baseline | None - never runtime. Read-only status through `phoenix db status`; the policy env stays boot-only | P0 | Editing an applied file fails closed (good); but any edit requires a rebuild and a deliberate ledger decision, never a hot reload |
| C2 | `config/catalogs/themes/{phoenix,dark,light}.json` | UI theme color tokens | `phoenix-agent-types/src/themes.rs` `include_str!` into TUI theme constants | Compiled into the binary | None in this cycle; a later runtime theme catalog would be a new feature | P3 | Theme edit requires a rebuild |
| C3 | `config/schemas/user-theme.schema.json` | JSON schema for user theme overlays | `phoenix-tui-palette/src/palette/user_theme.rs:12` `include_str!` | Compiled into the binary | None; it is a contract for persisted user data | P3 | Schema edit requires a rebuild |
| C4 | `config/owner.json` | `local_owner_scope`, `legacy_owner`, `owner_role`, `session_cookie` | `phoenix-config/src/owner.rs` `OWNER` `OnceLock` (Inv WS-11); DB connection owner candidates per call (DB-08/DB-10); migration owner substitution; `seed/import.ps1` substitution | OnceLock, plus per-call in the DB layer; values are baked into DDL and stored rows | None hot. Treat as install identity: change only with a migration and a restart | P1 | Changing it live splits data across owner scopes and causes migration/default mismatch |
| C5 | `config/versions.json` | node, bun, rust, surrealdb versions | `phoenix-config/src/versions.rs` `VERSIONS` `OnceLock` (Inv WS-12); sidecar launcher; tests compare `rust-toolchain.toml` | Boot | None; better derived from toolchain/manifests at build time | P3 | Installer and runtime disagree about the sidecar version |
| C6 | `crates/OWNERS.toml` | Crate ownership manifest | `phoenix-cli/src/ops/crates.rs:4` `include_str!` | Compiled into the CLI | None | P3 | Ownership edit requires a rebuild |

## D - DEV-ONLY / NOT PRODUCTION DATA

| ID | File/group | What it carries | Reader (code path) | Current reload behavior | Mechanism | Priority | Risk if it drifts |
|---|---|---|---|---|---|---|---|
| D1 | `config/schema/*.schema.json` (4: models, providers, operator, endpoints) | Editor JSON schemas for the authority files | Editor `#:schema` headers; `scripts/check-model-config.mjs` walks `config/schema`; docs | Not read by production runtime | Generate from `phoenix-model-config/src/schema.rs` (or delete); never ship | P2 | Schema disagrees with the Rust types (already documented drift), misleading editors and reviewers |
| D2 | `config/spec/model-config-invariants.json` | Validation-rule data (codes, patterns, decisions, paths) plus model/provider counts | `scripts/check-model-config.mjs`, `scripts/generate-model-config.mjs`, `scripts/generate-model-rules.mjs`; generated into Rust and JS rules | Dev/CI only | Keep as the dev rule authority; move counts out or derive them from the catalog | P2 | Counts stale against the catalog; generated consumers drift if not regenerated |
| D3 | `config/qa/registration-waivers.json` | Time-boxed, evidence-backed waivers for unresolved plugin registration sites | `scripts/qa-plugin-reachability.ps1`; `include_str!` in `phoenix-host-composition` tests only | Dev/CI | None; never ship | P3 | Waiver expiry unnoticed; test-only embed means it cannot affect production |
| D4 | `config/protocol.json` | Storage keys, invite scheme, SSE payload keys | `frontend/src/lib/generated/protocol.ts` generator; no Rust consumer | Build-time | Keep as the wire-contract authority and regenerate the TS | P3 | Frontend and backend disagree on a storage/SSE key |
| D5 | `config/repo.json` | Repository slug, publisher, app name | PowerShell installers through `Phoenix.Repo.ps1` | Install-time | None | P3 | Installer downloads from the wrong repo |
| D6 | `config/secrets.example.env` | Env NAMES only, blank values | I5 parity gate (`E_ENV_TEMPLATE_PARITY`), docs | CI | Keep the template; never put values in it | P2 | `.env.example` and this mirror diverge, failing the gate or hiding a required key |
| D7 | `seed/00*.surql` (8 files) | 16 `skill_doc`, 4 `prompt_template`, 2 `soul_doc`, 2 groups + 5 group docs, 2 projects + 2 crew, 4 tasks, 1 company doc, 7 `kv` runtime-config rows (blueprints, archetypes, free models, project templates, compaction prompts) | Only `seed/import.ps1`; no Rust or TypeScript consumer | Manual import, marker-gated | Dev-only. Require an explicit env plus a per-database marker; never auto-run for a production install | P2 | UPSERTs overwrite operator/bundled records; demo company/kanban data appears in a real DB |
| D8 | `seed/import.ps1` | Importer: owner substitution, health wait, retry, marker | Manual; no current launcher call in the tree (README claim is stale) | Runs on first invocation per user regardless of target DB; `PHOENIX_SEED_FORCE=1` re-applies | Require `PHOENIX_SEED=dev` (or equivalent) and a marker keyed by endpoint/namespace/database; print the target | P1 | First run against a production endpoint inserts demo data; marker is per-`%APPDATA%`, not per-database |
| D9 | `seed-import.done` marker (outside the repo, `%APPDATA%\phoenix`) | Completion timestamp | `seed/import.ps1:44-48` | Per-user | Move the marker into the database or key it by endpoint/namespace/database | P2 | A different database looks "already seeded" (skips) or the same database is re-seeded after a profile change |
| D10 | `seed/templates/project-templates.json` and `seed/templates/blueprints.rs` | Project-template catalog (source of the frontend generated TS); company blueprint definitions | Frontend generator/test reads the JSON; `blueprints.rs` has no consumer found in `crates/` | Build-time/manual | Keep the JSON as authority and add the missing generator; retire or wire `blueprints.rs` | P3 | Generated TS drifts from the JSON; dead Rust file implies a consumer that does not exist |
| D11 | `seed/frontend-demo/demo-data.ts` | Sample entities for the gated Overview preview | Frontend demo only | Dev | None | P3 | Demo data leaks into a real UI path |
| D12 | `seed/skills/**` (16) and `seed/prompt-templates/**` (4) | Source copies of the skills and prompts also embedded in `001_skills.surql`/`002_prompt_templates.surql` | No consumer found | None | Pick one authority (files or `.surql`) and delete or generate the other | P2 | Two copies drift; edits to the Markdown do nothing |
| D13 | `seed/brain-templates/**` (26: runtime 9, shim 9, skills 8) | Brain instruction templates and skill templates | No consumer (the former brain agent crate is gone) | None | Delete or document as reference | P3 | Readers assume these are live brain files |
| D14 | `seed/mcp-tutorials/**` (2) and `seed/scripts/**` (1) | Tutorials and a completion-demo script | Docs/manual | None | None | P3 | Stale tutorials |
| D15 | `config/operator/models.example.toml` | Operator template: profiles, per-model caps, budgets, comments | `model_config/locator.rs` `OPERATOR_TEMPLATE` when no `operator.toml` exists; packaged as `config/operator.toml.example` | Boot fallback | Keep the template; validate it in CI; fix the 8,874 count | P2 | Template drifts from the schema and from the catalog count; operators copy wrong caps |
| D16 | `phoenix.toml.example` | Full workspace template | Test `shipped_example_config_parses_and_validates` (`include_str!`); installers copy it to `phoenix.toml` | Build/test time | Generate or validate against `Config` in CI | P2 | Template drifts from the live config (documented R01) |
| D17 | `deploy/phoenix.production.toml` | Reference production profile (server, auth, database, ...) | `scripts/package-production.mjs` copies it to the package's `phoenix.toml.example` | Packaging | Derive from the example plus an overlay; validate at packaging | P2 | The shipped profile differs from the tested one |
| D18 | `.env` (live, read-only) and `.env.example` | Secret values / env names | `load_dotenv` (Inv WS-07); provider resolution | Boot | Secret sources per Spec section 5; keep names in the templates | P2 | Secrets in a plain file; template drift |
| D19 | `config/catalogs/providers/` (optional, currently absent) | Legacy per-provider JSON catalogs | Referenced by `config_schema.rs` as an optional directory | None | Drop the rule or document the legacy path | P3 | A legacy drop-in silently changes provider data |

## E - GENERATED CACHE

| ID | File/group | What it carries | Reader (code path) | Current reload behavior | Mechanism | Priority | Risk if it drifts |
|---|---|---|---|---|---|---|---|
| E1 | `config/generated/model-catalog.json` | Generated full catalog (8,875 models, 9 aliases, 232 providers) | `phoenix-models/src/model_catalog/chain.rs` re-reads it on every resolve (Inv MC-14); `transports.rs`; `phoenix-provider-contracts` registry at boot (MC-24); `phoenix-config` loader at boot (MC-04) | Hot in one path, boot-cached in others | Keep generated; ensure every reader looks at one path and one generation; never hand-edit | P1 | Two readers disagree (one hot, one boot); the packaged path does not match the loader path |
| E2 | `config/generated/model-pricing.json` | Exact-id price map | `phoenix-core/src/cost.rs` `GeneratedPricingHandle::from_runtime_disk()` per cost call (re-parses the whole 1.1 MB file every call) | Per call, no cache | Cache by (path, len, mtime) or fold into the catalog snapshot; ship at the expected path | P1 | Wrong path falls back to legacy pricing; per-call parse cost |
| E3 | `config/generated/catalog-manifest.json` | Source/output hashes and counts | No Rust consumer; JS generator/check and packaging fingerprint | Build-time | Keep build-time; use it for a startup drift warning only if desired | P3 | Nobody notices a stale hash until CI |
| E4 | `config/qa/config-schema.json` | Serialized Rust config schema | Test compare in `config_schema.rs:242-258`; `scripts/config-schema-check.mjs` | CI | Regenerate from Rust only | P3 | CI fails or a stale schema validates wrong data |
| E5 | `config/qa/status.json` | Aggregate of all QA gate summaries plus source state | `scripts/production-inventory.mjs` renders `docs/STATUS.md` | CI | Regenerate only; never runtime | P3 | Status page lies |
| E6 | `config/qa/endpoint-manifest.json` | 839 endpoints with crate and file | Agent-evals feature test; docs | CI | Regenerate from the router | P3 | Coverage map misses a route |
| E7 | `config/qa/mirror-manifest.json` | 573 mirror files with measurements plus human triage labels | QA gates | CI | Split generated measurements from triage authority | P3 | Triage lost on regeneration |
| E8 | `config/qa/plugin-format-ledger.json` | Baseline plus current plugin-format snapshot | `scripts/qa-plugin-format.ps1` | CI | Split the baseline (review-gated) from the snapshot (generated) | P3 | A regeneration silently rewrites the baseline |
| E9 | `config/qa/plugin-reachability.json` | Plugin reachability report | QA gate plus waivers | CI | Regenerate | P3 | Gate decisions based on stale reachability |
| E10 | `config/qa/baseline-get.json` | GET endpoint baseline | QA gate | CI | Regenerate | P3 | Route regression missed |
| E11 | `config/qa/delete-gate-check-all.json` | Delete-gate decisions | QA | CI | Regenerate | P3 | Wrong deletion decision |
| E12 | `crates/contracts/phoenix-model-config/src/rules_generated.rs` | Rule constants (`CODES`, patterns) plus `MODEL_COUNT = 8875`, `PROVIDER_COUNT = 232` | `validate.rs` uses `CODES`; no Rust consumer of the counts | Compiled | Retire the counts or add a startup drift check; keep the rule constants | P2 | Counts drift again; a compiled count implies authority it does not have |
| E13 | `scripts/lib/model-rules.generated.mjs` | JS twin of the rule constants | JS checks/generators | Build-time | Regenerate | P3 | JS and Rust validators disagree |
| E14 | `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` | Small offline fallback catalog (~152 `RawModel` entries), described as "hand-maintained, generated-from / verified-against" | `phoenix-ai-types/src/registry.rs` `CATALOG` `LazyLock` (Inv MC-19) | Compiled fallback | Delete-gate retirement; never extend | P2 | When the disk catalog is missing it silently serves stale models |
| E15 | `frontend/src/lib/generated/protocol.ts` | Generated wire/storage constants | Frontend | Build-time | Regenerate from `config/protocol.json` | P3 | Frontend key mismatch |
| E16 | `frontend/src/lib/generated/project-templates.ts` | Generated project templates | Frontend | Build-time; the generator was not found in the repository | Add the generator or treat the TS as authority | P3 | Drifts from `seed/templates/project-templates.json` |
| E17 | `docs/STATUS.md` | Rendered `config/qa/status.json` | Humans; a test asserts byte-equality with the renderer | Generated | Regenerate; never hand-edit | P3 | Hand edit silently disagrees with the machine report |

## F - DOCS

| ID | File/group | What it carries | Drift evidence | Priority | Better form |
|---|---|---|---|---|---|
| F1 | `docs/ARCHITECTURE.md` | Architecture narrative plus counts, stage plans, authority maps | Says 8,874 models and 205 providers in several places, says `models.toml` has 9 models elsewhere, still describes the old S1 stage and five registries | P1 | Keep the narrative; replace every count with a link to the generated catalog or a one-line derived value |
| F2 | `docs/LLM_MODEL_CONFIG_DUPLICATION_FULL_INVENTORY.md` | Duplication inventory with sizes and counts | 8,874 models, 205 providers, old byte sizes (models.toml 4,346,926 vs 4,329,910 today) | P2 | Regenerate from the catalog and a size report, or mark as a dated snapshot |
| F3 | `docs/DUPLICATION_FULL_AUDIT_REPORT.md` | Duplication audit narrative | 8,874/205 and old counts | P2 | Dated snapshot banner; move live counts to generated output |
| F4 | `docs/consolidation/model-config-baseline.md` | Baseline hashes and counts | 8,874 models; provider header note already corrected to 232 | P2 | Regenerate from the current files |
| F5 | `README.md` | Product overview with authority counts | 8,874 models / 232 providers | P2 | One derived count line or a link |
| F6 | `docs/consolidation/audits/docs-accuracy-audit.md` | Records the count drift it found | It names 8,874 as the expected value in places | P3 | Keep as a dated audit; do not treat as authority |
| F7 | `seed/README.md` | Seed file map and mechanics | Claims the database launcher imports the seed (no caller exists) and that skills/templates/blueprints are embedded at compile time (they are loaded from SurrealDB or have no consumer) | P2 | Rewrite from the actual call graph; delete the embedding section |
| F8 | `config/qa/delete-gate/README.md` | Delete-gate evidence schema and decision rule | Restates the script's behavior by hand | P3 | Keep, or generate the schema section from the script |

---

## Duplication findings

Facts that exist in more than one place, with the authority that should win:

| # | Fact | Copies | Authority | Drift today |
|---|---|---|---|---|
| 1 | Model count | `models.toml` header, `model-config-invariants.json` counts, `catalog-manifest.json`, `rules_generated.rs` `MODEL_COUNT`, `models.example.toml`, `README.md`, many docs | The `[[models]]` blocks in `models.toml` | Header/README/template say 8,874; catalog has 8,875; spec/manifest/generated say 8,875 |
| 2 | Provider count | `providers.toml` header, spec counts, manifest, `rules_generated.rs`, docs | The `[[providers]]` blocks | Header/docs say 205; file has 232; spec/manifest/generated say 232 |
| 3 | Pricing | `models.toml` `[models.cost_per_million]`, `generated/model-pricing.json`, legacy compiled tables in `cost.rs`, `models_generated.rs` costs | `models.toml` | Four representations; only one is regenerated and hash-gated |
| 4 | Default model | `phoenix.toml`, `operator.toml`/template, `llm.yaml`, `deploy/phoenix.production.toml`, `phoenix.toml.example` | Operator profile (Spec RC-OS-01) | Documented C1: four or more different values |
| 5 | Provider env names | `providers.toml` `api_key_env`, `.env.example`, `config/secrets.example.env`, `ENV_REGISTRY`, docs | `providers.toml` | Template parity is gated, docs are not |
| 6 | Owner identity | `owner.json`, migration owner tokens, defaults comments, `seed/import.ps1`, docs | `owner.json` plus env override | Seed and migrations substitute it independently |
| 7 | Ports | `endpoints.json`, `deploy/phoenix.production.toml`, defaults comments, docs | `endpoints.json` (and `phoenix` listener config) | Packaged install has neither file, so compiled fallbacks win |
| 8 | Aliases | `models.toml` `[aliases]`, generated catalog aliases, operator template comments | `models.toml` | Template comments name aliases that may be removed |
| 9 | Free-model list | `seed/008_config.surql` `kv:seed_free_models`, `models.toml` `free` tags, frontend menus | `models.toml` tags (Spec RC-MC-05) | Two independent lists |
| 10 | Voice defaults | `config/catalogs/voice_models.json`, `config/defaults/service.toml` (`tts_model`, `stt_model`, `tts_voice`), `phoenix.toml` overrides | `voice_models.json` per engine, workspace overrides on top | Three layers with no single display |
| 11 | Themes | `config/catalogs/themes/*.json`, compiled TUI theme constants | The JSON files | Compiled copy can lag the file |
| 12 | Skills/prompts | `seed/skills/*/SKILL.md`, `seed/prompt-templates/**`, `seed/001_skills.surql`, `seed/002_prompt_templates.surql` | Unresolved - both look authoritative | Copies can differ silently |
| 13 | Plugin inventory | `plugin-format-ledger.json`, `plugin-reachability.json`, `status.json`, `endpoint-manifest.json` | Each gate owns its own measurement | Aggregated again in `status.json` |

## Files that mix authority and cache

| File | Authority part | Cache part | Split |
|---|---|---|---|
| `config/models.toml` / `providers.toml` | The records | Header prose with counts | Remove counts from headers |
| `config/spec/model-config-invariants.json` | Rule data and decisions | Model/provider counts, generated-consumer hashes | Counts should be derived, not stored |
| `config/qa/plugin-format-ledger.json` | Baseline item set | Current snapshot and summary | Separate baseline from generated report |
| `config/qa/mirror-manifest.json` | Human triage labels | File measurements and hashes | Separate triage from measurement |
| `config/qa/status.json` | Nothing | Aggregate of every gate | Regenerate only; no authority inside |
| `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` | Hand-curated fallback entries | Generated-from-catalog data | Retire through the delete gate |
| `seed/008_config.surql` | Runtime config catalogs (free models, blueprints, archetypes, prompts) | Seed demo data | Move runtime catalogs to their real authorities |

## JSON/MD better derived at runtime (or build time)

| File | Why derive | Where the derived value should live |
|---|---|---|
| `config/generated/catalog-manifest.json` | It is already fully derived; no Rust consumer | Packaging/CI only, not shipped as runtime input |
| `config/qa/endpoint-manifest.json` | The router is the truth | CI generation from route registration |
| `config/qa/status.json` + `docs/STATUS.md` | Aggregate of aggregates | CI only (already generated) |
| `config/versions.json` | Duplicates `rust-toolchain.toml` and package manifests | Build/install script |
| `config/schema/*.schema.json` | Duplicates Rust types in `phoenix-model-config/src/schema.rs` | Generate from Rust |
| Counts in spec, docs, headers, templates | Duplicate the catalog | One generated `model_count`/`provider_count` from the catalog |
| `frontend/src/lib/generated/project-templates.ts` | Generated from a seed JSON, but the generator is missing | Add the generator or declare the TS authoritative |
| `config/endpoints.json` ports | Duplicate bind configuration in the deploy profile | One bind section in `phoenix.toml`, outbound endpoints separate |

---

## Seed safety verdict

Read first: `seed/import.ps1` and `seed/README.md`.

**Verdict: not safe as an unconditional production step.**

Evidence:

1. **No current caller.** `rg 'import\.ps1|seed-import|PHOENIX_SEED'` finds no
   invocation in `powershell/` or `scripts/`. The README ("The production
   database launcher calls the same script") and the script header ("Called by
   the database launcher") describe a mechanism that is not in the tree. It is
   a manual operator script today.
2. **First run is unconditional.** The only guard is
   `%APPDATA%\phoenix\seed-import.done` (per user, not per database). A fresh
   user profile importing against a production endpoint writes every seed row.
3. **`PHOENIX_SEED_FORCE=1` re-applies everything.** The UPSERTs overwrite the
   bundled skill/prompt rows; the script's own comment cites S-17 ("overwrites
   operator edits to bundled skills/prompts").
4. **It writes more than starter content.** Besides demo company/kanban/project
   rows it writes `kv` runtime-config rows: blueprints, archetypes, the
   free-model catalog, project templates and compaction prompts. Those are
   runtime facts that belong in their real authorities, not in a seed file.
5. **Owner substitution reads `config/owner.json` or env.** Against a database
   with a different owner scope it writes rows under the wrong owner or leaves
   them orphaned.

Recommendation: gate on an explicit `PHOENIX_SEED=dev` (or `demo`) value plus a
marker keyed by endpoint/namespace/database, print the target before writing,
and keep `seed/` out of the production package (it already is). Move the `kv`
runtime catalogs to their owning config files.

## Migrations verdict

**Append-only: yes.** Every migration embeds a SHA-256 of the raw file; the boot
path calls `verify_applied_migrations` before applying anything and fails closed
on any changed, renamed or unknown version. The only exception is the explicit,
audited `PHOENIX_MIGRATION_REBASELINE=1` path limited to known pre-token
checksums, which then records corrected checksums through migration 25.

**Startup-applied: yes.** `open_inner` -> `apply_schema` -> ledger preflight ->
pending migrations applied in version order -> optional staged consolidation
files. `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` refuses to start when a
non-empty ledger has pending migrations; `phoenix db migrate` applies them as an
explicit release step. An empty database always bootstraps.

Never runtime:

- the `schema_version` ledger and its checksums;
- the embedded DDL bytes and their version ordering;
- consolidation data migrations (`PHOENIX_STORAGE_CONSOLIDATION` is a boot
  opt-in);
- the re-baseline decision (`PHOENIX_MIGRATION_REBASELINE`).

Could be runtime: a read-only migration status/health surface (already
available through `phoenix db status`). The validate-vs-apply policy is
correctly a boot decision and should stay one.

---

## Embedded assets (`include_str!` / `include_bytes!` / `include_dir!`)

`rg` over `crates/**/*.rs` found 106 macro hits. The production-relevant ones:

| Asset | Macro | Embedding site | Bucket |
|---|---|---|---|
| `config/migrations/*.surql` (33) | `include_str!` | `phoenix-storage-schema/src/migrations.rs:297-337,510-513` | C |
| `config/catalogs/themes/{phoenix,dark,light}.json` | `include_str!` | `phoenix-agent-types/src/themes.rs:3-5` | C |
| `config/schemas/user-theme.schema.json` | `include_str!` | `phoenix-tui-palette/src/palette/user_theme.rs:12` | C |
| `crates/OWNERS.toml` | `include_str!` | `phoenix-cli/src/ops/crates.rs:4` | C |
| `powershell/runtime/tray.ps1` and `assets/icons/phoenix.ico` | `include_str!`, `include_bytes!` | `phoenix-cli/src/server/tray.rs:8-9` | C (runtime asset) |
| `assets/visualiser/**` (HTML/JS/CSS) | `include_str!` | `phoenix-mcp/src/servers/autovisualiser/mod.rs:617-697` | C (runtime asset) |
| `src/servers/tutorial/tutorials` | `include_dir!` | `phoenix-mcp/src/servers/tutorial/mod.rs:14` | C (runtime asset) |
| `config/qa/registration-waivers.json` | `include_str!` | `phoenix-host-composition/src/lib.rs:1744` (`#[cfg(test)]` module) | D (test only) |
| `phoenix.toml.example` | `include_str!` | `phoenix-config/src/lib.rs:7662` (`#[test]`) | D (test only) |
| `examples/plugins/composition/profile.toml` | `include_str!` | `phoenix-plugins/examples/profile.rs:97` | D (example) |
| A2A/ACP golden JSON, workflow fixtures, ascii-wrap golden, `install-rust.sh` | `include_str!` | protocol and TUI test modules | D (test only) |

Notably **not** embedded: `config/models.toml`, `config/providers.toml`,
`config/generated/model-catalog.json` (the loader comment says it is never
`include_str!`-embedded, satisfying invariant I7 `E_EMBEDDED_CONFIG`). The
`FIXED_PROVIDERS` include_dir was reduced to an empty string
(`phoenix-model-providers/src/providers/declarative.rs:17`).

## Packaging path contract (code-path observation, not a runtime test)

`scripts/package-production.mjs:164-173` stages into the package:

- `config/models.toml`, `config/providers.toml`
- `config/model-catalog.json`, `config/model-pricing.json`,
  `config/catalog-manifest.json`
- `config/operator.toml.example`, `config/catalogs/voice_models.json`
- `phoenix.toml.example` (from the production profile), frontend dist, binary

Meanwhile the readers use:

- `model_config::locator::discover()`: env override, then `.phoenix/` in cwd
  ancestors, then `$PHOENIX_HOME`, then the compile-time
  `CARGO_MANIFEST_DIR/../../../config` (`locator.rs:35-40,157-159,228-243`).
  The launcher sets `PHOENIX_HOME=<root>/state`, not `<root>/config`, and ships
  the authority at `<root>/config/models.toml`.
- `phoenix-models` catalog: `config/generated/model-catalog.json`
  (`transports.rs:21`).
- `phoenix-core` pricing: `config/generated/model-pricing.json`
  (`cost.rs:309`).

So the packaged authority and caches appear to be staged where the default
lookups do not search, unless the launcher sets `PHOENIX_MODELS_CONFIG_FILE`,
`PHOENIX_PROVIDERS_CONFIG_FILE`, `PHOENIX_MODEL_CATALOG_FILE` and
`PHOENIX_MODEL_PRICING_FILE` (the current launcher template sets none of them).
This should be verified with a packaging test before any claim that the
packaged runtime uses the staged files; today it would silently fall back to
compiled defaults. Related: `config/endpoints.json`, `owner.json`,
`versions.json`, `security-redaction.json` and `config/defaults/` are not staged
at all, so a packaged install always uses their compiled fallbacks.

**Status (2026-12-06, fix applied, uncommitted):** the producer now stages the
reader contract. `scripts/package-production.mjs` copies the generated caches
to `config/generated/{model-catalog,model-pricing,catalog-manifest}.json` and
the operator template to `config/operator/models.example.toml` (the path
`model_config::locator` consumes) instead of the flat `config/*.json` /
`config/operator.toml.example` names. `model_config::locator::discover()` now
searches the installed `config/` directory beside the executable and in cwd
ancestors (`installed_config_dir`) before the compile-time checkout path; it
shares the old bundled tier, so `.phoenix/` and `$PHOENIX_HOME` keep their
documented precedence. `scripts/package-production.test.mjs` asserts the staged
layout matches every reader path. Still open: `endpoints.json`, `owner.json`,
`versions.json`, `security-redaction.json` and `config/defaults/` remain
unstaged, and `phoenix-core`'s pricing reader is still cwd-relative (the
launcher runs from the install root, so `config/generated/model-pricing.json`
resolves). Verification: `node --test scripts/package-production.test.mjs`
(9/9 green); cargo was not run for this change.

---

## Top-10 priorities

1. **P0 - Make the watched model authorities actually live.** Feed the existing
   `models.toml`/`providers.toml` watcher into the `ConfigCoordinator` snapshot
   swap, and key the provider preset, definition and env-name `OnceLock`s by
   snapshot generation instead of building them once.
2. **P0 - Keep migrations startup-only.** Never watch `config/migrations/`;
   keep checksum verification and the validate-vs-apply policy boot-bound;
   expose read-only status only.
3. **P0 - Gate the seed importer.** Require an explicit dev/demo env plus a
   marker keyed by endpoint/namespace/database before `seed/import.ps1` writes,
   and correct `seed/README.md` (no launcher call; skills/templates are not
   embedded).
4. **P0 - Fix the packaged path contract.** Stage the generated caches under
   `config/generated/` (or set the four `PHOENIX_*_FILE` env vars in the
   launcher), place the model authorities where the locator searches, and add a
   packaging test that asserts each reader finds the staged file.
   **Status:** fixed at the source (staging paths + locator install tier +
   packaging-path test); see "Packaging path contract".
5. **P1 - Kill count duplication.** Derive model/provider counts from the
   catalog; fix `models.toml` (8,874 -> 8,875), `providers.toml` (205 -> 232),
   `models.example.toml`, `README.md` and the stale architecture docs.
6. **P1 - Split endpoint topology.** Separate restart-bound listener ports from
   reconnectable outbound/DB endpoints, and ship or document the file.
7. **P1 - Treat `owner.json` as install identity.** Do not hot reload it;
   validate it against the migration ledger at startup.
8. **P1 - Cache the generated pricing map.** Stop re-parsing 1.1 MB per cost
   call; cache by (path, len, mtime) or fold it into the catalog snapshot.
9. **P2 - Generate the editor schemas.** Produce `config/schema/*.json` from
   `phoenix-model-config/src/schema.rs` (or delete them), and move counts out of
   `model-config-invariants.json`.
10. **P2 - Convert the remaining cheap `OnceLock` data.** Move security
    redaction, voice catalog, quota claims and defaults into snapshot sections;
    regenerate or retire the stale docs (`ARCHITECTURE`, inventory, duplication
    report, baseline, `STATUS`).

## What must never become runtime

- Migration files, checksums, ledger rows, DDL ordering, consolidation data DDL.
- Listener port bindings and OS service/task registration.
- Owner identity that is written into DDL and rows.
- The binary itself and every `include_str!` asset listed under bucket C.
