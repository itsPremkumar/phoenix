# Phoenix production package

**Status: production-readiness work in progress.** A checksummed build package is
not proof of complete feature parity, security, recovery, or deployment
readiness. `build-manifest.json` records `production_ready: false` for exactly
that reason: runtime, security, persistence parity, migrations, recovery and
deployment remain separate release gates.

This file is shipped as the package's `README.md`.

## What a package contains

`scripts/packaging/package-production.mjs` stages an exclusive new directory (it never
overwrites an earlier install):

```text
phoenix.exe (Windows) / phoenix (Unix)   the built CLI
frontend/dist/                          production UI assets
frontend/artifact.json                  verified frontend build receipt
phoenix.toml.example                    the reviewed production profile (staged from `deploy/phoenix.production.toml` by the packager; not the repo-root example)
config/models.toml                      model identity, limits, price, aliases
config/providers.toml                   provider id, base_url, api_key_env, protocol
config/operator/models.example.toml     operator template (copy to operator.toml)
config/generated/model-catalog.json     generated runtime model cache
config/generated/model-pricing.json     generated exact-id price cache
config/catalogs/voice_models.json       voice catalog
start.ps1 (Windows) / start.sh (Unix)    installation-local launcher (`start.sh` is generated at packaging, not in the repo)
README.md                               these instructions
build-manifest.json                     file hashes and source provenance
```

The `config/` layout is the **reader contract**, not the repository layout:

- `phoenix-config`'s locator searches `config/models.toml`,
  `config/providers.toml` and the operator template
  `config/operator/models.example.toml` beside the executable (and in the
  ancestors of the working directory).
- `phoenix-models`, `phoenix-provider-contracts` and `phoenix-core` read
  `config/generated/model-catalog.json` and
  `config/generated/model-pricing.json`.
- `phoenix-voice` reads `config/catalogs/voice_models.json`.

`config/generated/catalog-manifest.json` is build-time provenance with no
runtime reader, so it is not shipped; every shipped byte is already hashed in
`build-manifest.json`.

## Verify a package

From a source checkout (the package itself has no scripts):

```powershell
node scripts/packaging/package-production.mjs --verify path/to/package
```

The read-only check compares every file against `build-manifest.json` and
prints `{"package_integrity":"passed","source_commit":...,"production_ready":false}`.
It never repairs a modified install. `phoenix.toml`, `state/` and `workspace/`
are operator-owned and excluded from the inventory, so the check can run beside
a live service without opening the datastore.

## Build a package

From the repository root, with Node 24, the Bun version pinned in
`frontend/package.json` and the repository Rust toolchain:

```powershell
powershell/build/build-production.ps1 -Release
# All dependencies already cached:
powershell/build/build-production.ps1 -Release -Offline
```

`-OutputRoot` selects a different package parent; `-Jobs` defaults to one to
bound compilation memory. The script runs this directory's packaging tests,
installs frozen frontend dependencies, typechecks, runs the frontend unit
suites, builds a fresh Vite verification artifact, builds
`phoenix-cli --bin phoenix` with `--locked`, and packages the result under
`target/production/`. It does not overwrite `frontend/dist`, reuse an install,
copy credentials or databases, stop a global Phoenix process, publish or
deploy. A changed source input during the build invalidates packaging.

## Install and start

Move the **complete** package to its installation directory. On Windows:

```powershell
Copy-Item phoenix.toml.example phoenix.toml
Copy-Item .env.example .env
New-Item -ItemType Directory -Path state -Force
Copy-Item config/operator/models.example.toml state/operator.toml
# Edit state/operator.toml to choose a model. Set that model provider's
# api_key_env from config/providers.toml in .env or the process environment.
./start.ps1
```

On Unix, copy the example to `phoenix.toml`, configure the model in
`state/operator.toml` using `config/operator/models.example.toml`, provide the
matching provider credential name from `config/providers.toml` in `.env` or the
process environment, and run `start.sh`. A package is specific to the
OS/architecture it was built on.

The launcher uses its own directory as the installation root:

- `phoenix.toml` beside the launcher - required, operator-owned configuration;
- `frontend/dist/index.html` - required verified UI;
- `state/` - `PHOENIX_HOME` (env set by the launcher; created by Phoenix on first run); durable service state;
- `workspace/` - created by the launcher; the agent's working directory.

It exports `PHOENIX_CONFIG`, `PHOENIX_FRONTEND_DIR` and `PHOENIX_HOME`, changes to
the installation root and runs `phoenix serve` in the foreground. It never
discovers or stops a global Phoenix process.

Open the Phoenix UI (default `phoenix` address from `config/endpoints.json`) and create the first owner account. Session
authentication uses an HttpOnly cookie. The reference profile disables public
registration, binds only to loopback, and starts read-only with shell disabled.

For an always-on installation, register the supervisor instead of leaving a
console open:

```powershell
phoenix.exe service install            # system scope (default)
phoenix.exe service install --with-tray # per-user scope with the tray icon
```

The `[service]` section of `phoenix.toml` (absent in the shipped reference
profile — `ServiceConfig` defaults apply) owns the restart policy, backoff,
health probes, log retention and disk floor; an install that cannot be bounded
is refused at load time. On Windows the registration is a scheduled task that
runs without an interactive logon for system scope.

## Runtime configuration

Configuration is layered, highest precedence first:

1. admin API writes (stored in the database, audited, applied live);
2. the environment;
3. `operator.toml` (`$PHOENIX_HOME/operator.toml` or `.phoenix/operator.toml`);
4. `phoenix.toml`;
5. `config/models.toml` + `config/providers.toml`.

