# Alpha architecture audit

## Evidence and boundaries

The reference is the local checkout `C:\Users\PREM KUMAR\Videos\alpha`. This audit combines its `AGENTS.md`, backend/frontend guidance, `docs/ARCHITECTURE.md`, implementation directories, route definitions and `docs/PRODUCTION_READINESS_INVENTORY.md`. The inventory itself warns against treating prose catalogs as executable capability.

## Deployed shape

The browser/Electron clients call a FastAPI Gateway. Nginx is the normal shared entry. The Gateway embeds the Python agent runtime and owns run lifecycle. SQLite/Postgres persistence, configuration, extension loading, tool and memory subsystems sit behind this Gateway. Optional provisioning is separate. IM channels and A2A converge on backend services. The Next.js client renders Gateway state and keeps a browser IndexedDB archive for recovery/history.

## Architectural strengths to preserve

- One run lifecycle owner and event-backed state transitions.
- A real Gateway/API contract shared by web and integrations.
- Local-first/self-hosted deployment and explicit configuration.
- Rich model abstraction, tool ecosystem, memory and extension points.
- Conservative user-visible claims: absence, failure, unknown and disabled are distinct states.
- The Alpha inventory records partial/retired/refusal-only subsystems rather than declaring every catalog item complete.

## Porting cautions

- Do not copy Python framework structure one-to-one; preserve contracts and behavior in Rust-native traits, types and ownership.
- Keep server-owned authorization, budgets and policy at every consequential boundary.
- Treat model output, tool arguments, plugins and provider capability claims as untrusted.
- Do not claim exactly-once behavior from process-local files, in-memory locks or SQLite single-process assumptions.
- Rebuild the UI against Phoenix's own measured API; do not transplant Alpha branding/assets or imply Alpha compatibility where contracts differ.
- Alpha has many experiments and partial surfaces. Select based on user value, source evidence, safety and acceptance proof.

## Primary feature sources

See [`ALPHA_FEATURE_INVENTORY.md`](ALPHA_FEATURE_INVENTORY.md) for subsystem paths and [`FEATURE_PARITY_MATRIX.md`](FEATURE_PARITY_MATRIX.md) for Phoenix implementation status.
