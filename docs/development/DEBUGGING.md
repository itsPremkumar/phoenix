# Debugging

## First-line tools

| Tool | Use |
|---|---|
| `phoenix doctor` | Validate configuration, database connectivity, model reachability |
| `phoenix capabilities --deep` | Probe CLI surfaces and API families; add `--allow-mutating-probes` on disposable staging for store round-trips and a live agent turn |
| `phoenix service logs` | Supervised service and server logs |
| `phoenix service status` / `health` | Process state and `/api/health` |
| `phoenix db status` / `phoenix db migrate` | Migration state and pending data backfills |
| `phoenix failures` | Recorded failures |
| `phoenix trace` | Trace output |
| `phoenix config models status` / `explain` | Model catalog resolution and last-good state |
| `bacon` | Local fmt/check/clippy/test/doc/audit/deny jobs (serial) |

## Logs and tracing

- Set `RUST_LOG` (e.g. `RUST_LOG=phoenix_agent=debug,tower_http=info`).
- OTLP export goes to the configured collector endpoint (default OTLP port from `config/endpoints.json`, `otlp`).
- Every API request carries `x-request-id`, which appears in logs and error
  envelopes.
- Avoid `RUST_LOG=trace` globally: it is extremely noisy and can contain
  large payloads.

## Common failures

| Symptom | Likely cause | Fix |
|---|---|---|
| Connection refused / timeout to SurrealDB | External server not running | Start it (`phoenix service start`, or the sidecar) and check `config/endpoints.json` |
| `schema migration required` / refuses to start | Pending migrations with `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` | `phoenix db migrate` (or start in apply mode) |
| Checksum/drift migration error | Migration file changed after being applied | Investigate; rebaseline only deliberately with `PHOENIX_MIGRATION_REBASELINE=1` |
| Windows build fails with long-path/command-line errors | Checkout path with spaces/long path | Set `CARGO_TARGET_DIR=C:\phx-t`, `-j 1` |
| Tests fail with "test endpoint not set" | Running DB tests without the isolated store | Use `powershell/tests/Run-IsolatedDbTests.ps1` |
| `phoenix` behaves unlike source | Stale installed binary | Rebuild and reinstall (`phoenix service install`) |
| Model requests fail after a key change | Key resolved at request time from env | Check the env var named in `providers.toml`; restart the service if the env changed |
| Frontend shows API errors in dev | Vite proxy target | Check `vite.config.ts` and that the server is on the expected port |
| Async hang suspected | Tokio tasks | Use a Tokio Console diagnostics build (`docs/RUST_DEVELOPER_TOOLING.md`) |

## Reproducing with the isolated runtime

The E2E harness (`scripts/isolated-runtime.mjs`) boots a complete scratch
runtime: fresh SurrealDB test store, real verification binary, real Vite build
and a scripted model provider. It is the best way to reproduce a runtime bug
without touching live data.

## Debugging a single crate

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo nextest run -p <crate> -j 1
cargo expand -p <crate>            # if cargo-expand is installed
```

## Do not

- Do not kill a hung service to hide a hang, or raise a timeout to hide slowness.
- Do not add `#[ignore]` or skip tests to make a failure disappear.
- Do not edit live operator config (`phoenix.toml`, `.env`, `llm.yaml`) to
  debug; propose a patch instead.

## Related documentation

- [`TESTING.md`](TESTING.md)
- [`../architecture/OBSERVABILITY.md`](../architecture/OBSERVABILITY.md)
- [`../RUST_DEVELOPER_TOOLING.md`](../RUST_DEVELOPER_TOOLING.md)
- [`../user/TROUBLESHOOTING.md`](../user/TROUBLESHOOTING.md)
