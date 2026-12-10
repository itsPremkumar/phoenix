# Storage / repository duplication audit

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-05. Scope: `crates/platform/storage/*` (21 crates, ~266 `.rs` files,
~85k lines), `config/migrations/*.surql`, and callers of storage surfaces across
`crates/`. Read-only audit: no code edited, no `cargo` run, nothing committed.
Method: `rg` censuses for trait definitions, `impl … for …` blocks, `unavailable(`,
record struct names and field lists, and table names in queries
(`FROM|INTO|UPDATE <table>`), plus a single-pass whole-workspace caller scan for
every stub name. All evidence below is `path:line`.

Constraints honoured throughout: Phoenix uses one **external** SurrealDB service
(`ws://127.0.0.1:8000`, `PHOENIX_SURREAL_ENDPOINT` / `[database.surreal]`) as its
only durable store. Nothing here proposes an embedded engine. Applied migrations
are immutable (checksum-verified at boot, fail-closed); anything needing DDL is
flagged **NEW MIGRATION** (append-only) — never "edit an applied migration".

Cross-reference to `docs/consolidation/DUPLICATION-REGISTER.md`:
DUP-26 (`TaskRecord` in two crates) — **refuted as stated** (see S-10/S-23);
DUP-27 (many repo crates + Store facade stubs) — **confirmed and quantified**
(S-01…S-08); DUP-28 (schema DDL in more than one place) — **mostly refuted**:
the `.surql` files are already the single source, with three deliberate
exceptions (S-18…S-21).

## Census

| Surface | Count | Evidence |
|---|---|---|
| Storage crates | 21 | `crates/platform/storage/` listing: core/work/memory-*/governance/evolution/company/swarm/misc-repos, contracts, records, schema, facade, surrealdb, surreal-engine, artifacts, attachments, backup, continuity, live, persistence |
| Repository traits defined | 63 trait names | 60 in `phoenix-storage-contracts/src/contracts/*` + `StorageHealthRepository` (`phoenix-surreal-engine/src/contracts.rs:9`), `AttachmentStore` (`phoenix-storage-attachments/src/attachment_store/mod.rs:23`), `Connector` (continuity) |
| Trait impls on `Store` (facade) | 56 `impl … for Store` blocks | e.g. `phoenix-storage-facade/src/compat/store/automation.rs:695,804,859,951`; full list in S-01 |
| Trait impls on `Surreal*` repos | ~65 (one per trait, plus `SurrealIdentityRepository` ×2 traits, `SurrealEngine` health) | e.g. work-repos `task_repository.rs:174`, governance `identity.rs:155,491`, engine `connection/mod.rs:1450` |
| Traits with >1 impl | 57 of 63 | 56 are `Store` + `Surreal*` pairs; `CronRepository` adds a third (S-05); `DelegationRepository` is stub+real with no `Store` impl (S-08) |
| Facade inherent `Store` methods (compat layer) | 784 named fns before the trait impls | counted per file in S-02 |
| Facade trait-impl methods on `Store` | 774 | 445 method names exist on **both** surfaces (S-02) |
| `unavailable("…")` stub calls in facade compat | 140 (140 unique names) | definition `compat/store/mod.rs:6-11`; per-file counts in §5 |
| Duplicate struct names inside storage | 29 names defined >1× | field-level comparison in §7 / S-13, S-23, S-24 |
| Migration tables defined | 275 tables, 2,493 fields, 496 indexes | census of `config/migrations/*.surql`; duplicate `DEFINE`s analysed in §6 |

## 1. Summary table

Class key: **true duplicate** = same table/logic/type maintained in ≥2 places that
must be kept in sync by hand · **shim** = delegating/forwarding compatibility layer ·
**stub-live** = unavailable path reachable from real callers · **stub-dead** =
unavailable path with no in-repo caller · **false positive** = investigated, not
duplication (or already consolidated).

