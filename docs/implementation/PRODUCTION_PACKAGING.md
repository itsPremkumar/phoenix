# Phoenix build packages and local installation

**Status: production-readiness work in progress.** A checksummed build package is
not proof of complete feature parity, security, recovery, or deployment readiness.
The active storage gaps and remaining release gates are tracked in
`docs/implementation/SURREALDB_PRODUCTION_READINESS.md` and
`docs/implementation/PLUGIN_FIRST_PRODUCTION_PLAN.md` in the source repository.

## Build on Windows

Use Node 24, the exact pnpm version in `apps/frontend/package.json`, and the
repository Rust toolchain. From the repository root:

```powershell
./scripts/build-production.ps1 -Release
# With all dependencies already cached:
./scripts/build-production.ps1 -Release -Offline
```

The command installs frozen frontend dependencies, typechecks, runs every
discovered frontend unit suite, builds a fresh Vite verification artifact,
builds `phoenix` with the Cargo lockfile, and produces a new install directory
under `target/production/`. `-OutputRoot` selects a different package parent.
`-Jobs` defaults to one to bound compilation memory.

It does not overwrite the existing frontend `dist/`, reuse an older install,
copy credentials or databases, stop a global Phoenix process, publish, or deploy.
The frontend receipt and package manifest bind hashes to the inspected source
revision, dirty inputs, tool versions and platform. Changes during the build
invalidate packaging. Checksums detect changes; they are not code signing or
protection against an attacker who can replace both the manifest and its files.

## Start a new local installation

Move the complete package to its installation directory. It contains:

```text
phoenix.exe (Windows) / phoenix (Unix)
frontend/dist/                 production UI assets
frontend/artifact.json        verified frontend build receipt
phoenix.toml.example           conservative local configuration
start.ps1 / start.sh           installation-local launcher
build-manifest.json            file hashes and source provenance
README.md                     these instructions
```

Verify the immutable build bytes (operator `phoenix.toml`, `state/` and
`workspace/` are excluded; the check does not open the datastore):

```powershell
node path/to/source/scripts/package-production.mjs --verify path/to/package
```

From the package directory, on Windows:

```powershell
Copy-Item phoenix.toml.example phoenix.toml
# Edit phoenix.toml for your provider, model and intended workspace.
$env:PHOENIX_API_KEY = '<your provider credential>'
./start.ps1
```

Never put provider credentials or the machine API token in `VITE_*` variables.
Open `http://127.0.0.1:8181/` and create the first owner account. Session
authentication uses an HttpOnly cookie. The reference profile disables public
registration, binds only to loopback, and starts with read-only workspace tools
and shell disabled. Enabling writes or processes is a separate explicit policy
decision, not something the launcher does automatically.

On Unix, copy the example to `phoenix.toml`, configure the provider, export its
credential, and run `./start.sh`. A package is specific to the OS/architecture
on which the executable was built; do not run a Windows binary in Linux.

Keep only one backend process owning an embedded datastore. Do not run offline
maintenance or a second direct datastore client while that backend is active.
Use authenticated APIs for online operations.

## Upgrade and recovery

Do not overwrite a running installation or copy an open datastore as a backup.
Before an upgrade, obtain a verified backup using the supported datastore backup
procedure and rehearse restore into a fresh isolated target. Preserve the old
binary, configuration, data and rollback artifacts. Engine/schema downgrade
compatibility is not assumed. No live migration is performed by the build script.

## Containers

From the source repository root, both root Dockerfiles build the current Vite UI and the `phoenix` executable;
the runtime is non-root and includes its native TLS libraries. Compose uses
Linux host networking so Phoenix can remain loopback-bound. Ordinary bridge
port publishing cannot reach a listener bound to container loopback.

```sh
docker build -f Dockerfile.production -t phoenix:local .
docker compose up -d
```

Compose requires a reviewed configuration and `PHOENIX_API_KEY`. Its host-network
profile is for native Linux; Docker Desktop networking on Windows/macOS is not
certified by this profile. Internet exposure, TLS termination and trusted proxy
handling remain separate threat-reviewed deployment gates. Do not remove the
runtime's loopback guard merely to make a port mapping work.

Container build/startup and sustained service operation must be verified on the
release candidate. A local machine without a running Docker daemon cannot
provide that evidence.

`apps/frontend/Dockerfile` now exports Vite assets only. It is not a second API
or frontend server; the root production image owns the running same-origin UI.

## Continuous checks

`.github/workflows/production-verification.yml` declares Windows/Linux workspace,
frontend, packaging-contract and isolated browser checks, followed by Windows
release packaging and a Linux container build. It uses the tested Rust/Node
versions and the package-manager pin. No step deploys or publishes an image.
Fixture credentials and browser traces are not uploaded. A passing workflow is
foundation evidence, not a replacement for live-provider, complete storage
parity, populated upgrade/restore, load and operational release acceptance.
