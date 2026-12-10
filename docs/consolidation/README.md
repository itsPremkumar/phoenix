# Consolidation document index

Last updated: 2026-12-07

This index maps the consolidation registers, audits, plans and reports so a reader
can tell which document is authoritative and which is kept only as history. It
covers `docs/consolidation/` (top level and `audits/`) and the recent
`docs/superpowers/plans/` + `docs/superpowers/specs/` documents. The older
2026-11-29/30 plans in `docs/superpowers/plans/` are outside this index.

## Status vocabulary

| Status | Meaning |
|---|---|
| **authoritative** | Current source of truth for its subject; use this one. |
| **adopted** | Approved plan/program of record; execute from it. |
| **superseded** | Kept for detail and history; a newer document replaces it. Do not treat it as current status. |
| **historical** | Snapshot or evidence only; not current status. |
| **generated** | Machine output; do not hand-edit. |
| **pending** | Needs an operator decision or action. |

---

## 1. Registers and live evidence

| Document | Purpose | Status |
|---|---|---|
| [`DUPLICATION-REGISTER.md`](DUPLICATION-REGISTER.md) | Single register of duplicate implementations, data, surfaces and stale copies (DUP-01…), each with canonical target and gate. | **authoritative** (living, updated 2026-12-07) |
| [`BUG-HUNT-2026-12-06-UI.md`](BUG-HUNT-2026-12-06-UI.md) | Living UI/UX/data-reaching bug-hunt ledger; 45 landings recorded, 8 open ladder items as of 2026-12-08. | **authoritative** (living, in progress) |
| [`LIVE-FEATURE-MATRIX.md`](LIVE-FEATURE-MATRIX.md) | Phase 0 probe evidence against the live service (works/broken/not probed), with command and response digests. | **authoritative** snapshot (2026-12-06) |

## 2. Audits (`docs/consolidation/audits/`)

| Document | Purpose | Status |
|---|---|---|
| [`audits/code-optimization-2026-12-06.md`](audits/code-optimization-2026-12-06.md) | Backend Rust code-level performance audit over ~2,300 files; read-only, no cargo run. | **authoritative** evidence (feeds the optimization plan) |
| [`audits/cleanup-separation-2026-12-06.md`](audits/cleanup-separation-2026-12-06.md) | Cleanup and dev/production separation findings (what ships vs what is workspace-only). | **authoritative** |
| [`audits/production-readiness-2026-12-06.md`](audits/production-readiness-2026-12-06.md) | Latest production-readiness audit: config, host, gates and remaining gaps. | **authoritative** |
| [`audits/production-readiness-audit.md`](audits/production-readiness-audit.md) | Earlier 2026-12-05 production-readiness gap audit. | **superseded** by the 2026-12-06 audit |
| [`audits/runtime-config-data-layer.md`](audits/runtime-config-data-layer.md) | Data/asset layer audit for runtime configuration (`config/`, `seed/`, migrations, embedded assets); cited as **Data**. | **authoritative** input to the runtime-config program |
| [`audits/config-read-inventory.md`](audits/config-read-inventory.md) | Inventory of 171 configuration read mechanisms (boot-time / per-request / watched); cited as **Inv**. | **authoritative** input |
| [`audits/crud-coverage-2026-12-06.md`](audits/crud-coverage-2026-12-06.md) | CRUD coverage audit for the 16 main entities against storage and API surfaces. | **authoritative** |
| [`audits/surrealdb-index-audit.md`](audits/surrealdb-index-audit.md) | Live SurrealDB index audit using `INFO`, counts and `EXPLAIN` on representative query shapes; read-only. | **authoritative** |
| [`audits/surrealdb-query-patterns.md`](audits/surrealdb-query-patterns.md) | Query pattern review: unbounded `SELECT`s, N+1 loops, missing pagination, index mismatches. | **authoritative** |
| [`../../qa/endpoint-manifest.json`](../../qa/endpoint-manifest.json) | Endpoint-manifest status: generated route inventory (1,578 endpoints; regenerated 2026-12-07); tracked as DUP-31 and rolled up in [`../STATUS.md`](../STATUS.md). | **generated** |
| [`audits/unsafe-boundary-register.md`](audits/unsafe-boundary-register.md) | Register of `unsafe` boundaries and lint suppressions against the AGENTS.md ratchet baseline (137 unsafe / 1,177 allow+expect). | **authoritative** (living register) |
| [`audits/pa10-feature-gating-inventory.md`](audits/pa10-feature-gating-inventory.md) | Inventory of `code-mode` / `computer` / `multimodal` gating in `phoenix-cli`, `phoenix-host-composition` and `phoenix-tools`. | **authoritative** |
| [`audits/duplication-reaudit-2026-12-06.md`](audits/duplication-reaudit-2026-12-06.md) | Duplication re-audit after the 2026-12-06 consolidation; latest duplication evidence. | **authoritative** |
| [`audits/frontend-duplication.md`](audits/frontend-duplication.md) | 2026-12-05 frontend duplication audit (exact duplicates, shingles, endpoint literals). | **superseded** by the re-audit |
| [`audits/storage-duplication.md`](audits/storage-duplication.md) | 2026-12-05 storage/repository duplication audit across 21 storage crates. | **historical** baseline (current status in the register) |
| [`audits/api-plugins-duplication.md`](audits/api-plugins-duplication.md) | 2026-12-05 API routes and plugins duplication audit; includes the endpoint-manifest staleness finding (F17). | **historical** baseline |
| [`audits/build-config-duplication.md`](audits/build-config-duplication.md) | 2026-12-05 build/config/scripts/deployment duplication audit. | **historical** baseline |
| [`audits/docs-accuracy-audit.md`](audits/docs-accuracy-audit.md) | 2026-12-05 documentation accuracy audit; several findings addressed by the 2026-12-07 STATUS regeneration. | **historical** |
| [`audits/hardcoding-audit.md`](audits/hardcoding-audit.md) | 2026-12-05 hardcoding audit across Rust, TypeScript, PowerShell, deploy and config templates. | **historical** baseline |
| [`audits/surrealql-validation-2026-12-06.md`](audits/surrealql-validation-2026-12-06.md) | Offline validation of every checked-in `.surql` file with the pinned SurrealDB 4.0.1 CLI. | **authoritative** |