| ID / class | Area | Files | Evidence (file:line) | Risk | Canonical target | Migration safety note |
|---|---|---|---|---|---|---|
| S-01 · shim | Facade `Store` re-implements every repository trait next to the real `Surreal*` impl | `phoenix-storage-facade/src/compat/store/*` vs each `phoenix-storage-*-repos` crate | 56 `impl Trait for Store` blocks (e.g. automation.rs:695/804/859/951, ops_channels.rs:1397…2359 — 17 blocks, threads_runs.rs:1138…1356) each delegating to `self.repositories.<field>` (1,100+ `self.repositories.` hits, 0 direct `query_with`/`SELECT` in compat); the real impls sit in e.g. `phoenix-storage-work-repos/src/repositories/task_repository.rs:174`, `…/surreal-engine/src/connection/mod.rs:1450` | **H** — two surfaces to change; `scoped_to` semantics already diverge (see S-03) | The `Surreal*Repository` impls in the `*-repos` crates, consumed via `Repositories`/`SurrealRepositories` trait objects | Code only. No migration |
| S-02 · shim | Facade exposes each operation twice: inherent `impl Store` **and** trait impl, with duplicated delegation bodies | `phoenix-storage-facade/src/compat/store/*.rs` (14 fragment files) | 784 inherent fns vs 774 trait fns, **445 names on both surfaces**; identical bodies e.g. `list_brain_files` at artifacts_brain.rs:76 and :190, `insert_automation` at automation.rs:15 and :700. Stubs exist only on the inherent side (S-06/S-07) | **H** — fix one surface, miss the other; callers cannot tell which they hit | One surface: the trait impls delegating to `Repositories` (S-01). Inherent compat methods deleted caller-by-caller | Code only. No migration |
| S-03 · shim | Two `Repositories` structs with the same 63 fields, plus hand-copied conversion and `scoped_to` lists | `phoenix-storage-facade/src/runtime.rs:44-111` (66 fields), `…/compat/store/mod.rs:32-98` (63 fields, common 63), conversion `runtime.rs:129` (`storage_contracts()`), `scoped_to` `compat/store/mod.rs:101-167` | `scoped_to` mixes real scoping with silent `clone()` for board (:106), audit (:114), automations (:115), capabilities (:119), company_os (:120), context_windows (:121), estops (:125), experts (:127), group_graph (:131), identity (:132), learning (:133), scheduled_jobs (:151), skills (:156), war_rooms (:163), workflows (:164) — owner scoping silently skipped for those fields | **H** — adding a repository means editing 3 field lists; clone-vs-scope drift is a cross-owner leak risk | One struct (`SurrealRepositories`, runtime.rs). Compat `Repositories` becomes a type alias of it | Code only. No migration |
| S-04 · shim | `phoenix-storage-surrealdb` crate is a second composition root duplicating the facade's re-export surface | `phoenix-storage-surrealdb/src/lib.rs:1-134`, `…/repositories/mod.rs:1-65`; cf. `phoenix-storage-facade/src/lib.rs:1-166` | Near-identical ~50-line re-export lists in both (e.g. `TaskRecord` facade lib.rs:67, surrealdb lib.rs:42); surrealdb `repositories/mod.rs` re-exports every `*-repos` module (65 lines); facade already needs `#![allow(ambiguous_glob_reexports)]` (facade lib.rs:3) | M — glob collisions, two places to register a new repo | `phoenix-storage-facade` as the sole composition root; surrealdb crate reduced to a thin alias or deleted | Code only. No migration |
| S-05 · shim | Third `CronRepository` impl wrapping the facade `Store` (shim on a shim) — **live** | `phoenix-storage-surrealdb/src/contracts_cron_repository.rs:7-42` | `StoreCronRepository` delegates via `store.repositories().cron.scoped_to(...)` (:14, macro impl :22); real impl is work-repos `cron_repository.rs:127`; **live caller**: `crates/hosts/phoenix-api-integrations/src/cron.rs:22` | L | `SurrealCronRepository` (work-repos) constructed directly by the API host | Code only. No migration |
| S-06 · stub-live | 31 inherent `Store` methods are `unavailable()` stubs **with live production callers** — those APIs always error today | `phoenix-storage-facade/src/compat/store/{memory,projects,tasks_goals,threads_runs,ops_channels,bots_agents,sessions_context,swarms}.rs` | Full list with caller file:line in §5.1. Clusters: project-instructions API (`phoenix-api-execution/…/project_instructions.rs:64,85,98,121,146`), engines memory API (`…/engines.rs:132,158,176,191,220,239`), kanban (`phoenix-kanban/kanban.rs:326,351,373,403,696`), browser resume (`phoenix-agent/browser.rs:161,227`), resumable runs (`phoenix-agent/lib.rs:5396,5399` — and the test at lib.rs:11121 asserts `unwrap()` on a stub) | **H** — user-visible endpoints/features permanently fail; errors look like backend failures | Implement on the owning trait repository (`ProjectRepository` domain rows, `MemoryRepository`, `ConversationRepository`, `RunRepository`, …) then point the inherent method at it — or delete method+callers | ⚠ **NEW MIGRATION if a table is needed**: no applied migration defines tables for harness runs/lessons, tool permissions, task comments/attachments, project instructions, swarm incidents, or memory-utility/procedure rows (searched all `DEFINE TABLE`s; only `execution_delivery` 0019_execution.surql:83 exists nearby). Precedent pattern: 0023_facade_operations.surql:1-2 added tables *for* previously-unavailable facade ops. Never edit applied files |
| S-07 · stub-dead | 104 inherent `Store` stub methods have **no caller anywhere in `crates/`** (+5 false-positive names, §5.2 = 109 dead stub bodies) | same compat files; whole `proactive.rs` inherent block | Per-file dead lists in §5.3. Largest blocks: projects.rs 35 dead typed wrappers (:160-565) while the live path is generic domain rows (S-12); proactive.rs all 24 (:15-190) while its trait impl delegates live (:196-463); memory.rs chunks/vectors/affective/scenarios (:19-103, :723-964) | L in-repo (M for the pub API) — dead surface misleads maintainers into thinking features exist | Delete the inherent dead methods (keep trait surface). Coordinate as a pub-API break | Code only. No migration (tables, where they exist, stay) |
| S-08 · stub-dead | `NoDelegationRepository` — a full stub trait impl with zero constructions | `phoenix-storage-contracts/src/contracts/delegation_repository.rs:85-122` | All methods error (`Storage` :104, `Unavailable` :109/:118); only references are the definition and the re-export at `contracts/mod.rs:153`. Real impl: `phoenix-storage-swarm-repos/src/delegation_repository.rs:93`, wired at `runtime.rs` (`SurrealRepositories.delegation`) | L | `SurrealDelegationRepository`; delete `NoDelegationRepository` or keep only if an explicit null-object is wanted | Code only. No migration |
| S-09 · true duplicate | The `task` table has four writers/readers with overlapping query logic | `phoenix-storage-core-repos/src/repositories/{core.rs,task_dispatch.rs,swarm_repository.rs}`, `phoenix-storage-work-repos/src/repositories/task_repository.rs`, `phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs` | Core inherent store (120 `pub async fn` in core.rs; `create_task` :3164, `get_task_for_owner` SELECT :3526, `list_tasks_by_goal` :3085-3087) ← wrapped by work-repos `SurrealTaskRepository` (`core: SurrealCoreStore` task_repository.rs:97-99) which **also** queries `task`/`task_route`/`task_dep` directly (:725, :741, :755, :770) ← `task_dispatch` free fns (task_dispatch.rs:96,279,332,399; queries :304,:462,:503) called from task_repository.rs:456,489,517 ← swarm candidate query (swarm_repository.rs:890-891) ← proactive repo repeats the identical task+task_dep+task_route triple **four times** (proactive_repository.rs:2853-2869, :2927-2943, :3051-3065, :3151-3160) | **H** — lease/state/ready semantics in 4 places; the proactive copies have already diverged in shape (no `cancel_requested` filter) | `SurrealCoreStore` (core-repos) as the only `task`-table writer; `SurrealTaskRepository` becomes pure delegation (it already wraps core); proactive/swarm/task_dispatch read via core methods (`list_tasks_by_goal` exists at core.rs:3085) | Code only — same tables/columns. No migration |
| S-10 · true duplicate | Task representation maintained in three shapes: storage row, contract DTO, and manual conversion | `phoenix-storage-core-repos/src/repositories/core.rs:176-217`, `phoenix-storage-records/src/records/core_records.rs:137-170`, `phoenix-storage-work-repos/src/repositories/task_repository.rs:123-166` | `TaskRecord` (core.rs:176) ↔ `TaskRow` (core_records.rs:137) field lists mirror each other (attempts↔attempt, thread of defaults), converted by hand at task_repository.rs:123 (`row()`) and rebuilt at :627, :862. **Within storage, `TaskRecord` is defined exactly once** (core.rs:176, re-exported facade lib.rs:67 / surrealdb lib.rs:42). The second workspace `TaskRecord` is `phoenix-durable-core/src/task.rs:26` — a durable-execution checkpoint record (`checkpoint: Value`, `TaskStatus::Sleeping{until}`), unrelated to the task table (see S-23) | M — adding a task column means editing 3 places + conversion; DUP-26's premise is wrong but the DTO mirroring is real | `TaskRecord` stays the storage row; `TaskRow` retained only as the contract DTO with the single `From` conversion living beside it in records/work-repos (already the case at :123 — do not add a third) | Code only. No migration (serde-defaulted columns already in applied DDL) |
| S-11 · true duplicate | **Two project table families live at once**: legacy `project*` vs canonical `phoenix_project*` | `config/migrations/{0004_core,0001_base,0015_project_domain,0026_project_unification}.surql`; `phoenix-storage-company-repos/src/company_project_recall.rs`; `phoenix-storage-work-repos/src/repositories/project_repository.rs` | Legacy: `project` (0004_core.surql:1206), `project_decision` (:1227), `project_handoff` (:1285) — read/written by company recall (company_project_recall.rs:75-88 update, :104-111 hybrid search, :148-173 relate, :502-567 lock/conflict). Canonical: `phoenix_project` (0001_base.surql:62) + 14 `phoenix_project_*` domain tables (0015_project_domain.surql:4-17), used by work-repos project repo (`RecordId::new("phoenix_project",…)` project_repository.rs:31; SELECTs :109,:204,:218; DELETE :283). Relations in 0020 still point at the legacy family (`decision_grounded_in … IN project_decision` 0020_surrealdb4_agentic.surql:60, `handoff_grounded_in` :67). Unification is **staged, not applied**: `CONSOLIDATION_MIGRATION_FILES` migrations.rs:507, files 0026-0029 documented migrations.rs:46-68, boot-gated by `PHOENIX_STORAGE_CONSOLIDATION` (migrations.rs:124,128-130) | **H** — decisions/handoffs written via recall are invisible to `ProjectRepository` and vice versa; split-brain data | `phoenix_project*` family. The already-authored staged migrations are the vehicle | ⚠ **NEW MIGRATION (already staged — do not hand-edit applied 0001/0004/0015)**: apply 0026-0029 only through the existing opt-in + attestation path (`configure…` boot policy connection/mod.rs:634-660; backfill code behind `PHOENIX_CONSOLIDATION_*` flags, migrations.rs:48-50). Any later drop of legacy tables needs a further append-only migration >101 plus the phase-6 cutover noted at migrations.rs:62. Editing applied files will trip checksum drift (connection/mod.rs:654-660) |
| S-12 · true duplicate | Eleven typed `Project*Record` structs in core-repos are dead copies; the live project repo uses generic JSON domain rows | `phoenix-storage-core-repos/src/repositories/core.rs:402-539`; `phoenix-storage-work-repos/src/repositories/project_repository.rs:11-26,26-35` (trait) | `ProjectRecord` :402, `ProjectDecisionRecord` :417, `ProjectLockRecord` :432, `ProjectLockRequestRecord` :446, `ProjectHandoffRecord` :460, `ProjectConflictRecord` :475, `ProjectCheckpointRecord` :490, `ProjectCrewRecord` :502, `ProjectPresenceRecord` :514, `ProjectJournalRecord` :525, `ProjectTrajectoryRecord` :539 — each occurs once in core.rs (its definition) plus facade/surrealdb re-exports (facade lib.rs:59-63, surrealdb lib.rs:38-40), never queried. The live trait is CRUD + untyped `list/put/update/remove_domain_row(kind,…)` (contracts project_repository.rs:26-35) over `phoenix_project_*` schemaless tables | M — a second, unused typed model of the same tables invites wiring the wrong one | Work-repos private `ProjectRecord` (project_repository.rs:11) + domain rows; delete the core typed block (or adopt typed records *in* work-repos — not both) | Code only. Tables unchanged. No migration |
| S-13 · true duplicate | Same-name, same-table record structs defined in two crates (field lists must be synced by hand) | see evidence | `SwarmRecord`: core.rs:326 vs core-repos swarm_repository.rs:17 (near-identical; the private copy lacks only `id`) · `ProjectRecord`: core.rs:402 vs work-repos project_repository.rs:11 (superset of +3 fields) · `DependencyEdge`: proactive_repository.rs:305 vs work-repos task_repository.rs:44 (identical fields `task, dependency`) · `LexicalCandidate`: contracts memory_substrate.rs:3162 vs memory-records recall.rs:246 (identical `id, bm25`) · `AuditCursor{seq}`: core.rs:561 vs misc-repos audit_repository.rs:38 (+ two more local `Cursor{seq}` at audit_repository.rs:314,:382) · `ExistsRecord{record_id}`: agent_message_repository.rs:33 vs swarm_repository.rs:63 · `MemoryRecord`: substrate :62 vs memory-records memory.rs:16 (see S-15) | M — silent field drift between decode structs for the same rows | `phoenix-storage-records` row types (the crate that exists for this) or the core-repos originals; one definition per table | Code only, but decode structs must stay field-compatible with existing rows. No migration |
| S-14 · true duplicate | Legacy `BackupManifest` kept beside the canonical one, with hand-written adapters (documented transitional) | `phoenix-storage-persistence/src/persistence/backup.rs:13,21,38-72,142-151`, `phoenix-storage-backup/src/backup/mod.rs:63` | persistence imports the backup-crate type `as CanonicalBackupManifest` (:13), defines its own legacy struct (:21, different fields), and maintains `From` (:38) / `TryFrom` (:69) plus alias-use tests (:144,:206) pinning that they are *not* the same type (`TypeId` assertions :150-151). Live CLI use goes to the canonical type via `phoenix_storage_surrealdb::backup::BackupManifest` (`crates/hosts/phoenix-cli/src/workspace/backup.rs:144`) | M — manifest wire-format drift breaks old-backup restore | `phoenix_storage_backup::backup::BackupManifest` (backup/mod.rs:63); legacy struct deleted once old manifests expire, adapters kept until then | No DB migration. **Wire-format caution**: keep `TryFrom` tolerant until pre-cutover backups age out |
| S-15 · true duplicate | Memory has two full APIs on the same `memory_item` table: `MemoryRepository` (trait + SurrealMemoryStore) and `MemorySubstrate` (contracts, engine-direct), plus duplicated recall DTOs | `phoenix-storage-contracts/src/memory_substrate.rs` (3,530 lines), `phoenix-storage-contracts/src/contracts/memory_repository.rs`, `phoenix-storage-memory-records/src/{recall.rs,repositories/memory.rs}` | Substrate: `MemorySubstrate{engine}` memory_substrate.rs:1094-1098, 45 `pub async fn`, own types `MemoryRecord` :62, `RecallQuery` :584, `RecallHit` :660, `RecallEnvelope` :3220, queried at :1166. Repo side: `SurrealMemoryStore` impl at memory.rs:1996 `memory_substrate()` returns `Some(MemorySubstrate)` (:1997) — i.e. the trait *contains* the second API; its own `MemoryRecord` memory.rs:16, `RecallQuery` memory.rs:450; recall.rs maintains endpoint DTOs `RecallQuery` :35 / `RecallHit` :78 / `RecallEnvelope` :270 **and** adapters from the canonical ones, a duplication recall.rs itself documents (:18-32, `From` impls :96-120). `memory_item` is also queried at recall.rs:195, memory.rs:700, company_project_recall.rs:199, live changefeed.rs:151, engine repair connection/mod.rs:825 (last three are legitimate consumers/repair, not the duplicate) | **H** — two recall/ranking implementations (substrate recall vs repo search vs hybrid recall) can drift in filtering/order | Contracts `memory_substrate` types as the one DTO set; **one** impl chosen (either substrate-on-engine *or* `SurrealMemoryStore`), the other deleted; recall.rs consumes canonical types directly | Code only if tables stay. ⚠ Its DDL lives in applied 0003_substrate.surql (embedded at migrations.rs:294-299) — do not edit it; any substrate table change needs a **new** append-only migration. Note `MemorySubstrate::apply_schema` (memory_substrate.rs:1117-1121) re-applies 0003 outside the versioned runner and is live (`phoenix-mcp/src/servers/memory_substrate.rs:217`) — fold into S-20 |
| S-16 · true duplicate | `usage_record` aggregations written three times | `phoenix-storage-core-repos/src/repositories/core.rs`, `phoenix-storage-misc-repos/src/repositories/usage_repository.rs`, `phoenix-storage-swarm-repos/src/repositories/bot_repository.rs` | Core: `apply_provider_usage_for_owner` core.rs:2360, `list_usage_records_for_owner` :2496 (SELECTs :2505-2544), `usage_totals_for_owner` :2520. Misc dashboards: usage_repository.rs:122,:131 (unknown-cost counts), :179,:194 (model/day periods), :219 (per-run). Swarm bot totals: bot_repository.rs:957 (`count()/math::sum` over same table) | M — billing/cost totals can disagree (unknown-cost and period semantics re-derived per site) | Misc-repos `SurrealUsageRepository` (`UsageRepository` trait); core/swarm call it instead of re-aggregating | Code only. `cost_micros` optionality already handled by applied 0100 (see §6) — no new migration |
| S-17 · true duplicate | Audit sequencing/query logic duplicated between core store and misc audit repo, owner-scoped and unscoped variants side by side | `phoenix-storage-core-repos/src/repositories/core.rs:4829,4848,561`; `phoenix-storage-misc-repos/src/repositories/audit_repository.rs:38,137-143,287-389` | Core `append_audit` (core.rs:4829) queries `audit_event` seq at :4848 with its own `AuditCursor` (:561). Misc repo re-implements cursor allocation (`audit_source_cursor` at :137, collision-checked query :143) and carries **paired** unscoped/owner queries: :287 vs :351, :304 vs :369, :320 vs :389, each with local `Cursor` structs (:314,:382). Staged 0027 redefines `audit_source_cursor.key/seq` already defined in applied 0024 (§6) | M — seq/collision semantics in two places at cutover | Misc-repos `SurrealAuditRepository` owns `audit_event`/`audit_source_cursor`; core `append_audit` delegates to it | ⚠ **NEW MIGRATION path already staged**: apply 0027 only via the consolidation opt-in (migrations.rs:51-53); do not edit applied 0024_durability.surql |
| S-18 · false positive | "Schema DDL defined in three places" — **already consolidated; the three sources are one source plus two deliberate exceptions** | `config/migrations/*.surql`, `phoenix-storage-schema/src/{migrations.rs,schema/mod.rs,execution_schema.rs}`, `phoenix-surreal-engine/src/connection/mod.rs` | `migrations.rs:1-11` documents it: DDL lives solely in `.surql` files, embedded via `include_str!` (e.g. :297, :303-329 — 26 base files + 0099); `schema::all_statements()` only delegates (schema/mod.rs:81-83) and `execution_schema` only delegates (`statements_for_version(19)`, execution_schema.rs:14-19, with a test pinning equality :38-43). The one inline copy, `SCHEMA_VERSION_DDL` (connection/mod.rs:68-74), is the migration ledger table itself and *must* exist before the runner reads it (:638-640) — documented at :65-67. Repeated `DEFINE TABLE`s across files are intentional `OVERWRITE` permission migrations (§6), not copies | L as-is; **H if “cleaned up”** — deleting an OVERWRITE or editing an applied file breaks checksums/deployments | `config/migrations/*.surql` as sole DDL source (status quo); `SCHEMA_VERSION_DDL` stays inline by necessity | ⚠ **Do not edit applied migrations.** New DDL = new append-only file. See §6 |
| S-19 · shim | Legacy schema bootstrap re-applies *all* DDL every boot, bypassing the migration ledger (env-gated compat path) | `phoenix-surreal-engine/src/connection/mod.rs:43,99-103,536-552,573-590,1221-1226` | `PHOENIX_LEGACY_SCHEMA_INIT` → `apply_legacy_schema` (:585-590) loops `schema::all_statements()`; server permissions are additionally re-applied via `apply_server_permissions` (:1221-1226 → `server_permissions_statements`) on this path only (:573-579); mutually exclusive with consolidation boot (:536-542). Default (env unset) = versioned runner (:545-552) | **H if enabled** — no checksum verification, silent drift, conflicts with attestation | Versioned runner `apply_versioned_migrations` (connection/mod.rs:627+) exclusively | Code/env only to retire. Verify no deployment sets the env var before deletion. No migration |
| S-20 · true duplicate | Boot-time schema/data repair outside the migration ledger runs on every startup | `phoenix-surreal-engine/src/connection/mod.rs:543,572,823-831,1035-1074` | `migrate_memory_fact_schemafull` (:1035) inspects `INFO FOR DB` at every `apply_schema` (:543) and `REMOVE TABLE memory_fact` (:1073) if empty-and-schemaless; `repair_memory_defaults` (:823-831) `UPDATE memory_item SET pillar/category/trust …` on every boot (:572). Plus `MemorySubstrate::apply_schema` re-applying 0003 (memory_substrate.rs:1117-1121, live caller phoenix-mcp memory_substrate.rs:217) | **H** — schema mutations invisible to `schema_version` checksums; a `REMOVE TABLE` at boot is one empty-check away from data loss | Versioned migrations (append-only) + the existing attestation pattern for data fixes | ⚠ **NEW MIGRATION required** to fold either repair into the ledger (one-shot, attested). Do not edit applied 0001/0002 where `memory_fact`/`memory_item` are defined. Removing the boot repairs without a migration leaves pre-existing datastores unrepaired |
| S-21 · shim | Non-remote endpoint variants (`Memory`, `Local` path) remain wired through config, `Store::new`, and the runtime — compat paths against the external-only rule | `phoenix-surreal-engine/src/config.rs:124-191`, `connection/mod.rs:1500-1544,1579-1655`, `phoenix-storage-facade/src/{runtime.rs:207-210,compat/store/mod.rs:224-278}` | `SurrealEndpoint::{Memory,Local,Remote}` (config.rs:124-132); `as_url` maps them to `"memory"` / `"surrealkv://{path}"` / ws url (:185-191); connect goes through `surrealdb::engine::any::connect(endpoint.as_url())` (connection/mod.rs:1544) with retry/error arms per variant (:1500-1505,:1579-1584,:1628-1654); `Store::new` maps `":memory:"`/empty/path to Memory/Local (compat mod.rs:231-237); `SurrealRepositories::open_in_memory` (runtime.rs:207-210); endpoint *resolution* already prefers Remote from env/file (config.rs:149-183) and `Default` falls back to Memory only for tests (config.rs:134-143) | **H** — split-brain: processes on different topologies cannot see each other's data; in-memory tests mask the real ws path | **Remote`ws://` endpoint only** (external SurrealDB server), per repository AGENTS.md. This audit does not propose any embedded replacement; tests that need a store must use an isolated namespace/database on a real service | No DB migration. Topology/test-harness change: retiring `Memory`/`Local` arms is breaking for in-process tests — sequence it as its own change, never by adding a new embedded mode |
| S-22 · false positive | Contract trait default methods that return `Unavailable` look like stubs — the real Surreal impls override every one of them | `phoenix-storage-contracts/src/contracts/{peer_repository.rs,approval_repository.rs,cross_session.rs,capability_ledger.rs,memory_repository.rs,run_repository.rs}` | Peer defaults (:21,:33,:49,:111,:116,:121,:129) overridden at swarm-repos peer_repository.rs:442,505,537,978,1005,1062. Approval `list_resumable_approvals` default (approval_repository.rs:17-21) overridden at governance approval_repository.rs:99 → core.rs:4456. Cross-session default (cross_session.rs:93) overridden at memory-records cross_session.rs:148. Capability `list_all_owners_for_recovery` default (capability_ledger.rs:131-141) overridden at governance capability_ledger.rs:452. `MemoryRepository` macro generates **74** default-`Unavailable` methods (memory_repository.rs:17-21, names :84-159) — **all 74 are overridden** in `SurrealMemoryStore` (impl memory.rs:1996; verified name-by-name). Run-cursor `Unavailable` (run_repository.rs:52-64) is conditional fallback logic inside a working default impl, not a stub | L — only a hazard if a *future* backend forgets an override; the error is loud, not silent | Status quo (trait defaults for optional capabilities). `NoDelegationRepository` is the exception — see S-08 | Code only. No migration |
| S-23 · false positive | Same-name record types that are **different tables/mechanisms** — naming collisions, not duplication | see evidence | `MessageRecord` ×3: agent_message_repository.rs:11 → `agent_message` (:162), core.rs:34 → `message` (:1777), cross_session.rs:30 → `session_message` (:366). `AuditRecord`: mod_repository.rs:44 (mod audit) vs misc audit_repository.rs:11 (`audit_event`). `BeliefRecord`: learning_repository.rs:41 (`learning_belief`) vs memory.rs:91 (memory belief entity). `CapabilityRecordRow`: governance capability_ledger.rs:14 (ledger) vs records capability.rs:11 (bot scores) — identical name, disjoint fields. `UsageRecord`: records core_records.rs:276 (`usage_record`) vs work skill_repository.rs:55 (skill usage). `CheckpointStore` ×2: artifacts checkpoint/mod.rs:33 (filesystem, `open(root)` :38) vs persistence checkpoint.rs:233 (Surreal workflow checkpoints, `with_engine` :249). `SessionSnapshot`: continuity handoff.rs:8 vs contracts session_snapshot.rs:7. `CompatThreadRecord` (assistant_repository.rs:29) is an `assistant_thread` mapping row (:121), not the `thread` table. Durable `TaskRecord` (durable-core task.rs:26) | L — confusion only; no shared rows or logic | Keep both; rename the non-canonical crate's type opportunistically (e.g. ledger/skill variants) when next touched | Code only. No migration |
| S-24 · false positive | Micro single-field projection structs (`Count`, `CountRecord`, `CountRow`, …) redefined per query site | core.rs:566,2063; task_dispatch.rs:21; swarm_repository.rs:59; context_windows.rs:46; cross_session.rs:47; notification_repository.rs:231; bot_repository.rs:73; backup/mod.rs:137; memory_substrate.rs:1967; graph_repository.rs:151; memory.rs:2149,2173; connection/mod.rs:1057; batch_repository.rs:81; effects_repository.rs:50 | 29 duplicate struct names exist in storage overall; most are 1-field `{total}`/`{count}`/`{seq}` SurrealValue decode structs local to one query. Centralising them costs more than it saves (`ExistsRecord`/`AuditCursor` pairs are counted in S-13 because they cross crates for the same table) | L | Status quo (local projections). Do not spend consolidation effort here | Code only. No migration |

