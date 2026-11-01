# Production foundation: browser and packaging

**2026-11-01 — in progress; Phoenix is not fully production-ready.**

This batch repairs the production delivery path and verifies the core browser
slice. It does not certify every feature, deploy, migrate user data, or replace
the remaining gates in `PLUGIN_FIRST_PRODUCTION_PLAN.md` and
`SURREALDB_PRODUCTION_READINESS.md`.

## Implemented delivery changes

- The PowerShell build uses the real frontend commands and the actual `phoenix`
  executable, frozen dependencies, a dedicated Vite artifact, and exclusive new
  package directories. Package-manager commands run inside `apps/frontend` so
  parent Yarn configuration cannot steer the build.
- Package manifests retain source/dirty-input provenance, platform/tool versions
  and streamed file checksums. Integrity checks exclude operator configuration,
  live state and workspace files. They never silently repair an installation.
- Both root Dockerfiles build the current workspace and Vite assets, include
  native TLS libraries, and run as a non-root user. The frontend-only Dockerfile
  exports static assets instead of pretending a Next.js server still exists.
- Container context excludes nested build outputs, credentials, local state and
  retained databases/backups. Native Linux Compose preserves loopback through
  host networking; it is not a certified Docker Desktop or public-network profile.
- A conservative local deployment example enables account authentication,
  disables public registration and shell, and starts with read-only workspace
  policy. Credentials are environment references, never browser build settings.
- Windows/Linux CI definitions cover workspace, frontend, isolated browser and
  packaging checks, followed by release packaging and a container build. These
  definitions have not been executed on hosted runners in this batch.
- Vite's actual HTML transform now consumes centralized UI branding. The stale
  test of the deleted Next layout was replaced with transform and wiring tests,
  including metadata escaping; it was not skipped.

## Combined browser/runtime slice

The combined checkout includes the session gate, scoped local history, corrected
same-origin compatibility transport, fixed asset fallback, Origin protections,
and the shared HTTP transport. Existing concurrent/user changes were preserved.

The browser fixture uses a dedicated verification executable, a fresh persistent
SurrealDB directory, fresh ports and a scripted provider. It does not use the
operator datastore or stop the operator process.

## Recorded verification

| Check | Observed result | Boundary |
|---|---|---|
| Frontend typecheck | Pass | Not a browser/runtime test |
| Complete frontend discovery | 3,078 passed, zero failures or skips | Includes nested/extra suites; not every feature's runtime acceptance |
| Verification tooling | 29 passed | Existing inventory/parser/runner checks |
| Packaging, build-contract and isolated-artifact/fixture tests | 19 passed | Static contract and disposable filesystem tests, not Docker deployment |
| Distributed profile regression | One Rust test passed | Real config deserialization with a synthetic credential; no operator environment or provider calls |
| Verification executable | Locked single-job build passed | Debug verification target, not a release build |
| Dedicated Vite build | Passed | Existing production `dist/` was not overwritten |
| Browser E2E | Five passed | Real browser → Rust → persistent SurrealDB with a scripted provider |
| Fixture cleanup | Controller reports `stopped` | Operator datastore was not used |
| Compose and PowerShell parsing | Pass | Does not prove container startup |
| Release package build | Verification ongoing | Do not count a package until build/manifest verification completes |
| Local Docker image verification | Blocked: Docker daemon unavailable | No image build/run result claimed |

The five browser cases cover authenticated chat and authoritative accounting,
fresh-browser/reload history, one-use voice tickets with honest engine
unavailability, backend crash/restart persistence, static/API route behavior,
concurrent connections, and sign-out/account switching with archive isolation.
They do **not** establish functioning STT/TTS, live-provider compatibility,
tool/approval/task execution, full tenant isolation, or complete feature parity.

The frontend/browser snapshot was based on commit
`83503a3f348c4c4bfbd30f66aac8495f91c7a19b` plus dirty working-tree inputs, with
fingerprint `e5587183dd8677992ef4a8d718017cb02984d1fa71cce4aa20c7007f72d6c2d1`.
Later packaging-only repairs require their own final build evidence; this is not
a claim that the original commit or every later input was tested unchanged.
The frontend receipt is
`phoenix-verification-2026-11-01T06-07-41-487Z-77d9515c-e6ce-4f49-acdf-3ce1450b2a7d`
under `%LOCALAPPDATA%\Temp\opencode`. Local fixture receipts contain ephemeral
credentials and must not be published.

## Required next gates

1. Complete the real tool → approval → execution → evidence → cancellation and
   restart golden flow, not just a model text reply.
2. Close required persistence gaps: the current source audit still reports 194
   unavailable operation paths, 77 with candidate callers, and the missing native
   `cognitive_overview` contract. Counts are not distinct feature counts or proof
   of runtime reachability.
3. Verify live providers with explicit bounded credentials/budgets.
4. Run the final declared workspace and intended non-workspace package matrix.
5. Rehearse populated schema upgrades, interruption, backup/restore and rollback
   before any approved live cutover.
6. Complete namespace/authorization/resource-limit security review and load/soak
   tests on the supported deployment targets.
7. Validate Windows desktop lifecycle/install/signing/update and actual container
   startup separately; a Tauri scaffold or Dockerfile is not delivery evidence.

No live datastore or backup was deleted, imported, upgraded or restored. No
global Phoenix process was stopped, no changes were pushed, and nothing was
deployed by this batch.
