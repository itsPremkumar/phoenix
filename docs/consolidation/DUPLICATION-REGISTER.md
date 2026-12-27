# Phoenix Duplication Register

Last updated: 2026-12-27 (configuration-template cleanup; other rows retain their recorded evidence dates)

This is the single register of duplicate implementations, duplicate data, duplicate
surfaces, and stale copies found in the current Phoenix tree. It is the map used by
the consolidation plans. An item is listed here until its gate passes; moving an
item to "Resolved" requires the evidence named in its row.

Detailed evidence already lives in:

- `docs/consolidation/model-config-baseline.md`
- `docs/consolidation/provider-parity.md`
- `docs/consolidation/provider-shim-retirement.md`
- `docs/consolidation/legacy-model-loader-callers.md`
- `docs/consolidation/scheduling-decision.md`
- `docs/consolidation/operator-config-patch.md`
- `docs/consolidation/pricing-collision-proposal.md`

## How to read this register

| Column | Meaning |
|---|---|
| Status | `active` = duplicate exists today; `in progress` = a fix is being implemented; `resolved` = gate evidence exists; `audit` = subagent audit in flight |
| Type | `logic` = two implementations; `data` = the same fact stored twice; `surface` = two user/API entry points; `shim` = compatibility re-export; `copy` = generated/deployed copy |
| Canonical target | The one implementation/fact that must survive |
| Gate | The test or command that proves removal was safe |

Risk: **H** = can change billing, execution, persistence or startup; **M** = can change
behavior in one subsystem; **L** = documentation/tooling noise only.

---

## A. Model configuration, providers and catalogues

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-01 | Model-config validation logic implemented twice (Rust and JS), even though patterns now generate from one spec | `crates/contracts/phoenix-model-config/src/validate.rs`; `scripts/check-model-config.mjs` | logic | H | `config/spec/model-config-invariants.json` + parity corpus | in progress — R1.3 parity fixtures |
| DUP-02 | Generated rule constants existed only for Rust | `rules_generated.rs` had no JS consumer before commit `061a3543` | copy | M | `scripts/generate-model-rules.mjs` emitting both modules | resolved (`061a3543`) |
| DUP-03 | Two model artifact generator entry points | `generate-model-config.mjs`, `generate-model-rules.mjs` called separately in CI | surface | L | `node scripts/model-config.mjs check` | resolved (`b3aeff75`) |
| DUP-04 | `config models doctor` could not deserialize the authority projection: Rust expected capability blocks, authority has one table per model — now fixed in tree | `crates/hosts/phoenix-cli/src/commands/config/models.rs:247` (`ModelFact.capabilities` is now `BTreeMap<String, String>` over the single `[models.capabilities]` table; 8,875 tables in `config/models.toml`); targeted test `model_fact_capabilities_are_one_table_per_model` (`models.rs:1786`) | logic | M | Single capabilities table per model | in progress — patch + targeted test in tree; doctor run still to be verified |
| DUP-05 | Legacy model loader plus packaged catalogue blobs | `crates/kernel/phoenix-config/src/catalog_loader.rs`; `include_str!` blobs in `lib.rs`/`profile.rs` | logic + copy | H | `phoenix-config/src/model_config/` over the TOML authorities | active — caller map committed; deletion after loader parity test |
| DUP-06 | `PHOENIX_MODEL_CONFIG_V2=off` rollback branches in several crates | `phoenix-core/src/cost.rs`; `phoenix-provider-contracts/src/canonical/registry.rs`; `phoenix-models/src/model_catalog/{transports,chain,bundled}.rs`; `phoenix-model-providers/src/providers/declarative.rs` | logic | M | V2 authority path only | active — delete branch-by-branch |
| DUP-07 | Legacy operator/model surfaces: `operator.toml`, inline `phoenix.toml` records, legacy credential mappings, `phoenix onboard` output and the opt-in `llm.yaml` importer | Root and production templates omit inline providers/models, model selection, copied endpoint/database identity defaults, and duplicate catalog-provider key lists; compatibility env templates are pointers. The current local operator copy was backed up and cleaned of inline provider/model records and duplicate model selections, while its explicit external SurrealDB endpoint and auth overrides remain. Runtime still accepts inline records, the `phoenix-inference` env mapping and explicitly enabled `llm.yaml`; `phoenix onboard` still emits inline records for detected providers/models, while its generated file inherits canonical database identity defaults. | surface + data | H | `operator.toml` for selections; TOML authorities for facts | partially resolved — examples and catalog-provider credential setup are centralized; onboarding and legacy runtime migration remain |
| DUP-08 | Legacy eval/judge/default pointer repair repeated on every load | `phoenix-config/src/model_authority.rs`; thousands of identical warnings in service logs | logic | M | Resolve once and cache per pointer | in progress by consolidation executor |
| DUP-09 | Authority snapshot was re-read/re-parsed on every `Config::load` — now cached | `phoenix-config/src/model_config/loader.rs`: metadata-keyed `SnapshotCache` (`:214`), reuse note (`:267`), test `snapshot_cache_reuses_the_build_until_the_key_changes` (`:352`) | logic | M | Metadata-keyed cached snapshot (`SourceStamp`: len+mtime) | resolved — uncached load path gone |
| DUP-10 | Case-only duplicate model ids with different prices/limits | `moark/deepseek-v4-flash` vs `moark/DeepSeek-V4-Flash`; `nano-gpt/.../kimi-k2-instruct` vs `.../Kimi-K2-Instruct` | data | H | Exact-case canonical ids; operator-approved reconciliation | active — proposal written, needs sign-off |
| DUP-11 | `providers.toml` header count (205) disagrees with file/spec (232) | `config/providers.toml` header; spec counts | data | L | Actual block count (232) | resolved (`c65f10d2`) — header, spec and 232 actual `[[providers]]` blocks now agree |
| DUP-12 | Zero limits are a deliberate unknown sentinel, historically also reported as errors | Rust test `allows_zero_as_unknown_canonical_model_limits`; 401 zero fields in shipped catalogue | data | M | Zero = unknown; negative/non-integer/missing = `E_LIMIT_INVALID` | resolved by ruling + commit `82acd894` |