Counts by primary class (24 summary rows): **true duplicate 10** (S-09, S-10,
S-11, S-12, S-13, S-14, S-15, S-16, S-17, S-20) · **shim 7** (S-01, S-02, S-03,
S-04, S-05, S-19, S-21) · **stub-live 1 row / 31 stub methods** (S-06) ·
**stub-dead 2 rows / 109 stub bodies + 1 stub impl** (S-07, S-08) ·
**false positive 4** (S-18, S-22, S-23, S-24).

## 2. Top 10

1. **S-11 — Two project families (`project*` vs `phoenix_project*`).** Live
   split-brain data: company recall reads/writes the legacy family
   (company_project_recall.rs:75-173,502-567), `ProjectRepository` the canonical
   one (project_repository.rs:31,109-283). The staged 0026–0029 migrations +
   attestation path (migrations.rs:46-68,507) are the only safe vehicle —
   ⚠ new-migration territory, never edit applied 0001/0004/0015.
2. **S-06 — 31 `unavailable()` stubs are live.** Whole HTTP/plugin features
   always error: project instructions, engines memory utilities, kanban
   comments/attachments, harness recording, browser resume, resumable-run
   checks, tool permissions, bot transition, swarm incidents. §5.1 lists every
   caller. Implement on the owning trait repos; ⚠ new tables need new migrations.
