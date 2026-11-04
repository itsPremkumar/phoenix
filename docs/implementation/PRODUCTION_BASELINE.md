# Production baseline and recovery verification

**Status:** first baseline/recovery-foundation batch verified; full production migration remains in progress.

This implements the inventory/verification foundation and isolated recovery fixtures
from Steps 1–2 of [the approved execution plan](PLUGIN_FIRST_PRODUCTION_PLAN.md).
It does not switch the agent driver, migrate live data, deploy, or certify every
merged package as a working plugin.

## Tools

### Read-only capability/source inventory

```powershell
node scripts/production-inventory.mjs --summary
node scripts/production-inventory.mjs
node scripts/production-inventory.mjs --markdown
```

The inventory uses locked Cargo metadata for workspace membership and additionally
discovers source packages outside the workspace. It records:

- Source-owner manifests and navigation/review classifications.
- Literal plugin-ID declarations, route/method candidates, and public interfaces.
- Rust test declaration candidates and their evidence locations.
- Every discovered frontend `.test.mjs` suite, including nested relay/extra tests
  omitted by the existing default test glob.
- The existing read-only storage-audit summary and unverified release gates.
- The Git revision/dirty paths and content fingerprints for verification inputs.

It does **not** construct factories, activate plugins, contact providers, query the
live API, open a datastore, or operate the browser. Candidates include test/reference
source; neither their count nor a matching name proves runtime wiring or parity.
Dynamic routes, generated contracts, feature selection, and service bindings need
separate verification. Oversized source and links not followed are reported rather
than silently represented as inspected.

Input hashing is streamed with a 64 KiB buffer, including large source/build inputs.
It includes build configuration, frontend lockfiles, and bundled prompt/asset inputs.
Unrelated source literals and environment values are not published in the inventory.

### Sequential verification runner

From the repository root:

```powershell
./scripts/verify-production.ps1 -List
./scripts/verify-production.ps1 -Scope inventory
./scripts/verify-production.ps1 -Scope recovery
./scripts/verify-production.ps1 -Scope core
./scripts/verify-production.ps1 -Scope frontend-unit

# Explicit later gate; potentially expensive:
./scripts/verify-production.ps1 -Scope workspace
```

The portable entrypoint is `node scripts/verify-production.mjs --scope <scope>`.

| Scope | Checks | Not established by this scope |
|---|---|---|
| `inventory` | Locked metadata/source inventory and verification/parser/architecture tool tests | Rust compilation, active capabilities, or live behavior |
| `recovery` | Tool tests plus the real, isolated `backup_restore` integration suite | Live-data cutover, remote restore, or full upgrade/restart recovery |
| `core` | SDK/host, configuration/composition, storage/recovery, three imported persistence helpers, and CLI compilation | Every imported package, live provider operation, or browser E2E |
| `frontend-unit` | Explicit batches of all discovered `.test.mjs` suites, including nested/extra suites | Typecheck, production build, running frontend, or browser E2E |
| `workspace` | Tool tests, complete declared-workspace check and tests | Excluded packages or the remaining runtime/deployment gates |

Each command runs sequentially. Cargo jobs, Rust test threads, and Node test
concurrency are fixed to one. Per-command timeouts are bounded; cancellation/timeout
cleanup targets only the process started by this runner, never a globally selected
`phoenix` process. An exited child PID is not reused as a kill target; a parent-only
fallback cannot claim that descendant cleanup succeeded. A missing executable,
nonzero exit, unknown test-result format,
failed log write, interruption, or changed verification inputs cannot earn a scope
pass. Skipped tests remain separately counted rather than becoming passes.

On Windows, reports default to `%LOCALAPPDATA%\Temp\opencode\phoenix-verification-...`.
`-OutputRoot` can select another report parent. Every run gets a new directory:

```text
inventory.json          source/capability evidence before checks
inventory.md            readable ownership/route/contract/test matrix
inventory.after.json    evidence after checks
verification.json       per-command results, timing, logs, and scope summary
*.stdout.log            separate local command output
*.stderr.log            separate local diagnostics
tmp/                    disposable test fixtures
isolated-home/          test-only Phoenix home
```

