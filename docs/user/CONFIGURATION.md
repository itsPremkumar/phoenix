# Configuration

Canonical repo-owned defaults live in `config/` (especially
[`config/versions.json`](../../config/versions.json),
[`config/endpoints.json`](../../config/endpoints.json), `config/models.toml`,
`config/providers.toml`, and `config/defaults/*.toml`). This page describes how
operator files and overrides layer on top; it does not redefine those values.

## Files and precedence

| File | Owner | Purpose |
|---|---|---|
| `config/versions.json` | Repository | Toolchain and product version pins |
| `config/endpoints.json` | Repository | Ports and host |
| `config/models.toml`, `config/providers.toml` | Repository | Model/provider catalog authorities |
| `config/defaults/*.toml` | Repository | Default timeouts, budgets and limits |
| `phoenix.toml` | Operator | Runtime host, security, database and workspace settings (gitignored) |
| `.env` | Operator | Secret values (gitignored) |
| `operator.toml` (`$PHOENIX_HOME`) | Operator | Model selection, caps, budgets |

Override order:

```
built-in fallback → config file → PHOENIX_* environment variable → CLI flag
```

Discovery order for config: `phoenix.toml` → `config.toml` → `.phoenix.toml` →
user config dirs, with `PHOENIX_CONFIG` as an explicit override.

## Where each fact lives (authority map)

One source per fact. If you are about to change one of these, change the owner and let the consumers follow.

| Fact | Single owner | Everyone else |
|---|---|---|
| Product + tool versions (phoenix, node, bun, rust, surrealdb) | `config/versions.json` | `rust-toolchain.toml`, the `surrealdb` pin in `Cargo.toml`, `frontend/package.json`, Docker/compose args and workflows consume or are checked against it |
| Host + every port | `config/endpoints.json` (+ `config/schema/endpoints.schema.json`) | `.endpoints.env` is generated; scripts read the file; the drift gate fails on hardcoded topology |
| SurrealDB endpoint, namespace, database, credentials | `phoenix-surreal-engine` (`SurrealConfig`, defaults, env references) | Plugins consume it; document overrides in `phoenix.toml.example` |
| Provider base URLs and key variable names | `config/providers.toml` | Generated cache; runtime resolves aliases |
| Model facts (ids, context, capabilities, prices) | `config/models.toml` | Generated cache; operator file only points at ids |
| Your model selection and caps | `operator.toml` (`$PHOENIX_HOME`) | Other configs become pointers |
| Runtime limits/timeouts | `config/defaults/*.toml` | Operator overrides |
| Database tables/schema | `crates/platform/storage/phoenix-storage-schema/migrations/*.surql` | The migration runner only |
| Frontend API base | `window.location.origin` at runtime | The Vite dev proxy reads the endpoint authority |

Rule of thumb: topology (host/port) belongs in `config/endpoints.json`; versions belong in `config/versions.json`; catalog facts belong in `config/*.toml`; connection identity belongs in `phoenix-surreal-engine`; operator choices belong in `operator.toml`.