3. **S-09 (+S-10) — Four writers for the `task` table, three task shapes.**
   Core inherent store → work trait repo (which re-queries directly) →
   task_dispatch free fns → swarm/proactive direct queries, the proactive
   triple-query copy-pasted four times (proactive_repository.rs:2853,2927,3051,
   3151). Canonicalise on `SurrealCoreStore`; kill the direct queries.
4. **S-01+S-02+S-03 — The facade is a triple surface.** 56 dual trait impls,
   784 inherent + 774 trait methods with 445 duplicated names, and two
   63-field `Repositories` structs with a hand-copied `scoped_to` that silently
   `clone()`s 14 repos unscoped (compat/store/mod.rs:106-164). This is the
   centre of gravity for DUP-27: delete the inherent surface and one struct.
5. **S-15 — Memory dual API.** `MemorySubstrate` (contracts, 3,530 lines)
   inside `SurrealMemoryStore`'s trait, plus documented duplicate recall DTOs
   (recall.rs:18-32). Two recall implementations over `memory_item` will drift.
6. **S-20 — Boot-time repairs bypass the migration ledger** every startup
   (`REMOVE TABLE memory_fact` connection/mod.rs:1073; `UPDATE memory_item …`
   :823-831; substrate `apply_schema` memory_substrate.rs:1124). ⚠ Fold into
   append-only migrations; do not touch applied 0001/0002.
