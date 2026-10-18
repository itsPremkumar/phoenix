# Phoenix language boundaries and engineering report

**Assessment date:** 2026-10-18  
**Scope:** Phoenix implementation and the local Alpha reference at `C:\Users\PREM KUMAR\Videos\alpha`.

## Executive decision

Phoenix should use Rust for its authoritative backend and agent runtime, TypeScript for the existing Alpha-derived browser frontend, and Python only as an optional, isolated worker when a concrete AI/ML or scientific package provides a material capability advantage. PowerShell is appropriate for Windows installation and service operations. SQL, JSON, TOML, HTML/CSS, and YAML are data or presentation formats, not competing runtime languages.

This split lets the backend own security decisions, run/task state, tool invocation, provider behavior, durable events, budgets, and recovery. The browser presents backend state and requests actions through versioned HTTP/SSE contracts. Optional Python workers handle bounded specialist computation; they do not become a second agent controller.

## Selection matrix

| Language / format | Phoenix role | Why it fits | Boundary and limits |
|---|---|---|---|
| Rust | Core service, APIs, run lifecycle, orchestration, tools, provider adapters, policy, persistence interfaces, recovery, CLI, observability | Strong fit for long-running services with explicit state and error handling; compile-time interfaces help keep security and lifecycle ownership centralized; one distributable runtime can operate without Python | Keep public boundaries typed and versioned. Do not hide unfinished behavior behind compiling interfaces. CPU-heavy inference should use a bounded worker or dedicated runtime, not monopolize async request execution. |
| TypeScript | Browser UI, Alpha Next.js/React frontend port, frontend state, API client, generated request/response types | Alpha already uses Next.js 15, React 19 and TypeScript 5. Reusing this stack preserves UI behavior and reduces frontend parity work. Static checks help keep the browser aligned with API contracts. | Browser is untrusted and never authoritative for permissions, budgets, completion, or tool approval. Keep business logic that decides execution in Rust. |
| Python | Optional AI/ML, scientific, or data worker only after package-level justification | Python has a broad ML and science package ecosystem; using a specialized package can be faster and safer than recreating a mature algorithm without equivalent Rust support | No required Python startup dependency. Use an explicit protocol (versioned JSON request/response or JSONL), strict schema validation, deadline, bounded input/output, resource limits, readiness, correlated logs, and failure reporting. Rust owns admission, cancellation policy, permissions, retries, persistence, and final result acceptance. |
| PowerShell | Windows installer, service registration, diagnostics, update/recovery scripts | Native Windows administration and packaging | Scripts should call documented Phoenix interfaces and validate paths/arguments. Never use PowerShell as an unconstrained agent tool or a parallel application backend. |
| SQL | Schema, migrations, indexes, transactional constraints | Declarative and inspectable persistence contract | Database transitions and queries remain invoked through Rust storage interfaces; migrate additively and test upgrade paths. |
| JSON / JSONL | HTTP payloads, event payloads, worker IPC, exported data | Language-neutral, inspectable interchange | Version schemas, bound payload sizes, validate all untrusted input, redact secrets, and distinguish missing/unknown from false or empty. |
| TOML | Local operator configuration and Cargo metadata | Human-editable configuration and native Rust ecosystem support | Parse into validated typed configuration; do not permit API keys in examples or logs. |
| HTML / CSS / assets | Browser rendering | Native frontend concern | No execution authority. Reuse Alpha UI patterns/assets only where licensing and product identity permit; adapt API behavior to Phoenix. |
| YAML / Docker / Bash | Deployment descriptors and cross-platform developer scripts | Suitable for describing deployment and orchestration | Deployment files are not runtime authority. Prefer PowerShell for Windows-specific lifecycle behavior. |
| C / C++ | Transitive native dependencies only when brought by a reviewed Rust/Python package | Some database, media, inference, or crypto libraries use native code | Avoid an independent C++ service unless a measured requirement warrants it; audit build, licensing, and platform implications. |

## Rust responsibility map

Rust is the source of truth for:

1. HTTP routing, request validation, response errors, authentication and authorization.
2. The persisted run state machine, event sequence, cancellation, resume and recovery.
3. Goals, tasks, dependency validation, scheduling, bounded concurrency and budgets.
4. Provider selection, adapter calls, capability evidence, rate-limit handling and usage records.
5. Tool registry, argument validation, permission checks, execution deadlines and audit records.
6. Thread/workspace isolation, memory access control, retention and provenance.
7. MCP/A2A or other protocol admission and remote-task lifecycle.
8. Database migrations, transactions, idempotency and typed storage errors.
9. Process lifecycle, graceful shutdown, readiness, structured telemetry and diagnostics.
10. Any final acceptance decision that changes a run or task to a terminal state.

Rust's async runtime should run I/O-bound work; blocking database/legacy calls need bounded offloading. Tokio documents that started `spawn_blocking` tasks cannot be aborted and that CPU-heavy parallel work needs an explicit limit, so cancellation and resource management must be designed rather than assumed: [Tokio `spawn_blocking`](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html).

## TypeScript responsibility map