## B. AI provider stack

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-13 | Two provider stacks: old `phoenix-agent-ai`/`phoenix-ai-providers` and new `phoenix-model-providers`/`phoenix-provider-formats` | Both crate trees exist; manifests still edge into the old facade; re-audit 2026-12-06: exact fn copies remain inside the old stack (`estimator_counts…` 67 lines, `build_params` 63) | logic | H | New contracts/formats/model-providers | active — retirement order committed (`c0d9e6f8`) |
| DUP-14 | Cost math appears under old and new names (but one engine) | `phoenix_agent_ai::canonical_cost` re-exports `phoenix_provider_contracts::cost::CostMath`; ai-types delegates too | shim | H | `phoenix-provider-contracts::cost` | active shim — fixtures pin it; move callers, then delete re-export |
| DUP-15 | Generated model catalogue was consumed from the old stack by the new path | `phoenix-models/src/model_catalog/transports.rs:238` now imports `phoenix_ai_types::models_generated::{get_providers, get_models}` | shim + data | H | `phoenix_ai_types::models_generated` interim, then the model-providers loader | in progress — interim canonical home reached; final move to the model-providers loader remains |
| DUP-16 | Two TLS client builders with different roots/timeouts | Old `tls_certs_only` (native + `NODE_EXTRA_CA_CERTS`, once-per-process) vs new `ApiClient` (default roots + additive CAs, connect 30s/read 600s) | logic | H | One builder with an explicit semantics decision | blocked — `ApiClient` builder is `pub(crate)`; interim exact transport to ai-utils |
| DUP-17 | Incompatible provider payload/trait APIs | Old sync `Provider::stream(&Model,&Context,...)` vs contracts async `stream(&ModelConfig,&str,&[Message],&[Tool])`; old `pub(crate)` builders vs pub formats builders; re-audit 2026-12-06: `stream_anthropic`/`stream_openai_responses` bodies still identical (55 lines) | logic | H | Contracts + formats, per-provider port | blocked — needs Tier-2 wiremock parity |
| DUP-18 | Unused manifest dependency on the old facade — removed | No `phoenix-agent-ai` edge remains in `phoenix-model-providers/Cargo.toml` or its sources (ripgrep, 2026-12-10) | copy | L | No edge | resolved — manifest edge removed |
| DUP-19 | `close_websocket_sessions` exists only in the old stack | `phoenix-ai-providers` Codex session module; zero hits in new crates | logic | M | New homes or formal coverage drop | blocked — port or record decision |

## C. Scheduling

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-20 | Three cron parsers | Canonical `CronSchedule` (`phoenix-scheduler-cron`); `phoenix-scheduler/src/schedule.rs`; terminal heartbeat picker `schedule.rs` | logic | H | `CronSchedule` with timezone support | resolved (`ff1abb46`, 2026-12-06) |
| DUP-21 | Many tick/dispatch loops with separate due/catch-up rules | Orchestrator (15 interval sites), superagent, scheduler, control-plane, proactive | logic | H | One `decide()` dispatch policy | resolved (`d24d6233`, 2026-12-06) |
| DUP-22 | Scheduling semantics can diverge on DST, Feb 29, day-of-week 7, missed windows | Parser tests exist per crate but not against one table | data | H | Golden next-fire table shared by all callers | active until R3.1 pins it |

