# Configuration

## Files and precedence

| File | Owner | Purpose |
|---|---|---|
| `config/versions.json` | Repository | Toolchain and product version pins |
| `config/endpoints.json` | Repository | Ports and host |
| `config/models.toml`, `config/providers.toml` | Repository | Model/provider catalog authorities |
| `config/defaults/*.toml` | Repository | Default timeouts, budgets and limits |
| `phoenix.toml` | Operator | Runtime configuration (gitignored) |
| `.env` | Operator | Secret values (gitignored) |
| `operator.toml` (`$PHOENIX_HOME`) | Operator | Model selection, caps, budgets |

Override order:

```
built-in fallback → config file → PHOENIX_* environment variable → CLI flag
```

Discovery order for config: `phoenix.toml` → `config.toml` → `.phoenix.toml` →
user config dirs, with `PHOENIX_CONFIG` as an explicit override.

## Starting from the template

```powershell
Copy-Item phoenix.toml.example phoenix.toml
Copy-Item .env.example .env
```

`phoenix.toml.example` is 1,184 annotated lines and is the complete operator
surface. Major sections:

```text
[server] [llm] [auth] [database] [database.surreal]
[memory] [memory.cognition] [letta] [letta.*] [skills] [learning]
[scheduler] [auxiliary] [auxiliary.credentials] [orchestrator]
[autonomy] [delegation] [[providers]] [security] [permissions]
[messaging] [code_mode] [tools] [agent] [plugins."phoenix.tools.filesystem"]
[[models]] [automations] [service] [evolution] [harness]
```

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

Provider keys keep the names declared in `config/providers.toml`
(`api_key_env`), e.g. `OPENROUTER_API_KEY`.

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

Operator choices live in `$PHOENIX_HOME/operator.toml`, not in the shipped
catalog. See [`MODEL_PROVIDERS.md`](MODEL_PROVIDERS.md).

## Database

`[database.surreal]` holds the endpoint, namespace and database. The app
requires the external server; a local datastore path is not opened by the
client (the CLI supervises the server as a separate process).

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
