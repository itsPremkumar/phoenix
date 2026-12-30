# Troubleshooting

## Setup and build

**Windows build fails with "command line is too long" or linker errors**
Use a short, space-free target directory and single job:

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check -j 1
```

**`rustc` version mismatch**
`rust-toolchain.toml` pins 1.101.0 for the Windows MSVC host triple. On
Linux/macOS set `RUSTUP_TOOLCHAIN` to an installed toolchain (CI overrides it).
The `rust-version` in `Cargo.toml` (1.87) is only an MSRV floor.

**Out-of-memory during a release build**
The repository's release profile deliberately lowers optimization for the
largest crates on small machines. Close other processes or use the `fast`
profile.

## Database

**Connection refused / timeout to SurrealDB**
The external server is not running. Start it (`phoenix service start`, or the
managed sidecar) and check the configured endpoint in [`../../config/endpoints.json`](../../config/endpoints.json) (source of truth).

**"schema migration required" and the server refuses to start**
`PHOENIX_SCHEMA_MIGRATE_ON_START=validate` refuses pending migrations. Run
`phoenix db migrate` (back up first with `phoenix backup`).

**Migration checksum drift**
A migration file changed after it was applied. Do not edit applied migrations.
Investigate; only a deliberate one-shot rebaseline
(`PHOENIX_MIGRATION_REBASELINE=1`) should be done with maintainer review.

**DB tests fail with a missing endpoint**
Run them through the isolated store:

```powershell
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace -j 1"
```

## Service

```powershell
phoenix service status
phoenix service logs
phoenix service health
phoenix service restart
```

Exit code `78` is terminal (schema incompatible); the supervisor will not
restart after it. Fix the schema, then start again.

**The installed binary is stale**
Rebuild, then `phoenix service install` and restart.

## Models

**Model not found / alias does not resolve**

```powershell
phoenix config models explain chat
phoenix config models status
phoenix config models validate
```

**401 from a provider**
The env var named in `config/providers.toml` (`api_key_env`) is missing or
wrong in `.env`.

**Fallback did not happen**
Fallback is opt-in: the model must have `fallback_mode` configured.

## Web UI

- Blank page: check `frontend/dist` exists (`bun run build`) or `PHOENIX_FRONTEND_DIR`.
- API errors in dev: check the Vite proxy target in `vite.config.ts` and that the
  server is listening.
- 401 loops: clear the session cookie and log in again.

## Agent behavior

**A run is waiting forever**
It may be parked in `AwaitingApproval`. Check the approvals surface and approve
or reject; or cancel the run.

**Agent repeats itself or stops early**
Check step/budget limits and `phoenix failures`; increase limits deliberately,
not to hide a bug.

## Getting help

- Search existing issues on the repository.
- Open a new issue with: version, OS, command, expected/actual behavior and logs
  (redact secrets).
- Security issues: follow [`SECURITY.md`](../security/SECURITY.md), never a public
  issue.

## Related documentation

- [`../development/DEBUGGING.md`](../development/DEBUGGING.md)
- [`INSTALLATION.md`](INSTALLATION.md)
- [`CONFIGURATION.md`](CONFIGURATION.md)