7. **S-19+S-21 — Compat boot/topology paths:** legacy re-apply-all-DDL
   (`PHOENIX_LEGACY_SCHEMA_INIT`, connection/mod.rs:585) and `Memory`/`Local`
   endpoints (config.rs:185-191, compat/store/mod.rs:231-237) against the
   external-SurrealDB-only rule. Default paths are already correct; retire the
   compat arms, propose nothing embedded in their place.
8. **S-16 — `usage_record` aggregated in three crates** (core.rs:2496-2544,
   usage_repository.rs:122-219, bot_repository.rs:957): billing totals derived
   three ways. Canonicalise on misc-repos `SurrealUsageRepository`.
9. **S-12+S-13+S-14 — Dead/duplicate record types.** Eleven dead core
   `Project*Record`s (core.rs:402-539), same-table pairs (`SwarmRecord`
   core.rs:326 vs swarm_repository.rs:17, `DependencyEdge`, `LexicalCandidate`,
   `AuditCursor`), and the documented legacy `BackupManifest`
   (persistence/backup.rs:21 vs backup/mod.rs:63). One definition per table in
   `phoenix-storage-records`.
10. **S-18 — Schema is already consolidated; protect it.** `.surql` files are
    the single DDL source (migrations.rs:1-11,297-329); `all_statements()` and
    `execution_schema` are delegating aliases; `SCHEMA_VERSION_DDL`
    (connection/mod.rs:68-74) must stay inline. The remaining repeated
    `DEFINE`s are intentional `OVERWRITE` permission migrations (§6).
    Runner-up code-only shims: S-04 (surrealdb crate = second composition
    root) and S-05 (`StoreCronRepository`, live at
    phoenix-api-integrations/cron.rs:22).

