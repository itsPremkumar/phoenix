# Runtime production hardening — active work

**Date:** 2026-11-01

**Status:** implementation and isolated verification in progress. Not a release certification.

This continues the approved [plugin-first execution plan](PLUGIN_FIRST_PRODUCTION_PLAN.md)
beyond the [verified baseline](PRODUCTION_BASELINE.md). Existing databases, backups,
and the live backend are not test fixtures.

## Current runtime blockers being addressed

- `SurrealTaskRepository::task_dispatch_blockers` previously returned an empty
  list after finding the task. Executors therefore lost their post-claim bot/swarm
  eligibility check.
- The native task repository inherited a goal-budget method returning `None`,
  preventing the real agent worker from restoring its shared goal budget observer.
- Claim admission counted swarm concurrency but did not reject planning/paused
  swarms, missing memberships, or exhausted persisted execution budgets.
- The swarm creation path used an invalid SurrealDB 3.3.5 relation expression.
  This was found by a real datastore test, not a source-only route pin.

## Shared dispatch/budget implementation

`crates/platform/storage/phoenix-storage-surrealdb/src/repositories/task_dispatch.rs` is the shared
storage-owned query/check implementation. Claim admission evaluates it within the
claim transaction; task-repository diagnostics and persisted goal-budget reads use
the same definitions. The orchestrator checks both assigned and unassigned work
before specialization rather than exempting unassigned tasks from the stop gate.

The checks cover the fleet stop, cancellation, active goal, prerequisite states,
conditional routes, bot lifecycle/pause/capacity, exact swarm ownership/membership,
swarm lifecycle/capacity, and persisted budget dimensions. Stored malformed budget
fields are errors, not silently unlimited configurations. Profile/swarm records
read during admission are write-fenced before commit.

Accounting walks unique canonical run trees with a 10,000-run bound, verifies owner
boundaries and ancestry, and keeps tool-request accounting over the unique tree.
Provider settlement already rolls child token/cost/step usage into ancestors, so
aggregate roots are charged once instead of summing the same child consumption twice.
The first attempted task is not refused merely because its own claim charged the
swarm's distinct-task budget or occupies its capacity.

`tests/task_dispatch.rs` uses only fresh in-memory SurrealDB fixtures. Its seven
tests pass, as do the seven retained execution-parity tests, after fixing the real
swarm-creation transaction and the accounting aggregation. These checks do not
establish full operation parity or every concurrency/recovery case.

## Defects found by the actual browser run

The initial isolated browser run created a real persisted thread but chat admission
failed with `unknown configured model default`. The composer's nested `default`
control was being forwarded as a real model ID instead of selecting the configured
default. The relay now omits that sentinel; explicit top-level model overrides still
reach authoritative backend validation.

The browser also sent history/goal requests for draft-only `local-*` IDs before
server admission completed. Draft hydration now uses local data only and cannot
ask the runtime for history, goals, or usage until it has a server identity.

Voice attempted the operator's hardcoded port 8181 despite the isolated API URL.
That is being replaced with an authenticated HTTP session request through the relay.
The browser receives the selected runtime's WebSocket URL and a short-lived,
one-use, Origin-bound ticket—not the operator's machine credential. The host consumes
the ticket only for the voice upgrade and retains its normal permission/Origin gates.
Ticket replay, expiry, duplicate query tokens, and capacity are tested; the new API
and browser flow are being verified. A failed ticket request never falls back to a
different listener, and closing the session aborts pending authorization.
Reset also aborts a pending authorization request; stale socket events cannot
close a replacement connection. Issued URL validation rejects embedded credentials,
duplicate/malformed tickets, and an insecure WebSocket downgrade from an HTTPS UI.
Authorization/handshake failures now release microphone capture, queued audio,
and socket handles directly instead of depending on an `onclose` callback that
may never run. The expanded voice suite passes 36 tests.

A subsequent contract review found that native thread usage returns `tokens_in`
and `tokens_out`, while the UI expected `total_input_tokens` and
`total_output_tokens`. The compatibility mapping now lives in the relay's
`transform.ts`/`rules.ts`, and the client refuses missing or malformed token
measurements rather than displaying fabricated zeros. No context percentage is
invented when the runtime does not measure one.

An explicit `PHOENIX_FRONTEND_VERIFY_DIST=.next/verify-<id>` isolates verification
build/start artifacts from `.next` and `.next/dev`. Traversal, absolute paths, and
overriding the production directory are refused. Production output remains `.next`
unless this controlled verification override is explicitly selected.

## Isolated frontend/runtime verification

The operator's running `target/debug/phoenix.exe` is locked on Windows. The optional
`verification-runtime` build feature exposes the **same entry point**, under the
separate `phoenix-verification` filename; it is not an alternate agent implementation
or a default production binary.

```powershell
$env:CARGO_BUILD_JOBS = '1'
cargo build -p phoenix-cli --bin phoenix-verification --features verification-runtime --locked -j 1

# Build/start must use the same dedicated artifact. Do not address the live
# backend during compilation; the controller selects the runtime URL at startup.
$env:PHOENIX_LOW_MEMORY = '1'
$env:NEXT_PUBLIC_GATEWAY_URL = '/api'
$env:PHOENIX_API_URL = 'http://127.0.0.1:1'
$env:PHOENIX_FRONTEND_VERIFY_DIST = '.next/verify-' + [guid]::NewGuid().ToString()
node scripts/isolated-runtime.mjs --prepare-frontend
pnpm --dir apps/frontend build

# From the repository root, or use the E2E script below:
node scripts/isolated-runtime.mjs

# Or run the independently owned scripted-provider browser scenarios:
pnpm --dir apps/frontend test:e2e
```