Intentional literal exceptions (test fixtures, OAuth loopback callbacks, the checker's own patterns) are recorded with a reason in [`config/centralization-exceptions.json`](../../config/centralization-exceptions.json) and checked by `node scripts/centralization/inventory-literals.mjs --check`.

## Starting from the template

```powershell
Copy-Item phoenix.toml.example phoenix.toml
Copy-Item .env.example .env
```

`phoenix.toml.example` covers the runtime host, security, database, workspace,
service and plugin settings. It does not define provider records, model facts
or the selected model. Major sections:

```text
[server] [auth] [database] [database.surreal]
[memory] [memory.cognition] [letta] [letta.*] [skills] [learning]
[scheduler] [auxiliary] [auxiliary.credentials] [orchestrator]
[autonomy] [delegation] [security] [permissions]
[messaging] [code_mode] [tools] [agent] [plugins."phoenix.tools.filesystem"]
[automations] [service] [evolution] [harness]
```

The `[llm]` importer for `llm.yaml` is a legacy compatibility path. New
templates do not include it, and new setup uses
`config/providers.toml`, `config/models.toml` and `operator.toml`. Existing
operator files that explicitly enable the importer continue to use it during
migration. Do not add `[[providers]]`, `[[models]]` or a top-level
`default_model` to `phoenix.toml`.

Never paste secret values into `phoenix.toml`: use `env:NAME` or `file:PATH`
references. `phoenix.toml`, `.env`, `llm.yaml` and `.endpoints.env` are
operator-owned and read-only to agents and tooling.

## Useful environment variables

Names documented across the repo (not exhaustive):

| Variable | Effect |
|---|---|
| `PHOENIX_CONFIG` | Explicit config file path |
| `PHOENIX_HOME` | Install/state home (default `%APPDATA%\phoenix` on Windows) |
| `PHOENIX_PORT`, `PHOENIX_DEV_UI_PORT` | Listeners |
| `SURREAL_PORT`, `PHOENIX_SURREAL_ENDPOINT` | Database endpoint parts |
| `OTLP_PORT` | Telemetry export |
| `PHOENIX_TARGET_DIR` | Cargo target directory for scripts |
| `PHOENIX_SCHEMA_MIGRATE_ON_START` | `apply` (default) or `validate` |
| `PHOENIX_TEST_SURREAL_ENDPOINT` | Isolated test store for DB tests |
| `RUST_LOG` | Log filtering |

Provider keys use the name declared in the selected provider's
`config/providers.toml` `api_key_env` field. The tracked `.env.example` does
not repeat provider names. Run `phoenix config models doctor` to see which
variable is needed for the selected model. `PHOENIX_API_KEY` is retained only
for the legacy `phoenix-inference` adapter.

## Validate and inspect

```powershell
phoenix config validate
phoenix config dump
phoenix config models list
phoenix config models show chat
phoenix config models explain chat
phoenix config models status
phoenix config models reload
```

## Model selection

Operator choices live in `$PHOENIX_HOME/operator.toml`, not in `phoenix.toml`
or the shipped catalog. Copy `config/operator/models.example.toml` to that
location and choose aliases or canonical model ids from the catalog. See
[`MODEL_PROVIDERS.md`](MODEL_PROVIDERS.md).

## Database

`[database.surreal]` holds the endpoint, namespace and database. The app
requires the external server; a local datastore path is not opened by the
client (the CLI supervises the server as a separate process).

| Field | Meaning | Default |
|---|---|---|
| `endpoint` | `ws://` or `wss://` URL of the external server | `ws://<host>:<surreal>` from `config/endpoints.json` |
| `path` | Data directory of the CLI-supervised server (XOR `endpoint`) | none |
| `namespace` / `database` | SurrealDB identity | `phoenix` / `phoenix` |
| `username` / `password` | Credentials, password as a secret reference | none |

Connection tuning (query timeout, retries, live reconnect, retention) has
validated defaults in `ConnectionTuning::default()` in
`phoenix-surreal-engine` and is configurable under
`[database.surreal.tuning]` (documented in `phoenix.toml.example`); an invalid
value fails closed when the connection opens.

### Production checklist

1. Run an external SurrealDB server and confirm `phoenix db status`.
2. For any non-loopback endpoint use `wss://` with a username and a password
   reference; plaintext remote connections are refused.
3. Keep the password in `.env` (or a credential store) and reference it
   (`env:NAME` / `file:PATH`); never inline it in the URL.
4. Back up before schema changes (`phoenix backup`).
5. For controlled upgrades set `PHOENIX_SCHEMA_MIGRATE_ON_START=validate`,
   run `phoenix db migrate` deliberately, then restart.
6. Keep `namespace`/`database` stable: changing them points Phoenix at a
   different (empty) database.

## Plugins

Plugin settings live under `[plugins.<plugin-id>]`, and plugin enablement is
configured through the composition profile. Note the current limitation: the
plugin host is mounted once at startup and has no hot reload, so a restart is
required after changing plugin composition.

## Frontend and endpoints

`.endpoints.env` is generated from `config/endpoints.json` by
`powershell/build/generate-endpoint-env.ps1`; never edit it by hand.

## Related documentation

- [`INSTALLATION.md`](INSTALLATION.md)
- [`MODEL_PROVIDERS.md`](MODEL_PROVIDERS.md)
- [`../ARCHITECTURE.md`](../ARCHITECTURE.md)
- [`../development/DEVELOPER_GUIDE.md`](../development/DEVELOPER_GUIDE.md)