## 3. (Reserved — see §5 for stubs, §6 for schema, §7 for record census)

## 4. How the layers actually stack

For orientation during consolidation (all counts from §1 evidence):

```
callers ─► Store (facade compat) ──inherent──┐ 784 fns, 140 unavailable() stubs
          │                                  └─► trait impls ─► Repositories (63 fields)
          └─► SurrealRepositories (runtime, 66 fields) ─► Arc<dyn Trait> per repo
                    └─► Surreal*Repository (one per trait, in *-repos crates)
                              └─► SurrealCoreStore (core-repos core.rs, 120 pub fns)
                                        └─► SurrealEngine ─► external SurrealDB (ws)
```

Duplication lives at every arrow: inherent-vs-trait (S-02), Store-vs-Surreal
(S-01), runtime-vs-compat structs (S-03), trait-repo-vs-core direct queries
(S-09), and the surrealdb crate re-exporting the whole stack a second time
(S-04). The `*-repos` crates themselves are **not** duplicates of each other —
each owns a disjoint trait set; the overlap is the facade above them.

## 5. Stub / compat paths: dead vs live

Method: extracted all 140 `unavailable("name")` operations in
`phoenix-storage-facade/src/compat/store/` (definition compat/store/mod.rs:6-11),
then scanned every `.rs` file under `crates/` for `.name(` occurrences
(multiline-aware), and classified by receiver. A stub is **live** only if a
caller resolves to the facade `Store` inherent method; same-name hits on other
types are listed separately as false positives. Caveat: this proves in-repo
liveness; `Store` is `pub`, so external callers cannot be excluded by grep.

### 5.1 Live stubs (31) — inherent `Store` method always errors, caller is real

| Stub (definition) | Live caller(s) |
|---|---|
| `transition_bot_state` bots_agents.rs:230 | `crates/hosts/phoenix-api-company-workforce/src/workforce.rs:1253` (`state.store.transition_bot_state`) |
| `record_memory_utility` memory.rs:331 | `crates/hosts/phoenix-api-execution/src/execution/engines.rs:220` |
| `list_memory_utility` memory.rs:339 | engines.rs:191 |
| `record_procedure_verdict` memory.rs:348 | engines.rs:176 |
| `recall_procedures` memory.rs:358 | engines.rs:158 |
| `capture_reminder` memory.rs:369 | engines.rs:132; `crates/plugins/agents/phoenix-agent/src/lib.rs:5045` (`store.capture_reminder("workspace",…)`, spawn at :5043-5050 swallows the error as a warning) |
| `get_extraction_health` memory.rs:389 | engines.rs:239 |
| `insert_harness_run` ops_channels.rs:924 | `crates/plugins/learning/phoenix-harness/src/service.rs:215` (`store: Option<Arc<…Store>>` service.rs:92,119) |
| `insert_harness_selection` ops_channels.rs:954 | service.rs:242 |
| `insert_harness_lesson` ops_channels.rs:971 | service.rs:287 |
| `upsert_project_instruction` projects.rs:146 | `crates/hosts/phoenix-api-execution/src/execution/project_instructions.rs:85` |
| `list_project_instructions` projects.rs:155 | project_instructions.rs:64; phoenix-agent lib.rs:5013 |
| `attach_project_thread` projects.rs:170 | project_instructions.rs:121 |
| `detach_project_thread` projects.rs:179 | project_instructions.rs:146 |
| `list_project_threads` projects.rs:187 | project_instructions.rs:98 |
| `project_for_thread` projects.rs:195 | phoenix-agent lib.rs:5007 |
| `enqueue_delivery` sessions_context.rs:149 | `crates/plugins/protocols/phoenix-channels/src/manager.rs:331` (`store: Store` manager.rs:166) |
| `list_swarm_incidents` swarms.rs:311 | `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs:3416` |
| `add_task_comment` tasks_goals.rs:401 | `crates/plugins/work/phoenix-kanban/src/kanban.rs:326` |
| `list_task_comments` tasks_goals.rs:409 | kanban.rs:351 |
| `add_task_attachment` tasks_goals.rs:420 | kanban.rs:373 |
| `list_task_attachments` tasks_goals.rs:428 | kanban.rs:403 |
| `unblock_task` tasks_goals.rs:438 | kanban.rs:696 |
| `assign_task_owner` tasks_goals.rs:466 | `crates/hosts/phoenix-cli/src/ops/kanban.rs:169,220` |
| `prepare_browser_resume` threads_runs.rs:43 | `crates/plugins/agents/phoenix-agent/src/browser.rs:227` |
| `prepare_browser_run` threads_runs.rs:54 | browser.rs:161 |
| `is_resumable_root_chat` threads_runs.rs:553 | phoenix-agent lib.rs:5396 (`store: Store` lib.rs:369) |
| `is_resumable_subagent` threads_runs.rs:561 | phoenix-agent lib.rs:5399; test lib.rs:11121 (`assert!(…unwrap())` — cannot pass against the current stub) |
| `set_tool_permission` threads_runs.rs:1097 | `crates/hosts/phoenix-api-integrations/src/tool_permissions.rs:102` |
| `list_tool_permissions` threads_runs.rs:1114 | tool_permissions.rs:63 |
| `remove_tool_permission` threads_runs.rs:1123 | tool_permissions.rs:121 |

Note the shadowing pattern: for `classify_run_failure` and
`delete_thread_feedback` the *trait* paths are live (internal delegations at
threads_runs.rs:537/:1417 and threads_runs.rs:796 / sessions_context.rs:955)
while the inherent stubs with the same names are dead — exactly the S-02 hazard.

### 5.2 False-positive names (5) — `.name(` hits exist, but never on facade `Store`

