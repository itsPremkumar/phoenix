# Phoenix Agent Instructions

This file is the repository orientation and working-rules layer. Read it before
changing code. The current checkout is the source of truth for branch, worktree,
crate paths, build state, and implementation status; older handoff notes may be
stale.

## Project overview

Phoenix is a local-first, Rust-based AI agent platform. Its architecture is
plugin-first: independently enabled capabilities are composed through the
Phoenix plugin host, while kernel, contracts, host-enforced security, and shared
infrastructure remain ordinary crates where that is the right ownership
boundary. SurrealDB is the primary durable store. Frontend and backend claims
must be supported by evidence from the actual runtime path.

## Read these sources first

- `docs/PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` — target crate organization,
  plugin boundaries, migration sequence, and architecture acceptance gates.
- `HANDOFF_TO_NEXT_AGENT.md` — historical/in-flight task notes. Verify every
  branch, worktree, path, and status claim against the current checkout before
  acting on it.
- `Cargo.toml` — actual workspace members and shared dependency versions.
- Relevant crate `Cargo.toml`, source, tests, and frontend package scripts for
  the specific task. Read a file before editing it.

The architecture plan is proposed direction, not proof that a feature is
implemented. Verify the current code and tests before reporting status.

## Architecture boundaries

- Put each independently configurable/runtime capability behind one canonical
  plugin identity and host lifecycle. Do not create wrapper-only plugins while
  leaving construction and behavior hard-wired elsewhere.
- Keep contracts provider-neutral. Use declared service/seam dependencies,
  versioned contracts, and reversible plugin registrations. Detect duplicate
  providers, missing required dependencies, and dependency cycles before
  activation.
- The host owns process lifecycle, listener, authentication, authorization,
  safety policy, and plugin supervision. Plugins request capabilities; they do
  not grant authority to themselves.
- SurrealDB is the durable source of truth. Centralize schema and migrations in
  `phoenix-storage-surrealdb`; use typed repositories and owner-scoped access.
  Do not add another database or hidden parallel store.
- Process-local events are not durable history. Persist facts that must survive
  restart through the owning durable event or repository API.
- Keep secrets in the OS secret store. Never place secret bytes in config,
  databases, logs, traces, exports, or fixtures.
- Bind local services to loopback and preserve approval, timeout, budget,
  sandbox, and bounded-output checks.
- Keep the frontend's capability state aligned with backend activation and
  readiness. A route or plugin registry entry alone does not prove end-to-end
  wiring.

## Change rules

- Preserve existing files, public APIs, and behavior unless the user explicitly
  requests a change. Prefer additive, staged migrations; do not delete or move
  files as cleanup without explicit task scope.
- Every newly added serde field must have `#[serde(default)]` or an appropriate
  default function so existing stored records and configs remain readable. Do
  not add defaults to existing fields without a migration reason.
- Keep one canonical implementation per capability. Before consolidating
  similarly named crates, inspect symbols, callers, dependencies, and unique
  behavior; use compatibility shims during migration.
- Do not weaken tests to make them pass. Fix the implementation or explain why
  the test premise is wrong.
- Keep changes focused. Do not stage or commit unrelated user changes. Commit
  only when requested or when an explicit ongoing instruction calls for regular
  commits, and stage only the files in that change.
- Report exactly what changed and what was verified. A successful build is not
  proof of runtime, database, frontend, or production behavior.

## Build and verification

This is a Cargo workspace (edition 2021, Rust 1.82). Reuse the shared target
directory to avoid rebuilding the large SurrealDB dependency graph:

```powershell
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
cargo check -p <touched-crate>
cargo test -p <touched-crate>
cargo clippy -p <touched-crate> --all-targets
```

Run checks relevant to the changed paths and the user's request. For frontend
changes, inspect `apps/frontend/package.json` and use its declared typecheck and
test scripts. For plugin dependency changes, include the architecture guard
crate. For storage changes, verify the affected SurrealDB repository and schema
paths; do not claim migration or restore safety without exercising them.

Do not change Cargo optimization settings for SurrealDB as a compile-speed fix.
Avoid broad workspace builds when a targeted check gives useful feedback sooner.

## Plugin change checklist

For a new or migrated capability, account for:

1. Stable plugin ID, owner, config schema/version, declared dependencies,
   provided/consumed contracts, and requested grants.
2. Startup validation, required versus optional readiness, activation rollback,
   supervised task cancellation, and reverse-order cleanup.
3. Route/tool/task contributions registered through host APIs with ownership
   handles and reversible effects.
4. SurrealDB repository and schema ownership, owner scoping, migration and
   restart behavior for durable data.
5. API authentication and error behavior, frontend unavailable/disabled states,
   and safe observability with secrets and sensitive payloads redacted.
6. Contract and lifecycle verification, including a provider replacement check
   when changing a capability seam.
