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

## CLI and terminal UI boundary

- `phoenix-cli` owns process startup, command parsing, configuration loading,
  runtime composition, and server lifecycle. Keep `phoenix tui` as a CLI entry
  point, but put its adapter under the CLI command surface, not `server/`.
- `phoenix-agent-terminal-ui` owns interactive agent screens and input;
  `phoenix-tui` owns reusable terminal presentation primitives. Keep the UI
  independent of CLI/server internals and connect it through a narrow runtime
  or session interface.
- Preserve existing CLI/TUI behavior, config keys, approvals, sessions, exit
  behavior, and compatibility APIs during staged consolidation. Inventory
  callers and feature behavior before moving code; do not remove compatibility
  crates as part of the initial migration.
- `phoenix-unified-exec` is a tool/process/PTY execution backend, not UI code.
  Keep execution and its security controls behind the existing tool/runtime
  path; a terminal UI may consume tool events but must not absorb execution.
- Treat terminal restoration on errors, panic, suspend, and normal exit as a
  migration gate. Verify approval decisions continue through the same policy
  and audit path as other agent execution.
- Align Ratatui/Crossterm versions deliberately at crate boundaries. Do not
  downgrade the desktop TUI dependencies to preserve a duplicate CLI UI.
- Compare theme APIs before consolidating them. Reuse `phoenix-tui` palette
  roles and `UiTheme` where they fit; retain product-specific theme behavior
  through an explicit mapping or extension rather than assuming a shared
  `Theme` type already exists.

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
$env:TEMP = 'C:\Users\PREM KUMAR\Videos\phoenix\.tmp'
$env:TMP = $env:TEMP
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
cargo check -p <touched-crate> --offline -j 1
cargo test -p <touched-crate> --offline -j 1
cargo clippy -p <touched-crate> --all-targets --offline -j 1
```

On this Windows host (`x86_64-pc-windows-msvc`, ~6 GB RAM):
- Pass `--offline -j 1` and keep `TEMP`/`TMP` under `.tmp` to avoid memory/disk thrashing.
- Fast compilation, builds, recompiles, and rebuilds are configured in `%USERPROFILE%\.cargo\config.toml` via `sccache` 0.19.0 (`C:\Users\PREM KUMAR\.cargo\bin\sccache.exe`, 10 GiB local disk cache at `%LOCALAPPDATA%\Mozilla\sccache\cache`), `protocol = "sparse"`, and `[profile.dev] debug = "line-tables-only"`. Inspect cache hits/misses anytime with `sccache --show-stats` (and reset counters with `sccache --zero-stats`). Start the server with `sccache --start-server` if it reports "the server looks like it shut down unexpectedly" — that message means the cache is not being consulted at all, so every rebuild pays full price.
- Linker: `rust-lld.exe` is configured for `[target.x86_64-pc-windows-msvc]` in `%USERPROFILE%\.cargo\config.toml`, and `rust-toolchain.toml` pins `stable-x86_64-pc-windows-msvc`, so rust-lld is the active linker. This requires the VS Build Tools `VCTools` workload (installed at `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools`, MSVC 14.44.35207) for the CRT and compiler import libraries. Do NOT set `linker = "rust-lld.exe"` directly on `x86_64-pc-windows-gnu`: it breaks MinGW CRT/stdio init. See `docs/WINDOWS_FAST_BUILD_PLAN.md` for the full setup, expected speedup, and daily dev workflow.
- If a build script (e.g., `rustversion`) fails inside an agent tool runner with empty `rustc --version` output (`0xC0000142` / `STATUS_DLL_INIT_FAILED` on child process spawn from freshly compiled `.exe`s), run `cargo build` from a regular local PowerShell terminal to warm `target/` and `sccache`.

Run checks relevant to the changed paths and the user's request. For frontend
changes, inspect `apps/frontend/package.json` and use its declared typecheck and
test scripts. For plugin dependency changes, include the architecture guard
crate. For storage changes, verify the affected SurrealDB repository and schema
paths; do not claim migration or restore safety without exercising them.

Do not change Cargo optimization settings for SurrealDB as a compile-speed fix.
Avoid broad workspace builds when a targeted check gives useful feedback sooner.

## Local-first trust boundary

Phoenix is a local-first agent. It binds the loopback interface and the
operator is whoever is at the keyboard, so **authentication is off by
design**: `[auth] enabled = false` serves every `/api/*` route to the local
operator with full access, with no sign-in, sign-up or account. This is the
intended posture, not a gap to close. Do not enable it, add a login screen,
or gate routes behind a principal unless the installation's listener is
reachable by someone other than the operator — that is a deliberate
deployment decision, and the operator makes it.

The trust boundary this relies on is the listener: keep `server.bind` on
`127.0.0.1`. A local process is inside the boundary by definition, so a
secret stored in the operator's own keychain is not what protects anything
here — the loopback bind is.

Do not run a heavy build while the service is serving. The box has ~6 GB of
RAM and a build will starve the server: its health probe starts reporting
`unreachable`, and the frontend's own reads time out. Stop the service (or
wait for the build) before measuring anything against a running instance.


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