The project should port and adapt Alpha's `frontend/` instead of rebuilding the interface in a Rust web framework. Alpha's checked-in package declares the Next.js, React and TypeScript stack, and the Phoenix root prompt explicitly requires frontend parity. TypeScript owns view state, navigation, forms, optimistic presentation where safe, accessibility, and API clients. It may display backend events and collect approval input; it cannot grant permission by itself.

Keep API schemas in a machine-checkable contract and generate or validate TypeScript types from it. Preserve distinct loading, unavailable, error, unknown, denied, and empty states. Do not infer successful verification from a completed run. Axum supports composable routers and typed shared state, and has a first-class SSE response module for server event streams: [Axum Router and State](https://docs.rs/axum/latest/axum/struct.Router.html), [Axum SSE](https://docs.rs/axum/latest/axum/response/sse/). These are useful transport primitives, not proof of authorization or run semantics.

An all-Rust web UI using Leptos remains technically possible, with client-side rendering and server-side rendering/hydration options described in its [official guide](https://book.leptos.dev/getting_started/index.html). It would require migrating the existing Alpha frontend while implementing the backend, so it is not the preferred path for parity work.

## Python admission rules

Before adding a Python component, document the specific workload and compare maintained Rust alternatives. Suitable candidates may include a narrowly scoped embedding/reranking/inference package, scientific optimization, or a document/media library with no practical Rust equivalent. General API, agent planning, tool execution, retries, or scheduling are not reasons to introduce Python.

Any Python worker must have:

- A separately installable environment and explicit supported Python version.
- A versioned request and response schema with size limits and validation.
- A documented local IPC transport and authenticated/permission-restricted endpoint.
- Readiness and compatibility checks before use.
- A hard deadline, bounded concurrency, memory/CPU limits where available, and cancellation semantics.
- A correlation ID, redacted logs, stable error mapping, and observable worker health.
- Crash/restart behavior, retry policy, and a test that proves Rust remains usable with the worker disabled.
- Evidence that a result is validated before it can affect persisted state or a terminal status.

The worker may return a candidate result; the Rust service decides whether it is admissible and records its provenance. Never spawn an untracked interpreter per request.

## Other languages and formats

PowerShell supports Windows installation, service control, packaging, and repair. Keep the actual run lifecycle in Rust and make scripts thin clients of CLI/API contracts. SQL belongs in reviewed migrations. JSON is suitable for event and worker contracts. TOML is suitable for typed local configuration. YAML and Docker files describe deployment. HTML and CSS implement rendering. Shell scripts may assist developer workflows but must not become an undeclared runtime dependency. Native C/C++ may appear transitively; track those dependencies and their licenses/platform constraints.

## Current Phoenix evidence and gaps

Phoenix is a Cargo workspace with Rust crates for core types, runtime, API, agent, models, tools, storage, memory, security, skills, MCP, A2A, orchestration, observability, and CLI. The current API uses Axum; asynchronous storage wraps SQLite operations in Tokio blocking tasks. The database schema already includes threads, messages, runs, events, tasks, goals, memory, usage, tool audit, approvals, artifacts, checkpoints, skills, and key/value storage. The schema breadth exceeds the implemented API surface; do not advertise those tables as complete features.

The current UI is a small static HTML page under `apps/web/`; it is not the Alpha Next.js/React interface. Frontend porting is a known gap. The Python crate is only a placeholder boundary; there is no admitted optional Python workload or worker contract yet. PowerShell installation/service scripts are not yet a complete product path.

## Verification required for these choices

- API contract tests must cover both Rust response schemas and frontend consumption.
- Authorization tests must prove resource ownership is enforced at the server boundary.
- Run/recovery tests must cover restart, cancellation, duplicate submission, provider timeout, and event ordering.
- Python contract tests must run with the sidecar present and absent, including timeout and malformed output.
- Frontend type checking and UI tests must use real Phoenix API state, including empty/error/unknown cases.
- Windows install/recovery scripts must be exercised on a supported Windows environment.
- Performance claims need reproducible workloads and measurements.

## Research and evidence

- Local source: Alpha `frontend/package.json`; Alpha `backend/app/gateway/routers/`; Alpha `backend/packages/harness/alpha/runtime/`; Alpha `docs/PRODUCTION_READINESS_INVENTORY.md`; Phoenix workspace and migrations.
- [TypeScript Handbook](https://www.typescriptlang.org/docs/handbook/intro.html) describes TypeScript's typed JavaScript foundation.
- [Leptos Getting Started](https://book.leptos.dev/getting_started/index.html) describes a Rust browser/server rendering alternative.
- [Axum Router](https://docs.rs/axum/latest/axum/struct.Router.html), [Axum State](https://docs.rs/axum/latest/axum/extract/struct.State.html), and [Axum SSE](https://docs.rs/axum/latest/axum/response/sse/) document relevant HTTP primitives.
- [Tokio `spawn_blocking`](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html) documents blocking work constraints and cancellation caveats.

These references support language and framework tradeoffs; implementation status is based on local source inspection, not documentation claims alone.