Reports retain the revision, Node/Cargo/Rust versions, platform, architecture, and
content fingerprint of the tested inputs. They
record dirty paths instead of falsely describing uncommitted code as the clean
commit. Local logs are diagnostic artifacts, not automatically uploaded or checked
into Git; review/redact them before sharing.

**A zero exit means only that the selected scope passed.** The summary always keeps
`production_ready: false` until the other release gates have implementations and
evidence. `-RequireReleaseReady` therefore fails closed with the current foundation.
The runner does not start/stop servers, execute a live model request, run an importer,
delete old backups, or build over the production frontend artifact.

## Isolated recovery fixtures

`crates/platform/storage/phoenix-storage-surrealdb/tests/backup_restore.rs` uses uniquely named,
disposable directories and the real embedded SurrealKV engine. There are no operator
paths, provider credentials, or external requests in the fixtures.

The suite checks:

1. A real export restored into a fresh persistent target preserves every table's
   ordered records and canonical digest, schema definitions, representative indexes,
   Unicode transcript bytes, parent-child run links, usage, and owner fences.
2. The restored event cursor advances independently without changing the source.
3. An edited export is refused before the destination is created; the original
   verified backup remains intact.
4. A valid backup cannot overwrite its source or an existing empty target.
5. A correctly checksummed but invalid dump fails import, leaves an isolated
   destination, and cannot reuse that destination on a second attempt.

All four integration tests pass. This successful fixture rehearsal is not a tested
restore of the user's actual data, a remote restore, or full schema-migration and
production-restart certification.

## Recorded starting evidence

The first generated inventory covers 138 workspace packages plus five outside the
workspace (`extract_cfg_tests`, `phoenix-brain-agent`, `phoenix-memory-system`,
`phoenix-proactive`, and the isolated `phoenix-legacy-import`). It inspected 2,508
Rust files and found 32 literal plugin declarations, 1,278 literal route candidates,
280 public interface candidates, and 197 frontend test files. These are source
candidates, including tests/reference material, not active features or passing tests.
No source path was skipped by that scan.

Three frontend suites are outside the current default glob:
`src/lib/phoenix/phoenix.test.mjs`, `tests/branding.test.mjs`, and
`tests/reasoning-effort.test.mjs`. The inventory observed no root CI workflow directory
and no committed Playwright configuration. The runner includes those three suites
when `frontend-unit` is selected; it does not pretend browser E2E already exists.

| Check | Observed result | Boundary |
|---|---|---|
| Post-merge CLI check | Passed | Compilation, not deployment |
| Browser library tests | 16 passed; 3 live/download tests ignored | No real-browser/live-internet verification |
| Swarms library tests | 63 passed | Not every shared-database/API mounting path |
| Storage tests before the new recovery suite | 43 passed: 29 library, 7 execution parity, 4 MCP contract, 3 facade | Not complete operation parity or restore rehearsal |
| Imported persistence-helper tests | Initial compile failure fixed by declaring the missing `pretty_assertions` dev dependency; helpers pass in the core run | Test-only manifest/lockfile repair, not a persistence rewrite |
| Inventory/runner/parser/architecture tests | 29 passed | Includes failure, missing-executable, timeout, exited-PID refusal, unconfirmed cleanup, unknown-output, and expanded fingerprint checks |
| First isolated recovery attempt | Three passed; one fixture assertion failed | Schema/data digests, owner fences, and usage comparisons passed; the fixture incorrectly assumed only one event, omitting transition-generated events |
| Corrected isolated recovery suite | Four passed; no failures or skips | Preserves the actual event cursor; source data remains unchanged |
| Core contracts and helpers | 291 Rust tests passed; no failures or skips; CLI check passed | Selected SDK/host, config/composition, storage/recovery, and three helper packages; not the full workspace |
| Final core verification | 291 Rust tests and 29 tooling checks passed; CLI check passed | Strengthened process/provenance guards; unchanged tested inputs |
| Full frontend unit discovery | 3,270 passed; zero failures; four skipped across 197 suite files | Includes nested/extra suites; no typecheck/build/browser E2E certification |

