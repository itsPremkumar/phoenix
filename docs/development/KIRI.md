# Kiri container engine

[Kiri](https://runkiri.com) is a Docker-Engine-API-compatible container runtime
written in Rust (Apache-2.0). On Windows it runs the engine inside WSL2 and
serves the Docker API on `\\.\pipe\kiri` as the `kiri` Docker context. On macOS
it runs one lightweight Linux VM; on Linux it runs directly on the host kernel.

The project keeps Docker Desktop as the default engine and makes Kiri opt-in.

## Driving either engine

`powershell/runtime/container-engine.ps1` is the project entry point:

```powershell
./powershell/runtime/container-engine.ps1 status            # contexts and WSL state
./powershell/runtime/container-engine.ps1 use -Engine kiri  # switch the active context
./powershell/runtime/container-engine.ps1 doctor -Engine kiri
./powershell/runtime/container-engine.ps1 build -Engine kiri
./powershell/runtime/container-engine.ps1 up -Engine kiri
./powershell/runtime/container-engine.ps1 down -Engine kiri
./powershell/runtime/container-engine.ps1 use -Engine docker # back to Docker Desktop
```

The script passes `--context kiri` or `--context desktop-linux` explicitly, so
the machine-wide default context does not have to change. Keep Docker Desktop
stopped while using Kiri on a memory-constrained machine.

Builds have their own switch: `kiri build-with kiri` makes plain
`docker build` / `docker compose build` use Kiri's BuildKit regardless of the
active context; `kiri build-with docker` restores Docker Desktop's builder.
`kiri build-with` with no argument prints the current choice.

## Updating Kiri

Releases: <https://runkiri.com/releases/>. On Windows the update feed is
`https://download.runkiri.com/latest-windows-x86_64.json`, which publishes the
version, MSI URL and SHA-256. Install the MSI over the existing copy, then:

```powershell
kiri engine restart
docker --context kiri version   # the Kiri component shows the new version
```

An upgrade stops the Kiri engine (the `kiri` WSL distribution). `kiri engine
start` brings it back. A stale Windows bridge can keep reporting the previous
version until the engine is restarted, so always verify with `docker --context
kiri version` instead of trusting the installer alone.

## Container builds

Both Dockerfiles copy `config/` because `frontend/vite.config.ts` reads
`config/endpoints.json` at build time.

```powershell
# frontend assets only (fast gate)
docker --context kiri build -f deploy/Dockerfile.frontend `
  --build-arg BUN_VERSION=<config/versions.json bun> -t phoenix-frontend-assets:local .

# full Phoenix image (frontend + Rust backend, phoenix:local)
./powershell/runtime/container-engine.ps1 build -Engine kiri
```

## Runtime contract

The runtime image stages the same six `config/` authority files the production
package does (`scripts/packaging/package-production.mjs`): `models.toml`,
`providers.toml`, the operator template, the generated model catalog and
pricing, and `catalogs/voice_models.json`. The service binds loopback only;
`docs/implementation/PRODUCTION_PACKAGING.md` covers the external SurrealDB
endpoint rules (`ws://` for loopback, `wss://` plus a username otherwise).

## Known limits

- Kiri on Windows is beta and runs Linux containers only (inside WSL2).
- `deploy/docker-compose.yml` is a native-Linux deployment profile
  (`network_mode: host`); Windows/WSL2 networking is best-effort, not certified.
- One platform per build; `--add-host name:host-gateway` fails with the
  `docker-container` BuildKit driver; SMB/CIFS volumes are not supported yet.
- On Linux, membership of the `kiri` group is root-equivalent, exactly like the
  `docker` group.

## Local names

Container names can replace port numbers in the browser, optionally. See
[LOCAL_NAMES.md](LOCAL_NAMES.md) for the URL map, the Windows limits and the
non-Kiri fallback.

## Sharing a port

Kiri Share publishes a local port at a public HTTPS address such as
`https://web-4k2x.runkiri.cloud`. It needs a free Kiri Cloud account (GitHub
device sign-in) and each plan sets concurrent links, speed and monthly
transfer; `kiri share status` shows yours. The local names above stay private
to this computer; sharing is the only way another machine can reach them.

The optional script action (nothing runs it by default):

```powershell
./powershell/runtime/container-engine.ps1 share -Auth '<passcode>'
./powershell/runtime/container-engine.ps1 share -Port <port> -NoAuth
```

- `-Port` defaults to the Phoenix port in `config/endpoints.json`.
- `-Auth` defaults to `PHOENIX_SHARE_AUTH`; `-Name` to `PHOENIX_SHARE_NAME`.
- Without `-Auth` the action refuses unless `-NoAuth` is passed, because the
  URL is public.
- It shares an already-running service; it never starts, stops or rebuilds one.
  `Ctrl+C` ends the share.

For both providers in one place, use `powershell/runtime/share-frontend.ps1`
(also opt-in; `-WhatIf` shows what would run):

```powershell
./powershell/runtime/share-frontend.ps1 -Provider kiri -Auth '<passcode>'
./powershell/runtime/share-frontend.ps1 -Provider cloudflare -Port <port>
```

- `-Provider` defaults to `PHOENIX_SHARE_PROVIDER`, then `kiri`.
- `cloudflare` starts a Quick Tunnel with an already installed `cloudflared`
  (`CLOUDFLARED_PATH` or `-CloudflaredPath`); it never downloads binaries.
- `-DurationSeconds` stops automatically instead of waiting for `Ctrl+C`.

For private sharing with people you choose (full agent control, tailnet only),
see [DELEGATED_ACCESS.md](DELEGATED_ACCESS.md).


Manual equivalent:

```powershell
kiri share login
kiri share status
kiri share 8181 --auth <passcode>   # default phoenix port; see config/endpoints.json
kiri share 8181 phoenix             # ask for phoenix.runkiri.cloud
```

On Windows the CLI takes a port or `host:port`; containers can be shared from
Kiri's window. Disconnect when finished.

Anyone with the address can open a share. Use `--auth`, keep Phoenix's
`[server] api_token` set, and treat internet exposure as the separate
threat-reviewed gate described in `docs/implementation/PRODUCTION_PACKAGING.md`.
For a one-off link with no account at all, Cloudflare's Quick Tunnel is the
free alternative: `cloudflared tunnel --url http://127.0.0.1:8181` (default phoenix port from `config/endpoints.json`).

`powershell/runtime/public-access.ps1` diagnoses whether a public link is
possible (public IPv4, CGNAT evidence, IPv6, firewall, router, UPnP) and can run
a temporary inbound port test with `-LiveTest -AllowFirewallChange` (elevated;
the listener and firewall rule are always removed afterwards).
