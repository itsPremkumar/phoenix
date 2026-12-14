# Phoenix development progress

Living record. Updated 2026-12-13 at `main` `7127c1bb`.
Authorities: [PHOENIX_PRODUCTION_MASTER_PLAN.md](PHOENIX_PRODUCTION_MASTER_PLAN.md) (roadmap),
[PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md](PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md) (architecture),
[AGENTS.md](AGENTS.md) (policy), [docs/STATUS.md](docs/STATUS.md) (generated inventory).

## Phase progress (evidence-based)

| Phase | Status | Evidence |
|---|---|---|
| 0. Reproducible baseline and P0 containment | IN PROGRESS | Inventory regenerated at `3268f55b` (34 capabilities x 4 profiles, 1592 routes); F18 fixed (22 browser tests discovered); F06 README pin corrected; storage/live fixes merged (`7127c1bb`); F14/F03/F12/F13/F15 containment lanes in flight; runtime smoke receipts NOT yet captured |
| 1. Shared agent and permission foundations | NOT STARTED | F01 runner-parity inventory prepared (20 sites, 12 bug candidates) |
| 2. Workspace and collaboration | NOT STARTED | - |
| 3. Durable automation and multi-agent | NOT STARTED | F02 plan-pinning traced, brief staged |
| 4. Memory and proactive assistance | NOT STARTED | - |
| 5. Evaluated self-improvement | NOT STARTED | - |
| 6. Feature closure and release | NOT STARTED | - |

## Distinction between implemented and verified

Never collapse these levels: code implemented -> compiled -> unit tested -> integration tested ->
real-provider tested -> production-artifact tested -> independently verified.
See [PHOENIX_LIVE_TEST_RESULTS.md](PHOENIX_LIVE_TEST_RESULTS.md) for what actually ran.

## Current workstream

- Parallel subagent lanes executing Phase 0 containment slices (see [PHOENIX_AGENT_HANDOFF.md](PHOENIX_AGENT_HANDOFF.md)).
- External SurrealDB 4.1.0 runs locally at `ws://127.0.0.1:8000`; the Phoenix gateway is not yet launched (binary under rebuild in the shared target dir).
- Defects and findings: [PHOENIX_BUG_TRACKER.md](PHOENIX_BUG_TRACKER.md).
- Release gates: [PHOENIX_RELEASE_READINESS.md](PHOENIX_RELEASE_READINESS.md).