| Stub (definition) | Why the hits are not this stub |
|---|---|
| `consolidate` memory.rs:273 | Callers are a consolidation service (`phoenix-api-cognitive/…/agent_memory.rs:823`, `phoenix-cli/…/memory.rs:1119`, `phoenix-memory-support/router.rs:258`), not `Store` |
| `delete_memory` memory.rs:1057 | Caller `phoenix-swarm/src/swarms/memory.rs:69` is on `Arc<dyn SwarmsStore>` (field :23), the swarm plugin's own trait |
| `classify_run_failure` threads_runs.rs:109 | Callers use `.runs()` trait object (`phoenix-agent/lib.rs:6059,6767`); facade-internal hits are `repositories.runs.…` (threads_runs.rs:537,:1417) |
| `next_event_seq` threads_runs.rs:678 | Callers are `Arc<dyn SwarmStore>` (`phoenix-swarm/plugin.rs:154,:211`; `telemetry/metrics.rs:68`, field :30) |
| `delete_thread_feedback` threads_runs.rs:785 | Callers use a `ConversationRepository` trait object (`phoenix-api-core/…/threads.rs:1741,1783`); internal hits are `repositories.conversations.…` |

These 5 stub bodies are therefore **dead** (counted in the 109), even though
the operation names are live elsewhere.

### 5.3 Dead stubs (104 by name, 109 bodies incl. §5.2) — grouped by file

All definitions are inherent `impl Store` methods returning
`unavailable("<name>")`; no `.name(` hit exists outside the definition file
(except §5.2). Method for the whole block noted per row.

| File (compat/store) | Dead count | Names (definition lines) |
|---|---|---|
| automation.rs | 2 | `list_cron_jobs_for_owner` :243, `due_cron_jobs_for_owner` :284 — superseded by live `CronRepository` trait path (automation.rs:804) |
| bots_agents.rs | 1 | `insert_bot` :188 (`transition_bot_state` :230 is live, §5.1) |
| memory.rs | 23 | `record_affective` :19, `list_affective` :28, `mean_mood` :33, `insert_scenario` :44, `recall_scenarios` :54, `list_scenarios` :63, `replace_memory_chunks` :74, `search_memory_chunks` :83, `memory_chunk_count` :88, `append_daily_log` :98, `list_daily_logs` :103, `record_extraction_health` :381, `clear_beliefs` :521, `list_incoming_memory_relations` :723, `list_memory_lifecycle` :810, `upsert_memory_lifecycle` :818, `search_memory_fts_ranked` :934, `upsert_memory_vector` :945, `memory_vectors` :954, `delete_memory_vector` :959, `rebuild_memory_search` :964, `approve_pending_memory_proposal` :1013, `insert_memory` :1018 |
| mod.rs | 4 | `new_at_version` :221, `execute_statement` :296 (deliberate: generic SQL passthrough refused, :283-296), `schema_version` :328, `vacuum_into` :332 — SQLite-era surface; real equivalents are `checkpoint_database` (:300) / engine health |
| ops_channels.rs | 2 | `insert_usage` :1242 (live path is `UsageRepository` trait, S-16), `export_legacy_war_rooms` :1321 |
| proactive.rs | 24 | **Entire inherent block** :15-:190 (`proactive_upsert_item` … `proactive_pending_approval_count`). The live API is the trait impl at :196 delegating to `SurrealProactiveCandidateRepository` (evolution-repos proactive_repository.rs:1863) |
| projects.rs | 35 | `remove_project_instruction` :160, `decide_project_decision` :295, `insert_project_lock` :303, `list_project_locks` :311, `release_project_lock` :316, `insert_project_lock_request` :324, `list_project_lock_requests` :332, `resolve_project_lock_request` :341, `insert_project_handoff` :349, `list_project_handoffs` :357, `accept_project_handoff` :362, `insert_project_conflict` :370, `list_project_conflicts` :378, `resolve_project_conflict` :387, `insert_project_checkpoint` :395, `list_project_checkpoints` :403, `insert_project_claim` :411, `list_project_claims` :419, `insert_project_evidence` :427, `list_project_evidence` :435, `insert_project_approval` :443, `list_project_approvals` :451, `resolve_project_approval` :461, `add_project_crew` :471, `remove_project_crew` :480, `list_project_crew` :488, `set_project_presence` :498, `list_project_presence` :506, `append_project_event` :514, `list_project_events` :523, `insert_project_goal` :531, `list_project_goals` :539, `update_project_goal_state` :548, `insert_project_trajectory` :556, `list_project_trajectories` :565. Live equivalents: trait domain rows (S-12) — e.g. crew is implemented live via `put_domain_row("crew",…)` at projects.rs:34-47 |
| sessions_context.rs | 2 | `search_sessions_for_owner` :510, `rebuild_session_index` :515 (`enqueue_delivery` :149 is live) |
| swarms.rs | 2 | `insert_swarm` :115, `insert_swarm_incident` :303 (`list_swarm_incidents` :311 is live) |
| tasks_goals.rs | 1 | `goal_task_assignments` :583 (other 6 in file are live) |
| threads_runs.rs | 8 | `list_bot_scoped_threads` :35, `archive_thread` :227, `unarchive_thread` :232, `insert_event` :626, `list_thread_branches` :757, `insert_thread_suggestion` :862, `set_thread_agent_message_status` :927, `get_tool_permission` :1106 |

Per-file stub totals check: automation 2, bots_agents 2, memory 31, mod 4,
ops_channels 5, proactive 24, projects 41, sessions_context 3, swarms 3,
tasks_goals 7, threads_runs 18 = **140**. Live 31 + dead-by-name 104 +
false-positive-name 5 = 140. ✔

### 5.4 Other compat paths (not `unavailable()`)

| Path | Verdict | Evidence |
|---|---|---|
| Legacy schema re-apply (`PHOENIX_LEGACY_SCHEMA_INIT=1`) | **Live-if-enabled shim** (S-19); default off | connection/mod.rs:43,99-103,545-552,585-590 |
| `SurrealEndpoint::Memory` / `::Local` | **Live compat** (S-21) — reachable via `Store::new` and `open_in_memory`; tests | config.rs:125-191, compat/store/mod.rs:231-237, runtime.rs:207-210 |
| `MemorySubstrate::apply_schema` (re-applies 0003 outside ledger) | **Live shim** | memory_substrate.rs:1117-1121; caller phoenix-mcp memory_substrate.rs:217; 0003 also in versioned set (migrations.rs:294-299) |
| `SCHEMA_VERSION_DDL` inline | **Live, intentional** (bootstrap ledger table) — not a duplicate | connection/mod.rs:65-74, applied :638-640 |
| `execution_schema_statements()` | **Resolved shim** — delegates to embedded 0019, test-pinned | execution_schema.rs:14-19,38-43 |
| `apply_server_permissions()` (pub) | **Live only on legacy path** | connection/mod.rs:1221-1226, called :578; duplicated by runner's 0099 handling |
| `StoreCronRepository` | **Live shim** (S-05) | contracts_cron_repository.rs:22; caller phoenix-api-integrations/cron.rs:22 |
| `NoDelegationRepository` | **Dead stub impl** (S-08) | delegation_repository.rs:85-122; zero constructions |
| `FlakyRepository` (AuditRead) | Test-only double, not production duplication | facade support/audit_recorder.rs:286 |
| Trait default `Unavailable` methods | **False positives** — all overridden (S-22) | §S-22 evidence |
| `Store::new(path)` file-branch error | Dead-by-design guard (returns `Unavailable` for legacy file DBs, compat/store/mod.rs:225-230) — keep until `Store::new` itself is retired | compat/store/mod.rs:224-278 |