## 3. Plans and specifications (`docs/superpowers/plans/`, `docs/superpowers/specs/`)

### Runtime configuration program (current)

| Document | Purpose | Status |
|---|---|---|
| [`../superpowers/plans/2026-12-06-runtime-configuration-plan.md`](../superpowers/plans/2026-12-06-runtime-configuration-plan.md) | Parent plan: add models, rotate keys, change selections or enable plugins without recompiling. | **authoritative** behaviour input (cited as **Plan**) |
| [`../superpowers/specs/2026-12-06-runtime-configuration-spec.md`](../superpowers/specs/2026-12-06-runtime-configuration-spec.md) | Executable contract for every runtime-configurable item (`RC-*`). | **authoritative** contract (cited as **Spec**) |
| [`../superpowers/specs/2026-12-06-runtime-config-integration-architecture.md`](../superpowers/specs/2026-12-06-runtime-config-integration-architecture.md) | Per-file integration map, gates G1–G10 and task seeds T0–T6. | **authoritative** architecture (cited as **Arch**) |
| [`../superpowers/plans/2026-12-06-runtime-config-master-execution.md`](../superpowers/plans/2026-12-06-runtime-config-master-execution.md) | Single execution plan with status ledger, file ownership, gates and RC tasks; consolidates the four documents above plus the audits. | **adopted** (current execution authority) |

### Adopted 2026-12-06 programs

| Document | Purpose | Status |
|---|---|---|
| [`../superpowers/plans/2026-12-06-compile-time-optimization.md`](../superpowers/plans/2026-12-06-compile-time-optimization.md) | Four workstreams to cut cold-build/rebuild time: ring-only TLS, opt-in sccache, feature gates, dev/test profile. | **adopted** (not applied yet) |
| [`../superpowers/plans/2026-12-06-full-project-optimization-plan.md`](../superpowers/plans/2026-12-06-full-project-optimization-plan.md) | Consolidated optimization program merging the Rust playbook with measured Phoenix evidence. | **adopted** |
| [`../superpowers/plans/2026-12-06-production-readiness-program.md`](../superpowers/plans/2026-12-06-production-readiness-program.md) | Program to reach production-ready with gates, no feature deletion. | **adopted** |
| [`../superpowers/plans/2026-12-06-dev-production-separation.md`](../superpowers/plans/2026-12-06-dev-production-separation.md) | One documented split between developer workspace and shipped product via profiles, features and packaging allowlist. | **adopted** |
| [`../superpowers/plans/2026-12-06-strict-toolchain-config.md`](../superpowers/plans/2026-12-06-strict-toolchain-config.md) | Adds strict toolchain config files without mass reformat; channel stays pinned at 1.99.1. | **adopted** |
| [`../superpowers/plans/2026-12-06-agent-feature-roadmap.md`](../superpowers/plans/2026-12-06-agent-feature-roadmap.md) | Five-wave roadmap closing gaps between the Phoenix bot surface and the Hermes agent surface. | **adopted** roadmap |
| [`../superpowers/plans/2026-12-06-surrealdb-optimization-plan.md`](../superpowers/plans/2026-12-06-surrealdb-optimization-plan.md) | External SurrealDB server, Rust client and query/repository optimization. | **adopted** |

### Superseded 2026-12-05 plans

The 2026-12-05 series remains useful for task-level detail, but it is no longer
the active plan set; the 2026-12-06 programs above (the runtime-config master
execution for runtime configuration, the full-project optimization and
production-readiness programs for the rest) supersede it.