## D. Tasks, cards and orchestrator execution

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-23 | Card operations exposed by both kanban and company-workspace | Kanban `list/get/create/move/update/delete/sync_cards`; workspace `create_card/move_card/assign_card/link_cards/cards_for_bot/sync_card_row` | surface | M | Kanban repository as the only write path (workspace keeps its public API) | active — storage already routes through kanban; boundary extraction remains |
| DUP-24 | Two orchestrator execution semantics | `execution_hooks.rs`: canonical `execute_verified_claim_inner` vs legacy `execute_claimed_task`, selected by `ExecutionHooks` profile | logic | H | One `ClaimedTaskExecution` contract with Canonical and LegacyDirect adapters | active — characterization exists; contract extraction planned |
| DUP-25 | Lease/cancel/retry semantics can drift between the two execution paths | Same evidence as DUP-24 | logic | H | One transition table tested for both adapters | active |

## E. Storage and repositories

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-26 | Task representation mirrored in three shapes (storage row, contract DTO, manual conversion) — **corrected by audit:** storage `TaskRecord` is defined once; the durable-core namesake is an unrelated checkpoint record | `phoenix-storage-core-repos/src/repositories/core.rs:171` (`TaskRecord`); `phoenix-storage-records/src/records/core_records.rs:137` (`TaskRow`); conversion `phoenix-storage-work-repos/src/repositories/task_repository.rs:54` (`fn row`) | data | M | `TaskRecord` as the storage row; one `From` conversion beside the DTO | audit complete — mirror is real, duplicate-definition premise refuted |
| DUP-27 | Facade `Store` re-implements every repository trait beside the real `Surreal*` impls, exposes most operations twice (inherent + trait), and carries 140 `unavailable()` stubs: **31 live** with production callers, 104 dead, 5 false-positive names | `phoenix-storage-facade/src/compat/store/*` (56 trait impls vs 784/774 dual-surface methods, 445 overlapping names); live clusters in project-instructions, engines memory, kanban, browser resume, resumable runs | logic + shim | H | The `Surreal*Repository` impls via `SurrealRepositories`; implement live stubs on owning repos, delete dead inherent methods | audit complete (`docs/consolidation/audits/storage-duplication.md`) — implement-or-delete per stub with caller evidence |
| DUP-28 | Schema DDL duplication — **mostly refuted by audit:** `.surql` migration files are already the single source; inline `SCHEMA_VERSION_DDL` is the necessary bootstrap exception | `crates/platform/storage/phoenix-storage-schema/migrations/*.surql` (35 files; 300 `DEFINE TABLE` occurrences, 281 unique table names); `phoenix-surreal-engine/src/connection/mod.rs:69` bootstrap DDL | copy | L | Versioned migration files (append-only) | resolved as stated — remaining exceptions are deliberate (audit S-18…S-21) |

Storage audit completed 2026-12-05 (`docs/consolidation/audits/storage-duplication.md`):
24 findings (S-01…S-24) — 10 true duplicates, 7 shims, 1 live-stub row (31 methods),
2 dead-stub rows (109 bodies + 1 stub impl), 4 false positives. Highest-priority items:

- **Split-brain project tables (S-11, high):** legacy `project*` vs canonical
  `phoenix_project*` are both read/written; unification exists only as staged,
  boot-gated migrations 0026-0029. Apply only through the existing opt-in +
  attestation path; any later drop needs a new append-only migration >101.
- **Four writers for the `task` table (S-09, high):** core store, work-repos trait repo
  (also queries directly), task_dispatch free functions, and a copy-pasted
  task/task_dep/task_route triple repeated four times in proactive_repository.
  Canonical target: core store as the only writer.
- **Live stubs (S-06, high):** 31 facade methods always error despite live callers
  (project instructions, engines memory, kanban, browser resume, resumable runs).
  Implement on the owning repository or delete method+callers; new tables require
  a new migration — never edit applied files.
- **Dual facade surfaces (S-01…S-03, high):** inherent + trait methods with identical
  bodies, two 63-field `Repositories` structs, and `scoped_to` silently cloning
  instead of owner-scoping 15 fields. One struct, one surface.
- Refuted/watch items: schema DDL is already single-sourced (S-18); all 74 memory
  trait defaults are overridden (S-22); several same-name structs target different
  tables (S-23); micro-projections are intentionally narrow (S-24).