## 6. Schema deep-dive (DUP-28)

The three candidate sources, and their actual relationship:

1. **`config/migrations/*.surql`** — canonical. 26 base files (0001–0024,
   0100, 0101) + 0099 server-permissions + staged 0026–0029. Census:
   275 `DEFINE TABLE`, 2,493 `DEFINE FIELD`, 496 `DEFINE INDEX`.
2. **`phoenix-storage-schema`** — generated/loader only. `migrations.rs`
   embeds the `.surql` files with `include_str!` (:297, :303-329, :335);
   `schema::all_statements()` delegates (schema/mod.rs:81-83);
   `execution_schema` delegates to version 19 (execution_schema.rs:14-19).
   Table-name constants in schema/mod.rs:21-79 are the only hand-kept list —
   a naming convenience, not DDL.
3. **`phoenix-surreal-engine` inline DDL** — exactly one intentional copy:
   `SCHEMA_VERSION_DDL` (connection/mod.rs:68-74), the ledger table the runner
   needs before it can read its own ledger (:638). Everything else DDL-shaped
   in the engine is either the legacy re-apply loop (S-19) or boot repairs
   (S-20), not a second schema copy.

Repeated `DEFINE`s **within** the applied migration set (census-verified;
all are deliberate `OVERWRITE` upgrades, mostly adding `PERMISSIONS`):

- `memory_item`, `phoenix_company_document`, `project`, `project_decision`,
  `project_handoff` — defined in base files, `OVERWRITE`n with owner-scoped
  grants in 0099_server_permissions.surql:4-12.
- 15 `phoenix_project*` tables — defined in 0001/0015, `OVERWRITE`n with
  grants in **staged** 0026_project_unification.surql:28-58.
- Fields: `memory_item.state` defined twice in 0001_base.surql:166 and
  `OVERWRITE`n widened at :331; index `session_peer_name` created :33 and
  `OVERWRITE`n owner-scoped :57 (same file).
- `usage_record.cost_micros`: 0004_core.surql:1124 → made optional by applied
  0100_usage_cost_micros_optional.surql:12 (the correct append-only pattern).
- `audit_source_cursor.key/seq`: 0024_durability.surql:33-34 → redefined in
  **staged** 0027_audit_unification.surql:14-15.

⚠ **Migration-required flags (summary):**

| Change | Vehicle |
|---|---|
| Apply project unification (S-11), audit unification (S-17), proactive cursors, canonical-DTO index | Already-authored staged files 0026–0029 via `PHOENIX_STORAGE_CONSOLIDATION=1` + attestation (migrations.rs:46-68,120-135; boot policy connection/mod.rs:634-660). **Do not edit** 0001/0004/0015/0024 |
| Fold boot repairs into the ledger (S-20: `memory_fact` SCHEMAFULL, `memory_item` defaults) | **New append-only migration** (>101), one-shot + attested like 0026. Do not edit 0001/0002 |
| New tables for live stubs (S-06: harness, tool permissions, task comments/attachments, project instructions, …) | **New append-only migration(s)** following the 0023_facade_operations.surql precedent (:1-2). Verify per-domain whether an existing table (e.g. `execution_delivery`, 0019:83) suffices first |
| Dropping legacy `project*` tables after unification (S-11) | Further append-only migration after backfill verification (phase-6 note, migrations.rs:62) |
| Any “cleanup” of repeated OVERWRITE defines in 0099/0026/0001 | **Forbidden without a new migration** — applied files are checksum-pinned (migrations.rs:29-44 re-baseline rules; verify at connection/mod.rs:654-660) |

## 7. Record-type census (29 duplicate names)

True same-table pairs are S-13. The remaining duplicate *names* are
different-table collisions (S-23) or micro projections (S-24). Full pair list
from the struct census (name → definitions):

- **True (same table):** `SwarmRecord` (core.rs:326, swarm_repository.rs:17),
  `ProjectRecord` (core.rs:402, project_repository.rs:11), `DependencyEdge`
  (proactive_repository.rs:305, task_repository.rs:44), `LexicalCandidate`
  (memory_substrate.rs:3162, recall.rs:246), `AuditCursor` (core.rs:561,
  audit_repository.rs:38), `ExistsRecord` (agent_message_repository.rs:33,
  swarm_repository.rs:63), `MemoryRecord` (memory_substrate.rs:62,
  memory.rs:16 — overlapping, see S-15), `BackupManifest`
  (backup.rs:21-persistence, backup/mod.rs:63-backup — S-14).
- **False positive (different tables):** `MessageRecord` ×3, `AuditRecord` ×2,
  `BeliefRecord` ×2, `CapabilityRecordRow` ×2, `UsageRecord` ×2,
  `CheckpointStore` ×2, `CheckpointRow` ×2 (persistence checkpoint.rs:67 vs
  connection/mod.rs:267), `SessionSnapshot` ×2, `RecallQuery` ×3
  (substrate:584 / recall.rs:35 / memory.rs:450 — transitional DTO layer,
  S-15), `RecallHit` ×2 (substrate:660 / recall.rs:78), `VectorCandidate` ×3
  (substrate:3170 / recall.rs:252 / records memory_records.rs:104),
  `IdRow` ×2, `RecordIdRow` ×2, `Receipt` ×3, `Envelope` ×2, `Cursor` ×2
  (both inside audit_repository.rs:314,382 — S-17).
- **Micro projections:** `Count` ×5, `CountRecord` ×5, `CountRow` ×6,
  `StoredDetail` ×2 (both audit_repository.rs:557,594) — S-24.

Note on `TaskRecord` (register DUP-26): exactly **one** definition inside
storage (`phoenix-storage-core-repos/src/repositories/core.rs:176`); the
workspace's other `TaskRecord` (`phoenix-durable-core/src/task.rs:26`) is a
durable-execution checkpoint type with disjoint fields and no shared table.
The real task-type duplication is `TaskRecord` ↔ `TaskRow` (S-10).

## 8. What not to do

- Do not edit any applied file in `config/migrations/` (0001–0024, 0099, 0100,
  0101): boot fails closed on checksum drift (connection/mod.rs:654-660);
  the only sanctioned rewrite path is the audited re-baseline
  (migrations.rs:29-44,102-105).
- Do not “fix” S-18 by deleting `OVERWRITE` tables in 0099/0026 or the inline
  `SCHEMA_VERSION_DDL` — both are load-bearing.
- Do not delete dead stubs (S-07) or the inherent facade surface (S-02) in bulk
  without first deciding the 31 live ones (S-06) and checking pub-API impact;
  in-repo dead ≠ externally dead (`Store` is a public type).
- Do not introduce any embedded/in-process database engine to make tests pass
  while removing `Memory`/`Local` endpoints (S-21); tests needing a store use
  an isolated namespace/database on the external SurrealDB service.
- Do not consolidate the S-23/S-24 name collisions/micro-projections — they are
  not duplication; churn there buys nothing and risks decode breakage.