| Document | Purpose | Status |
|---|---|---|
| [`../superpowers/plans/2026-12-05-duplication-consolidation.md`](../superpowers/plans/2026-12-05-duplication-consolidation.md) | Strangle-fig consolidation of the four verified duplications with parity gates. | **superseded** |
| [`../superpowers/plans/2026-12-05-model-config-consolidation.md`](../superpowers/plans/2026-12-05-model-config-consolidation.md) | One authority per model fact so the Rust and JS validators cannot disagree. | **superseded** (continued by the runtime-config program) |
| [`../superpowers/plans/2026-12-05-observability-hardening.md`](../superpowers/plans/2026-12-05-observability-hardening.md) | Structured, correlated, redacted and bounded logging across subsystems. | **superseded** |
| [`../superpowers/plans/2026-12-05-pending-duplication-removal.md`](../superpowers/plans/2026-12-05-pending-duplication-removal.md) | Four-lane removal of the remaining confirmed duplications. | **superseded** |
| [`../superpowers/plans/2026-12-05-powershell-organization-plan.md`](../superpowers/plans/2026-12-05-powershell-organization-plan.md) | One `powershell/` root with reusable modules and forwarding shims. | **superseded** |
| [`../superpowers/plans/2026-12-05-remaining-consolidation.md`](../superpowers/plans/2026-12-05-remaining-consolidation.md) | Umbrella plan for all remaining 2026-12-05 consolidation work. | **superseded** |

## 4. Reports and generated status

| Document | Purpose | Status |
|---|---|---|
| [`BROWSER-FEATURE-SWEEP.md`](BROWSER-FEATURE-SWEEP.md) | Lane 1 live browser sweep of the registered views with console/network evidence; records the Workforce contract fix. | **authoritative** report (2026-12-06) |
| [`BROWSER-FEATURE-SWEEP-VIEWS.md`](BROWSER-FEATURE-SWEEP-VIEWS.md) | Lane 2 HTTP sweep of the other registered views (no browser tool in that session; its 34-view count is against the 43-id registry it records, so Lane 1 covered the remaining 9). | **authoritative** report (2026-12-06) |
| [`../../qa/`](../../qa/) | QA ledgers: `endpoint-manifest.json`, `plugin-reachability.json`, `plugin-format-ledger.json`, `mirror-manifest.json`, `delete-gate-check-all.json`, `baseline-get.json`, `status.json`, `config-schema.json`, `registration-waivers.json`, `delete-gate/`. | **generated** gate evidence |
| [`../STATUS.md`](../STATUS.md) | Generated roll-up of the machine reports (regenerated 2026-12-10); explicitly says **not production-ready**. | **generated** |

## 5. Supporting notes and historical records

| Document | Purpose | Status |
|---|---|---|
| [`SAFEST-FULL-CLEANUP-PLAN.md`](SAFEST-FULL-CLEANUP-PLAN.md) | 2026-12-05 safest full deduplication/cleanup execution plan (plugin-first, no feature deletion). | **superseded** by the 2026-12-06 plan set |
| [`bug-hunt-2026-12-05.md`](bug-hunt-2026-12-05.md) | 2026-12-05 read-only live-log bug hunt. | **historical** (superseded by the 2026-12-06 UI hunt) |
| [`model-config-baseline.md`](model-config-baseline.md) | Hashes, sizes and entry counts of model configuration at consolidation start. | **historical** baseline |
| [`legacy-model-loader-callers.md`](legacy-model-loader-callers.md) | Every legacy model-loader caller and what must happen before deletion. | **historical** evidence |
| [`provider-parity.md`](provider-parity.md) | Provider parity fixture inventory. | **historical** evidence |
| [`provider-shim-retirement.md`](provider-shim-retirement.md) | Old AI provider stack shim-retirement / deletion-readiness inventory. | **historical** evidence |
| [`scheduling-decision.md`](scheduling-decision.md) | Decision record: `phoenix_scheduler_cron::CronSchedule` is the only canonical cron engine. | **historical** decision record |
| [`operator-config-patch.md`](operator-config-patch.md) | Proposed operator-config cutover patch; not applied by tooling. | **pending** operator action |
| [`pricing-collision-proposal.md`](pricing-collision-proposal.md) | Proposed resolution of two case-insensitive price-key collisions. | **pending** operator sign-off |

---

## Reading order

1. [`DUPLICATION-REGISTER.md`](DUPLICATION-REGISTER.md) for current duplicate status.
2. [`audits/duplication-reaudit-2026-12-06.md`](audits/duplication-reaudit-2026-12-06.md) and [`audits/production-readiness-2026-12-06.md`](audits/production-readiness-2026-12-06.md) for the latest evidence.
3. [`../superpowers/plans/2026-12-06-runtime-config-master-execution.md`](../superpowers/plans/2026-12-06-runtime-config-master-execution.md), [`../superpowers/plans/2026-12-06-full-project-optimization-plan.md`](../superpowers/plans/2026-12-06-full-project-optimization-plan.md) and [`../superpowers/plans/2026-12-06-production-readiness-program.md`](../superpowers/plans/2026-12-06-production-readiness-program.md) for the active programs.
4. [`../STATUS.md`](../STATUS.md) for the generated machine roll-up (never as proof of production readiness).
