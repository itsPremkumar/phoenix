# Developer guide

## Prerequisites

Versions are pinned in [`config/versions.json`](../../config/versions.json):

| Tool | Version | Notes |
|---|---|---|
| Rust (rustup) | see `config/versions.json` (`rust`) | MSVC toolchain on Windows (see `rust-toolchain.toml`) |
| Node.js | see `config/versions.json` (`node`) | `>=26 <27`; runs Node test suites |
| Bun | see `config/versions.json` (`bun`) | Frontend package manager and runtime |
| SurrealDB | see `config/versions.json` (`surrealdb`) | External server; endpoint in `config/endpoints.json` |

On Windows, builds must use a short, space-free target directory
(`CARGO_TARGET_DIR`, e.g. `C:\phx-t`) and `-j 1`, because the Windows command
line is limited to 32,767 characters.

## Setup

```powershell
git clone https://github.com/itsPremkumar/phoenix
cd phoenix
./powershell/entrypoints/setup.ps1 -NoLaunch
```

On Linux/macOS (or Git Bash): `bash setup.sh`. The setup script verifies the
toolchain, copies `.env.example` and `phoenix.toml.example` when missing, builds
the frontend, installs the pinned SurrealDB, builds and installs `phoenix-cli`,
and (unless `-NoLaunch`) starts the service.

## Build and check

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets -j 1
cargo rustc --workspace --all-targets -j 1 -- -D warnings
cargo clippy --workspace --all-targets -j 1 -- -D warnings
cargo doc --workspace --no-deps -j 1   # with RUSTDOCFLAGS="-D warnings"
cargo check -p phoenix-cli --no-default-features -j 1
```

The workspace alias `cargo strict-clippy` is defined in `.cargo/config.toml`.

## Tests

The full Rust suite runs against an isolated SurrealDB instance:

```powershell
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"
cargo test --workspace --doc --locked -j 1
```

Frontend:

```bash
cd frontend && bun install --frozen-lockfile && bun run verify
```

Script and gate self-tests:

```bash
node --test scripts/inventory/production-inventory.test.mjs \
  scripts/verification-runner.test.mjs scripts/storage-architecture.test.mjs \
  scripts/inventory/surrealdb-audit.test.mjs scripts/packaging/frontend-artifact.test.mjs \
  scripts/isolated-runtime.test.mjs scripts/scripted-provider.test.mjs \
  scripts/packaging/package-production.test.mjs scripts/packaging/production-build.test.mjs \
  scripts/voice-catalog.test.mjs
powershell -File tests/qa-gates/gate_self_test.ps1
```

See [`TESTING.md`](TESTING.md) for the full strategy and known gaps.

## Workspace orientation

- `crates/kernel` — domain, config, plugin host/SDK.
- `crates/contracts` — shared types.
- `crates/platform` — storage, durable execution, security, runtime, observability.
- `crates/plugins` — features.
- `crates/hosts` — CLI, API, supervisor, composition.
- `frontend/` — React SPA; `frontend/src-tauri` is a separate excluded workspace.
- `docs/` — architecture, status, plans; read `docs/ARCHITECTURE_OVERVIEW.md`
  and `docs/architecture/ARCHITECTURE_INDEX.md` first.

Detailed workspace map: [`CRATE_GUIDE.md`](CRATE_GUIDE.md).

## Where things live

| I want to change… | Edit |
|---|---|
| A port or host | `config/endpoints.json` |
| A tool version | `config/versions.json` |
| A model or provider fact | `config/models.toml` / `config/providers.toml` |
| A database table | `crates/platform/storage/phoenix-storage-schema/migrations/*.surql` |
| A default timeout/budget | `config/defaults/*.toml` |
| The system prompt or agent loop | `crates/plugins/agents/phoenix-agent` |
| An HTTP route | the owning `phoenix-api-*` crate |
| A tool | the owning `crates/plugins/tools/*` crate |

## Reading order for newcomers

1. `README.md`
2. `docs/ARCHITECTURE_OVERVIEW.md`
3. `docs/architecture/AGENT_RUNTIME.md`
4. `docs/architecture/SURREALDB_ARCHITECTURE.md`
5. `docs/architecture/PLUGIN_SYSTEM.md`
6. `CONTRIBUTING.md`

## Getting help

Open an issue on the repository. Security problems go through the private
process in [`SECURITY.md`](../security/SECURITY.md), never a public issue.