## F. API routes and plugins

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-29 | True duplicate handlers/logic across API crates (`generate_goal_plan`/`apply_goal_plan` now single-sourced in `phoenix-api-kernel`; `goal_json`/`task_json` still duplicated in both crates; `encrypt_channel_secret` cloned in execution + parity-rest; voice session re-implemented in core vs plugin) | `phoenix-api-kernel/src/lib.rs:1038`/`1134` define the goal-plan helpers; `phoenix-api/src/lib.rs:64` imports them. Audit F01–F09 (see summary below) | logic | H | `phoenix_api_kernel` for goal/parity helpers; `phoenix_security::credentials` for channel-secret crypto; `phoenix-voice` routes for voice sessions | in progress — goal-plan helpers single-sourced; remaining clones audited below |
| DUP-30 | Unguarded duplicate plugin registration could crash startup if supply lists overlap — now guarded | `phoenix-host-composition/src/lib.rs` extra-plugin branches guard with `if !linked_plugins.contains(&id)` before register (`:1102`, `:1120`, `:1126`, `:1131`, `:1137`, `:1157`); `PluginSet::register` rejects duplicate IDs | logic | H | Guard every extra-plugin branch with `contains`, as the existing guarded branch does | resolved in tree — audit any remaining unguarded register calls separately |
| DUP-31 | Endpoint/plugin QA ledgers are stale generated copies (839 vs 1,565 distinct method+paths; QA "duplicate IDs" are checker misattributions) | `qa/endpoint-manifest.json` (generated 2026-12-07 from commit `a9bb4f71`); source extraction: 1,567 bindings / 1,565 distinct, 1 exact collision (test-only) | copy | M | Regenerate ledgers from source with a checked-in generator; fix checker const resolution | generator added (`scripts/endpoint-manifest.mjs`, `--check`) + manifest regenerated 2026-12-06: 1,578 endpoints / 1,576 distinct method+paths, 1 duplicate key (test-only `GET /api/live`), 4 unresolved; inventory regenerated (`34b05862`, `0be109a5`) |

API/plugin audit completed 2026-12-05 (`docs/consolidation/audits/api-plugins-duplication.md`):
25 rows — 9 true duplicates, 6 shims/alternate mounts, 3 stale generated copies, and
7 false-positive groups that must not be "fixed". Key negative results: 1,565 distinct
method+paths with only one exact collision (test-only `GET /api/live`); all 30 plugin
namespaces distinct; zero literal duplicate plugin IDs in source.

Highest-priority items:

- **F01 Goal-plan logic (high):** `generate_goal_plan`/`apply_goal_plan` are now
  single-sourced in `phoenix-api-kernel` (`phoenix-api` imports them);
  `goal_json`/`task_json` remain duplicated in both crates. Canonical home is the
  kernel; delete the remaining `phoenix-api` copies.
- **F02 Channel-secret encryption (high):** identical `encrypt_channel_secret` crypto in
  execution and parity-rest while decrypt is already canonical in `phoenix_security`.
  Move encrypt beside decrypt; keep the AAD string unchanged.
- **F09 Latent startup crash (high):** duplicate-registration branches in
  host-composition are now guarded with `contains` (`phoenix-host-composition/src/lib.rs:1102`
  onward); audit any remaining unguarded register calls separately.
- **F05 Dead duplicate router constructors:** uncalled absolute `router()`s in graph-engine,
  channels, company, superagent autopilot and voice crates (channels copies already diverged).
  Delete the dead constructors; keep the live relative/plugin mounts.
- **F16/F17 Stale test/endpoint mirrors:** `tests/cfg` mirrors are unwired and the endpoint
  manifest misses ~46% of current bindings. Migrate unique at-risk tests into source first,
  then delete mirrors; regenerate the endpoint manifest from source.
- **Do not "fix" (class 2/4):** alias paths bound to one handler (health/ready/channels/agent-card),
  the gateway enterprise 307 shim, the honest 501 unbound evolution router, QA duplicate-ID
  misattributions (FP01), method-split "duplicates" (FP03), and workforce naming overlap (FP06).

## G. Frontend