Headline environment names (launchers also set `PHOENIX_CONFIG` and
`PHOENIX_FRONTEND_DIR`; see also `PHOENIX_HOST`/`PHOENIX_PORT` and
`PHOENIX_SURREAL_*` in `phoenix.toml.example`):

| Variable | Effect |
|---|---|
| `PHOENIX_DEFAULT_MODEL` | overrides the workspace default model (empty is ignored) |
| `PHOENIX_ENABLE_PLUGINS` | comma list of plugin ids to enable |
| `PHOENIX_DISABLE_PLUGINS` | comma list of plugin ids to disable; disable wins on conflict |
| `PHOENIX_HOME` | installation home/state directory |
| `PHOENIX_MODELS_CONFIG_FILE` | authoritative `models.toml` path (replaces the file) |
| `PHOENIX_PROVIDERS_CONFIG_FILE` | authoritative `providers.toml` path (replaces the file) |
| `PHOENIX_OPERATOR_CONFIG_FILE` | authoritative `operator.toml` path (replaces the file) |

A path variable that points at a missing file is a hard error, never a silent
fall-through. Model catalog, operator selections, plugin enablement and
workspace settings (including the `[ui]` defaults) are reloadable without a
restart; restart-bound sections such as `[server]` are read once at boot.
`phoenix.toml`, `.env` and `operator.toml` are never written by the running
service - runtime writes go to the admin store.

## Datastore

Phoenix talks to a SurrealDB service. To use a separately running server, set
`endpoint`, `username` and `password` in `[database.surreal]` (a non-loopback
endpoint requires `wss://`). With the reference profile's `path` and no endpoint,
Phoenix starts a managed local SurrealDB sidecar (`serve.rs:329`) keeping data
under that path (`state/` in the launcher layout). The root `phoenix.toml.example`
instead expects an external endpoint.

Never open the datastore files directly while the service owns them, and never
copy an open datastore as a backup. Online operations go through the
authenticated API.

## Upgrade and recovery

Do not overwrite a running installation. Before an upgrade, obtain a verified
logical backup and rehearse the restore into a fresh isolated target. Preserve
the old binary, configuration, state and rollback artifacts; engine/schema
downgrade compatibility is not assumed. The packaging step performs no live
migration.

Checksums detect change; they are not code signing and do not protect against
an attacker who can replace both the manifest and its files.

## Containers

`deploy/Dockerfile.production` builds the current workspace and the actual
`phoenix` binary; the runtime is non-root and carries its native TLS libraries.
`deploy/docker-compose.yml` uses Linux host networking so Phoenix can stay
loopback-bound (bridge port publishing cannot reach a container-loopback
listener), a read-only root filesystem, dropped capabilities and
`no-new-privileges`.

```sh
cp .env.example deploy/.env          # one canonical template; never commit it
```

When running Compose directly in PowerShell, load its build pins from their
canonical files before starting it:

```powershell
$versions = Get-Content config/versions.json -Raw | ConvertFrom-Json
$endpoints = Get-Content config/endpoints.json -Raw | ConvertFrom-Json
$env:BUN_VERSION = $versions.bun
$env:RUST_VERSION = $versions.rust
$env:PHOENIX_PORT = [string]$endpoints.phoenix
docker compose -f deploy/docker-compose.yml up -d
```

Compose loads provider credentials from `deploy/.env`, copied from the single
tracked `.env.example`. Use the credential name declared by the selected
provider in `config/providers.toml`. The Compose file does not select a provider
or require one vendor's key.

`powershell/runtime/container-engine.ps1` drives either Docker Desktop or
Kiri (`-Engine docker|kiri`, see `docs/development/KIRI.md`).

The image stages the reader contract beside the binary, the same six files
`scripts/packaging/package-production.mjs` stages:
`config/models.toml`, `config/providers.toml`, the operator template
`config/operator/models.example.toml`, `config/generated/model-catalog.json`,
`config/generated/model-pricing.json` and `config/catalogs/voice_models.json`.
The portable package also includes the canonical `.env.example`. The real
`.env` remains operator-owned and is excluded from package integrity inventory.

The compose profile mounts a reviewed `phoenix.toml` at
`/etc/phoenix/phoenix.toml`, a state volume at `/var/lib/phoenix` and the
workspace at `/var/lib/phoenix/workspace`. The workspace bind mount must be
writable by the container's uid 10001 on a Linux host.

The external SurrealDB service is never embedded:

- `PHOENIX_SURREAL_ENDPOINT` (or `[database.surreal].endpoint`). `ws://` is
  accepted only for a loopback endpoint; a non-loopback host requires `wss://`
  plus a username.
- `PHOENIX_SURREAL_USERNAME` / `PHOENIX_SURREAL_PASSWORD` (both or neither).
  Root-level credentials are needed: Phoenix applies its embedded schema
  migrations at startup and relies on server-side implicit namespace/database
  creation.
- The service retries the connection (20 attempts) and then aborts
  `phoenix serve`.

Docker Desktop networking on Windows/macOS is not certified by this profile.
On Windows/WSL2 the practical path is running SurrealDB inside the same
WSL/Kiri network namespace so the endpoint stays loopback. Internet exposure,
TLS termination and trusted-proxy handling remain separate threat-reviewed
deployment gates.

## Continuous checks

`.github/workflows/production-verification.yml` runs the workspace, frontend,
packaging-contract and isolated browser checks, then Windows release packaging
and a Linux container build. A passing workflow is foundation evidence, not a
replacement for live-provider, storage-parity, populated upgrade/restore, load
or operational release acceptance.

Separate desktop-installer path: `.github/workflows/release.yml` runs
`powershell/entrypoints/package-windows.ps1` (Tauri `.exe`/`.msi`; the root
`package-windows.ps1` is a shim). That is not the production package above.