The fixture controller is being validated. It creates a uniquely named directory
under the approved temporary report parent, a separate persistent SurrealKV path,
loopback-only API/frontend listeners, an empty plugin/home/configuration scope,
and a deterministic local OpenAI-compatible model fixture. It never selects the
operator's datastore or globally searches for a process to stop.
It requires an existing dedicated verification `BUILD_ID`, strips inherited
Phoenix configuration/credential/proxy aliases, and records the actual frontend
artifact, process IDs, and backend generation. Controller restart/stop operations
require its separate local credential and target only its retained child handles.
Fixture data and previous receipts are retained after cleanup.
Verification TypeScript configuration lives in
`.next/verification-config/verify-<id>.json` and extends the unchanged source
`tsconfig.json`. Preparation refuses to overwrite an edited managed configuration.
The dedicated typecheck passes without changing the source configuration.

The test credentials in `fixture.json` protect only this disposable fixture; keep
the file local and do not publish credentials. The model is deliberately scripted,
not evidence of a real external provider's quality or availability. The intended
next checks exercise the actual browser/relay/API/runtime/persistence chain and
restart persistence against this isolated process. Readiness or a scripted answer
alone will not be used to claim that all features are production-ready.

The committed `apps/frontend/playwright.config.mjs` and three initial
`tests/e2e/runtime.spec.mjs` scenarios are discoverable through `pnpm test:e2e`.
Their global setup creates a fresh owned fixture rather than trusting an arbitrary
base URL or a globally running backend. They cover default chat, measured usage,
history in a new browser context, selected-backend ticket transport, missing speech
engine reporting, unauthorized issuance/replay, and owned-backend restart persistence.
Discovery has passed; execution is still pending the fresh build/security batch.
Windows uses the installed Chrome with a new profile; other supported environments
must install Playwright Chromium explicitly. Reports are uniquely named under the
approved temporary parent; traces containing auth tickets are not recorded.

### Current verification state

- Seven dispatch tests and seven execution-parity tests passed against real,
  isolated SurrealDB.
- The original two ticket-store tests and verification binary rebuild passed.
  Eight expanded address/authentication/RBAC/real-upgrade tests are now being run.
- Frontend rerun passed 3,285 tests with no failures/skips and typechecking before
  the additional usage mapping. The focused usage/relay rerun passes 54 tests.
- The next full frontend run passed 3,288 tests and the dedicated production
  build. Four of eight expanded API tests then failed because their copied
  legacy fixtures used the deliberately disabled `Store::new` constructor.
  These fixtures now open real `SurrealRepositories` and inject native identity,
  ownership, and health adapters; no production constructor/fallback was restored.
- The full updated frontend suite, dedicated production build, expanded API
  security tests, and final verification binary are running sequentially with a
  before/after source fingerprint and binary/build artifact receipt.
- The capture-cleanup finding was fixed while the first batch was running, and
  the native-fixture failure prevented its final receipt. A refreshed, independently
  configured frontend artifact and stable-input pass are now being built before
  browser execution or committing a tested candidate.
- Browser E2E and whole-current API/storage/orchestrator regression gates remain
  pending. These results are not a full supported-workspace or release pass.

## Remaining release gates

- Complete required storage behavior parity and independent schema/store migration.
- Fully host-owned lazy plugin construction and real consumer bindings.
- Enforced API namespaces, ownership, and all protocol credential contracts.
- Full real-browser, tool/approval/cancellation, restart, and resource tests.
- Populated versioned upgrades, production-data backup/restore rehearsal, and an
  approved deployment/cutover decision.

### Concrete follow-on findings (not closed by this batch)

- The facade audit still finds **194 explicit unavailable method paths**; this
  dispatch patch closes inherited successful defaults, not those separate stubs.
- `PluginApiRoutes` currently validates namespace metadata but retains an opaque
  router. Contributions are merged after core auth because worker/protocol
  credentials differ. Required host-approved protocol guards and actual path
  confinement remain open; the ticket route introduced here is part of the core
  authenticated router, not that bypassable contribution path.
- `setup.rs`, `serve.rs`, and `router_with_extras` still construct some services
  manually or reconstruct defaults when an injected service is absent. Required
  readiness is not yet a proof of a fully lazy, host-selected composition.
- Admission retains the existing finite-goal serialization fence as well as the
  new shared eligibility check. Full concurrent quota reservation and terminal
  swarm/task cases still require additional behavioral evidence.
- The current browser fixture is scripted. It cannot establish external-provider
  operation, real speech engine installation, approval/tool effects, all owner
  boundaries, or live-data upgrade compatibility.
- Existing API/orchestrator tests also contain legacy file-constructor fixtures.
  Their migration and full behavioral rerun remain required; restoring a removed
  SQL/file fallback is not an acceptable way to make them pass.