The successful recovery/core runs retained unchanged source fingerprints. Their
local verification receipts are `phoenix-verification-2026-10-31T17-20-47-049Z-2cc72b9a-abf4-4892-b919-ba2f06cbc8c7`
and `phoenix-verification-2026-10-31T17-22-18-566Z-b8ebabc6-9cb7-49f4-aee7-430ccbd8f7d5`
under the default report parent. Both explicitly report `production_ready: false`.
Final core and frontend receipts are `phoenix-verification-2026-10-31T17-40-37-929Z-8757bdb5-d266-40e7-9e80-468850c11386`
and `phoenix-verification-2026-10-31T17-44-00-545Z-fae59f5f-7546-4d67-be79-a452532c0748`.
They recorded Windows x64, Node `v24.21.0`, Cargo/Rust `1.99.1`, unchanged inputs,
and matching input fingerprint `b33b29b03506448b5de9679e9dae46ffe7e3e21519431d0bf22b5d42aabdf43d`.
These receipts bind the dirty working-tree content at baseline commit `f753f33`;
they do not falsely represent it as the clean original commit.

At the first-batch checkpoint, four frontend checks pinned benchmark, workshop,
policy, and evolution routes against absent relative paths to legacy Python router
files. They were missing coverage, not four additional passes or release evidence;
their current replacements are described below.

### Follow-up baseline repairs

- The isolated importer now resolves the existing embedding decoder through
  `phoenix_storage_surrealdb::records::memory_records`. Its locked, single-job
  manifest check passes. SQLite remains only in this separate conversion tool;
  no import was run and this check does not verify conversion/recovery parity.
- The four skipped pins were replaced with checks of literal path/method
  registrations in the active Rust router functions and their composition into
  the main/parity routers. Missing files, wrong methods, commented registrations,
  and detached router contributions fail rather than skip.
- The focused helper/client run passes 46 tests with no skips. Existing client
  paths, payloads, errors, and response mappings are unchanged.
- These are **source-contract pins**, not proof that a live handler authenticates
  correctly, persists in SurrealDB, or satisfies the frontend response contract.
  API behavioral tests and browser E2E remain required.
- The full follow-up frontend run passes **3,278 tests in 198 suites, with zero
  failures or skips**, plus 29 verification-tool checks. `pnpm typecheck` passes.
  This is not a new production build or browser/live-backend certification.
- Receipt `phoenix-verification-2026-10-31T18-01-27-204Z-2036bddb-4721-4790-8d90-3a31ec84e795`
  binds the unchanged follow-up working-tree inputs at base commit `1866d85`, with
  fingerprint `ba8ed8e63b7cd6212e2183f3ff0ab4bd0f133b4c37ef67eceb3b5eb4ceb75484`.
  It still reports `production_ready: false`.

The post-merge results were produced before the new recovery suite was discovered
by Cargo; they must not be counted as a pass for that new suite.

## Known blockers and unsafe legacy checks

- 194 explicit facade method paths remain unavailable; source candidates are not
  a substitute for reference-based behavioral parity tests.
- Independent feature schema/store ownership and complete versioned migrations
  remain outside the approved central architecture.
- The isolated importer compiles after its namespace repair, but conversion,
  resumability, and populated-data verification remain separate gates. No
  conversion has been run against user data.
- Full package/consumer classification, lazy composition, API namespace/access
  enforcement, frontend runtime/E2E, and operational release gates remain open.
- The actual production datastore still needs a fresh verified backup and an
  approved maintenance/recovery rehearsal before a live upgrade. Disposable test
  restores do not satisfy that production-data gate.
- **Do not use `scripts/smoke-service.ps1` on a machine with a live Phoenix process
  before it is repaired.** Its inspected source still constructs an obsolete
  SQLite-style fixture and selects the first global `phoenix` process for a forced
  stop. The new runner deliberately does not invoke that script. The future service
  rehearsal must address only the child identified by its own isolated supervisor.

Live upgrade/restore still requires a fresh verified backup, an isolated populated
rehearsal, an explicit maintenance/cutover decision, and retained rollback artifacts.