Re-audit 2026-12-06: `docs/consolidation/audits/duplication-reaudit-2026-12-06.md`
(91 duplicate exported names vs 92; 8 exact function clusters vs 26; 23 strict-pattern
test loaders left; 13 mixed-usage loaders newly recorded).

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-32 | Raw `fetch` surfaces outside the central relay wrapper | `phoenixFetch` is central; multimodal/quota/bot helpers have direct-fetch fallbacks (noted by the API-logging subagent) | surface | M | `phoenixFetch` for logging/transport consistency | active — instrument only where behavior is preserved |
| DUP-33 | Two deployed copies of the web build | Re-checked 2026-12-06: repo `frontend/dist` and `%APPDATA%\phoenix\frontend\dist` were byte-identical (71 files each at that time, same SHA-256 per file; the repo `frontend/dist` has since been rebuilt — 82 files when last counted — and the AppData copy is outside the repo). The live `phoenix.exe serve` (PID 2432) has working directory = repo root, no `PHOENIX_FRONTEND_DIR`, `APPDATA` = service-account profile and `PHOENIX_HOME` = `C:\ProgramData\phoenix`, so resolution can only pick the repo copy; HTTP probes of `/` and `/assets/index-BhSHrOO3.js` matched the repo files byte-for-byte. | copy | M | Repository `frontend/dist`, served via the service working directory (set `PHOENIX_FRONTEND_DIR` to one location if that ever changes) | resolved 2026-12-06 — AppData copy moved to `%APPDATA%\phoenix\backups\frontend-dist-20261206-125122`; `powershell/build/deploy-production.ps1` no longer copies a second tree. Post-move probe: `/`, JS and CSS assets 200 with matching hashes |
| DUP-34 | Further component/view duplication | Re-audit 2026-12-07 (batch 5): 0 exact function clusters remain (`mentionSections` merged into `lib/mention-palette.tsx`); `Failed`/`section` share one body but different nominal section types; `VitalsSection` keeps `formatGiB`/`loadTone` (`loadTone` has drifted); project DTO nullability drift remains | surface | M | Shared components in `frontend/src/lib` / `components` | active — see `docs/consolidation/audits/duplication-reaudit-2026-12-06.md` |

Re-measured exact frontend function clusters (2026-12-07, own scan: comments and
whitespace normalized, ≥6-line bodies, SHA-1, grouped across files): after batch 5,
0 exact function clusters remain. Batch 5
(`refactor(ui): share the mention sections helper`) merged `mentionSections`
(`Composer.tsx`/`MessagesSection.tsx`) → `lib/mention-palette.tsx`.
Batch 4 (`refactor(ui): consolidate remaining mirrored helpers`) merged
`capturingFetch` → `lib/api-client.ts::createErrorBodyCapture`, `formatUptime` and
`toneClass` → `lib/vitals-format.ts`, and `tz`/`browserTimezone` → `lib/time.ts`.
Divergent same-name pairs stay separate, not merged:
- `Failed` (`ProjectInspectorSection.tsx:201` / `ProjectOverviewPanel.tsx:82`):
  identical body, but the props are `InspectorSection<unknown>` vs `DetailSection<unknown>`.
- `section` (`lib/project-detail.ts:82` / `lib/project-inspector.ts:92`):
  identical body, but returns `DetailSection<T>` vs `InspectorSection<T>`.
- `SubTabs` (`sections/WorkflowsSection.tsx:177`) adds `min-h-6` to the now-canonical
  `components/ui.tsx` copy; adopt the variant before deleting it.
- `Panel` (`ProjectInspectorSection.tsx:211`, `sections/WorkforceSection.tsx:83`) are different
  components (`note?` vs `hint?`/`actions?`), not the inspector chrome.
- `VitalsSection.tsx` keeps local `formatGiB`/`loadTone` beside
  `lib/vitals-format.ts`; `loadTone` has already drifted (no finite guard).

- **Cross-cutting Rust strictness ratchet (2026-12-06, checkpoint counts):**
  suppressions 1,177 → ~1,148 and `unsafe` sites 137 → ~111 (2026-12-06 checkpoint).
  Current tree (2026-12-10, register recount commands, after `6f71e0d2`): 102 allow/expect attributes
  (+9 `cfg_attr`-wrapped) and 109 unsafe literals (106 three-alternative + 3 `unsafe extern`;
  117 literals at HEAD `a94e0057`). Suppression slices:
  `426f4973`, `d67dbf16`, `99780092`, `aca99805`, `be8286d9`, `00d9b922`,
  `73c23394`, `88bc6bac`; unsafe triage: `cb918b01`, `abf3a30b`, `b7a717a0`.
  Slices are WIP checkpoints with tests queued; the counts are checkpoint
  measurements, not a verified gate.


Frontend audit completed 2026-12-05 (`docs/consolidation/audits/frontend-duplication.md`, 333 src
files / 204 test files): 92 duplicate exported names, 220 duplicate type names, 26 exact
duplicate-function clusters, 232 duplicate 6-line blocks, and 67 duplicate endpoint patterns.
Highest-priority frontend items:

- **Cloned lib template family:** `failureText` was copied in five files (`completion.ts`,
  `harness-lab.ts`, `mods.ts`, `sentinel.ts`, `side-effects.ts`), plus cloned
  `clampLimit`/`assertReason` helpers; the sentinel copy has drifted. Re-audit 2026-12-06,
  local clones remaining (canonical excluded): `failureText` 1 (`sentinel.ts:436`),
  `clampLimit` 2 (`sentinel.ts:326`, `side-effects.ts:234`), `assertReason` 2
  (`completion.ts:1005`, `harness-lab.ts:852`). Canonical home:
  `lib/http.ts` / `lib/api-envelope.ts`.
- **Four-place view wiring:** resolved — the view registry is single-sourced in
  `lib/workspace-view.ts` (`VIEW_REGISTRY` :94; `WORKSPACE_VIEW_IDS = VIEW_IDS` :619) and
  `NavTabs` derives `WORKSPACE_TABS` from it (`NavTabs.tsx:33`).
- **Popover behaviour copied eight times:** geometry is shared, but resize/scroll/
  outside-click/Escape behaviour is re-implemented per menu. Extract a `useFloatingMenu` hook.
  Resolved 2026-12-06 (`33f7ca39`): `useFloatingMenu` in `lib/use-floating-menu.ts`; all 8 menus migrated.
- **Envelope/formatting helpers reinvented:** `asRecord`/`rows`/`optStr` variants, byte/duration/
  count formatters with different units, and 104 inline error ternaries bypassing `errMsg`.
  Status 2026-12-06: errMsg exact-equivalence slice done (`53b8dcb8`, 6 sites in chat-shell/bots
  where the ApiClientError domain cannot produce http ApiError paraphrases); sampled remainder
  classified intentional verbatim ApiError detail — not a sweep target. `asRecord`/formatter
  variants still open.
- **DTO mirrors with drift:** project and group-activity type families copied between lib files
  with different nullability; workspace-plugin types shadow canonical names.
- **Same-screen panel pairs:** vitals/system screens and two company directories render overlapping
  data through separate clients and components.
- **Async state re-implemented per section:** ~70 `load` definitions, 55 cancellation flags,
  and 35 polling intervals with no shared data hook.
  Status 2026-12-06: shared `useAsyncRead` hook landed (`9fb350a3`, slice 2 `3c863719`,
  retain-previous variant `f4db5e1e`) covering mount/param reads and retain-on-refetch reads.
  Polling fully inventoried (35 `setInterval` sites): NO exact-semantics cluster ≥2 sites
  survives pinning gate × visibility × quiet-target × overlap policy × error channel — a
  polling hook is deferred pending per-cluster design (overlap policy must be an explicit
  per-site choice; three distinct quiet targets exist). Clock tickers (8) excluded as non-data.
- **Dead react-query layer:** resolved — `lib/queries/memory.ts` no longer exists and no
  `QueryClient` import remains under `frontend/src`.
- **Test-loader duplication:** 133 of 204 test files re-implement the transpiler loader instead of
  using shared `frontend/tests/support/test-modules.mjs`. Batches 1–5 migrated 25 files to `moduleUrl()`
  (`99f26c75`, `8a930c95`, `8f2fdb60`, `66a329df`, `61ee5bb2`, 2026-12-06; full
  `transpileModule`+data-URL pattern inventory examined), plus stub injection (`73bb7a49`
  `moduleUrl {stubs}` + `controllableHttpStubUrl`; `39fac50c` workflows/goals/network proof
  migrations). Stub-injection batches 6–8 (`4e29b9e4`, `d773903c`, `e06cb873`, 2026-12-06)
  migrated 28 more files (56 total on the shared helper); the unexamined inventory is
  exhausted. Remainder: 24 examined-and-skipped strict-pattern files (recursive TSX/CJS
  loaders, guard-on-code assertions, recorded globalThis transports, variant source-reload
  harnesses, dynamic-import stubbing) — not expressible by the ESM helper, per-file reasons
  in the batch reports.

False positives recorded by the audit (leave alone): the Phoenix relay layer by design, the
`LionPet` shim, the intentional editor-vs-readonly bot split, and same-name/different-endpoint
approval helpers.

