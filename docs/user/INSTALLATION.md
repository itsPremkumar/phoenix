# Installation

## Prerequisites

Pinned in [`config/versions.json`](../../config/versions.json):

| Tool | Version | Notes |
|---|---|---|
| Rust (rustup) | see `config/versions.json` (`rust`) | MSVC toolchain on Windows |
| Node.js | see `config/versions.json` (`node`) | `>=26 <27` |
| Bun | see `config/versions.json` (`bun`) | Frontend tooling |
| SurrealDB | see `config/versions.json` (`surrealdb`) | External server; installed by setup |

You also need a model provider API key. The shipped `chat` model uses
`OPENAI_API_KEY`. Set the key for your selected provider in `.env`.

## Automated setup

Windows (PowerShell):

```powershell
git clone https://github.com/itsPremkumar/phoenix
cd phoenix
./powershell/entrypoints/setup.ps1
```

Linux/macOS (or Git Bash):

```bash
git clone https://github.com/itsPremkumar/phoenix
cd phoenix
bash setup.sh
```

The setup script verifies the toolchain, copies `.env.example` and
`phoenix.toml.example` when missing, builds the frontend, installs the pinned
SurrealDB, builds and installs `phoenix-cli`, runs `phoenix doctor`, and starts
the always-on service. Use `-NoLaunch` to skip starting the service.

When it finishes, open the Phoenix UI (default `phoenix` address from `config/endpoints.json`).

## Two things you must do yourself

1. **Provider credentials** — copy `.env.example` to `.env` and set the key for
   the provider used by your selected model. The shipped `chat` alias resolves
   to an OpenAI model and uses `OPENAI_API_KEY`. Names and providers are in
   `config/providers.toml`.
2. **Model choice** — edit `%APPDATA%\phoenix\operator.toml` (installed from
   `config/operator/models.example.toml`) and set `default_model` by alias
   (`chat`) or canonical id. The running service picks up the change in ~1 s.
   Inspect it with `phoenix config models explain <id-or-alias>` and
   `phoenix config models status`.

## Manual build (advanced)

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"   # short, space-free path on Windows
cargo build --release -p phoenix-cli -j 1
```

On Windows keep the target directory short: the command line is limited to
32,767 characters.

## Ports

From [`config/endpoints.json`](../../config/endpoints.json) (authoritative):

| Service | Config key |
|---|---|
| Gateway / API / web UI | `phoenix` |
| Dev UI (Vite) | `dev_ui` |
| SurrealDB | `surreal` |
| OTLP | `otlp` |

Everything binds the configured host (`host` in `config/endpoints.json`, loopback by default).

## Verify

```powershell
phoenix doctor
phoenix capabilities --deep
phoenix exec "Say hello and list the tools you have"
```

Mutating probes (store round-trips, a live agent turn) are skipped unless you
pass `--allow-mutating-probes`; use it only against disposable staging.

## Service management

```powershell
phoenix service install     # register as a user service
phoenix service start
phoenix service status
phoenix service logs
phoenix service restart
phoenix service stop
phoenix service uninstall
```

On Linux/macOS the service is registered with systemd/launchd; on Windows with
Task Scheduler.

## Database

The database is an external SurrealDB server. `setup` installs and starts it;
if you manage it yourself:

```powershell
phoenix db status
phoenix db migrate
```

The connection is configured in `phoenix.toml` under `[database.surreal]`.
Default endpoint/port values are defined in [`../../config/endpoints.json`](../../config/endpoints.json) and the pinned SurrealDB version in [`../../config/versions.json`](../../config/versions.json) (namespace/database default: `phoenix`).

## Upgrading

```powershell
git pull
./powershell/entrypoints/setup.ps1 -NoLaunch
phoenix service restart
```

Migrations run on start (or validate-only if configured). Back up first:
`phoenix backup`.

## Uninstalling

```powershell
phoenix service uninstall
```

Then remove `%APPDATA%\phoenix` (or `$PHOENIX_HOME`) if you also want to delete
configuration and data. Database data lives in the SurrealDB data directory,
not in the Phoenix install directory.