## H. Build, config, scripts and deployment

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-35 | Multiple setup/install entry points with overlapping logic | `setup.ps1`, `setup.cmd`, `setup.sh`, `install.ps1`, `install.sh`, `package-windows.ps1`, `start.ps1`, `dev-backend.ps1` | logic | M | One script per platform with shared `scripts/config.ps1` | audit — build/config audit in flight |
| DUP-36 | TOML/config reading re-implemented in PowerShell helpers | `setup.ps1` `Get-TomlString*` vs `scripts/config.ps1` vs Rust loaders | logic | M | `scripts/config.ps1` for scripts; Rust loaders for runtime | audit |
| DUP-37 | Two installed binary copies plus rollback copies | `C:\ProgramData\phoenix\bin` and `%APPDATA%\phoenix\bin` (+ `.previous.exe`) | copy | H | One release artifact, atomically installed to both, one rollback | active by design — hashes must match (`4D4D13EA...` verified 2026-12-05) |
| DUP-38 | Two service homes (system + per-user) historically ran two supervisors | `C:\ProgramData\phoenix\service` and `%APPDATA%\phoenix\service` | surface | H | One registration (`com.phoenix.agent` SYSTEM task) | resolved for running processes; tray/install guards now prevent a second spawn |
| DUP-39 | Duplicate gate steps in CI workflows | `hardcode-check.yml`, `production-verification.yml`, `release.yml` | logic | L | Shared steps / unified commands (model-config already unified) | audit |

Build/config audit completed 2026-12-05 (`docs/consolidation/audits/build-config-duplication.md`):
39 findings classified as 23 true duplicates, 4 platform variants, 6 generated files, and
6 false positives. Highest-priority build/config items now tracked here:

- **Target-dir resolution (T8, high):** `scripts/packaging/package-production.mjs:150` (`scripts/package-production.mjs` is a forwarding shim) hardcodes
  `target/<profile>/phoenix[.exe]` while its caller sets `CARGO_TARGET_DIR`; five more
  scripts hardcode `target/debug/phoenix.exe`. Fix packaging to honor the configured target dir.
- **Version pins (T3/T23, high):** Bun is pinned twice in `frontend/package.json` (`packageManager` and `engines.bun`). The Rust toolchain half is fixed:
  `production-verification.yml` now reads `config/versions.json` and installs that toolchain. Single-source the remaining Bun pin and gate every copy.
- **Endpoints (T2, high):** fallback host/port literals exist in Rust, TypeScript, Tauri,
  PowerShell and shell; Tauri's `runtime_host()` ignores `config/endpoints.json` host.
  Canonical source is `config/endpoints.json` plus generated env consumption.
- **SurrealDB resolution (T9, high):** four resolver variants; `backup-db.ps1` selects the
  newest version directory instead of the pinned version. Use one probing resolver.
- **TOML parsing (T1, high):** five implementations (strict JS parser, JS line parser,
  JS block scanner, PowerShell single-line helpers, Rust `toml` crate) accept different subsets.
  Canonical JS parser is `generate-model-config.mjs:parseToml`; Rust uses the `toml` crate.
- **Empty crate (T21):** `phoenix-python` `lib.rs` is a 24-byte forbid-only root
  (`#![forbid(unsafe_code)]`), ten declared deps, and one
  unused dependency edge from `phoenix-tools`. Remove only with the listed baseline updates.
- **Hand-maintained catalog mirror (G2, high):** `models_generated.rs` (4,544 lines, 185 KB) mirrors the
  generated `config/generated/model-catalog.json` (6.2 MB) with no generator/check gate. Retire after transport rewiring.
- **Defaults triple-sourced (T17):** Rust literals, `config/defaults/*.toml`, and explicit
  `phoenix.toml` values repeat the same defaults. Generate one side from the other or drop
  default-valued keys from the example/live config.
- **Cargo membership (T19/T22):** members, default-members, workspace deps and path deps define
  overlapping crate sets; three zero-dependent crates are missing from the unwired allowlist.
  Complete the manifest from the dependency graph; decide wire-or-exclude per crate.

Safest first deletions from the audit: (the old duplicate Dockerfile is already gone — only `deploy/Dockerfile.production` remains), stale `PATHS.canonical*` entries, consumerless `.cargo-env.sh`, and orphan
generator scripts — each as its own gated change, not a bulk delete.

- **PowerShell consolidation status (2026-12-06):** Waves 0–4 complete; Wave 2 Surreal remainder complete (`2ab3792a`); Wave 6 shim retirement pending one-release window (see `powershell/README.md`).

## I. Logging and observability duplication

| ID | Duplication | Evidence | Type | Risk | Canonical target | Status / gate |
|---|---|---|---|---|---|---|
| DUP-40 | Same warning repeated per load/call (pointer repair; embedder fallback) | `model_authority` repair warnings; `memory_types::embedder` fallback per construction | logic | M | Resolve/cache once; state the configured local embedder once | active — R1.7 + embedder message fix queued |
| DUP-41 | SurrealDB server output discarded | Store task used `start /B` with no redirection | surface | M | `surrealdb.out.log` / `surrealdb.err.log` in the logs dir | active — fix in the store-script generator, then re-register |

- **Observability Task 1.1 correlation completed 2026-12-06 (`001fe25d`).**

## J. Production-readiness gaps (from live bug hunt + audits, 2026-12-05)

| ID | Gap | Evidence | Risk | Fix gate |
|---|---|---|---|---|
| DUP-42 | SurrealDB store is unsupervised: `StoreServer::from_config` returns `None` unless `[service.store] enabled=true` (absent in live `phoenix.toml`, field defaults false), so the watchdog's `ensure_running` call never fires; when the store task dies the service loops forever on DB retries | `crates/hosts/phoenix-cli/src/server/store.rs:46`, `service.rs:1110`, `phoenix-config/src/lib.rs:834`/`:1127`; live evidence in `docs/consolidation/bug-hunt-2026-12-05.md` P0-1 (service recovered only after manual `schtasks /Run com.phoenix.store`) | H | Default-enabled managed store for loopback endpoints with program/path defaults that resolve to the existing data dir; test: killing surreal-db recovers via watchdog without manual task run. Also converge launchers (P0-2: ProgramData launcher points at missing repo `phoenix.surrealdb`; registered task runs the Roaming launcher against the real `surreal-data`) |
| DUP-43 | `com.phoenix.agent` task has a 72-hour execution limit, no restart-on-failure, and no start-when-available; the watchdog task is disabled | Production-readiness audit PR-01 (`docs/consolidation/audits/production-readiness-audit.md`); task XML created by bare `schtasks /Create` in `phoenix-supervisor/src/service.rs` | H | Register tasks with `ExecutionTimeLimit=PT0S` (unlimited) equivalents via XML settings, restart-on-failure, start-when-available; verify with `schtasks /query /xml` |
| DUP-44 | No verified logical backup exists; restore cannot activate on the remote `ws://` endpoint | Production-readiness audit PR-02; `backups/` holds raw SurrealKV copies only | H | Scheduled logical backup via `phoenix backup` + restore rehearsal into an isolated namespace; document the remote-endpoint restore path |

Related audits (committed 2026-12-05): `docs/consolidation/bug-hunt-2026-12-05.md`,
`docs/consolidation/audits/production-readiness-audit.md` (18 findings PR-01…PR-18, all six areas `gap`),
`docs/consolidation/audits/docs-accuracy-audit.md` (22 stale claims S-01…S-22, 28 verified-correct),
`docs/consolidation/audits/hardcoding-audit.md` (45 production findings: 14 legit, 19 duplicate-of-canonical, 12 should-be-config).

## Already removed (do not re-add)

| Item | Evidence |
|---|---|
| JS rule constants hand-maintained separately from Rust | `061a3543` generates both from one spec |
| Two ad-hoc model generator invocations in CI | `b3aeff75` unified `scripts/model-config.mjs check` |
| Non-deterministic generated artifacts risk | `c21d552c` pins byte-identical regeneration + price round-trip |
| Duplicate rollback binary in ProgramData | byte-identical copy removed; 105.8 GB free after cleanup |
| Stale build trees | repo `target/` (18.3 GB), `C:\phoenix-target` (546 MB), `.npm-cache`, `.pnpm-store` removed |
| Stale worktree and nested data dirs | `wt/clippy-full` removed (branch kept); repo data dirs archived to `%APPDATA%\phoenix\backups\` |
| pnpm toolchain references | Frontend migrated to Bun (`bun.lock`, `packageManager: bun@1.4.4`); remaining pnpm mentions are historical docs/glob exclusions |

## Deletion order (safest first)

1. Unused manifest edge DUP-18, then transportable imports DUP-14/DUP-15 behind parity tests.
2. Legacy-pointer caching DUP-08 and embedder warning DUP-40 (behavior-identical).
3. Scheduling delegation DUP-20/DUP-21 behind golden next-fire tests.
4. Legacy loader branches DUP-06, then the loader/blobs DUP-05 after loader parity.
5. Provider shims DUP-13/DUP-14 in the `provider-shim-retirement.md` step order; TLS/payload blockers last.
6. Card/execution boundary DUP-23/DUP-24 behind transition tests.
7. Storage/API/frontend/build audits: only items their reports classify as true duplicates with a named canonical target.

Never delete by filename similarity. Every deletion needs its gate green in the same commit series.
