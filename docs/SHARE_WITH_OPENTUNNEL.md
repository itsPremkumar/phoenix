# Share Phoenix publicly (free, optional)

This is an **optional** workflow. It does **not** change Phoenix code, defaults, or runtime behavior.
It only runs an external tunnel CLI to expose your already-running local Phoenix port.

## What was set up

- `scripts/share-tunnel.ps1` (shim) -> `powershell/share/share-tunnel.ps1` (unified, dynamic)
- `scripts/share-opentunnel.ps1` (shim) -> `powershell/share/share-opentunnel.ps1` (OpenTunnel-focused)

Both read the Phoenix port dynamically from `config/endpoints.json` / env (`PHOENIX_PORT`, `PHOENIX_SHARE_PORT`).

## Recommended on Windows (works now): Cloudflare Quick Tunnel

Free, no account, no domain, random `https://*.trycloudflare.com` URL.

```powershell
# check what is installed/running
./scripts/share-tunnel.ps1 -Action check

# start a public tunnel (foreground; Ctrl+C to stop)
./scripts/share-tunnel.ps1 -Action start -Provider cloudflared
```

Equivalent direct command (replace `<host>` and `<port>` with the values from `config/endpoints.json`):

```powershell
cloudflared tunnel --url http://<host>:<port>
```

> If `cloudflared` is not on PATH, the script also auto-detects `%USERPROFILE%\.local\bin\cloudflared.exe`.
> You can override with `CLOUDFLARED_BIN`.

## OpenTunnel (anomalyco / OpenCode team) — full end-to-end (configured)

OpenTunnel (`https://opentunnel.xyz`) is MIT/open source and free. On this Windows machine the native CLI is not available (no Windows release binary; `cargo install opentunnel-cli` fails on Windows in the tested release), so the setup uses the **official `@opentunnel/client` Node SDK** (cross-platform) via a helper script.

```powershell
# recommended on Windows (uses official OpenTunnel SDK, no domain/signup)
./scripts/start-opentunnel.ps1

# optional: custom port/name/self-hosted API
./scripts/start-opentunnel.ps1 -Port <port> -RouteName phoenix
$env:OPENTUNNEL_API='https://your-self-hosted-opentunnel'; ./scripts/start-opentunnel.ps1
```

What it does (dynamic/optional):
- reads Phoenix port from `config/endpoints.json` / env (`PHOENIX_SHARE_PORT` / `PHOENIX_PORT`)
- installs `@opentunnel/client` once into `%USERPROFILE%\.phoenix\tools\opentunnel-share` (outside repo)
- creates a real OpenTunnel public URL and keeps it running until Ctrl+C

Linux/macOS native CLI (also supported):

```bash
npm install -g opentunnel
opentunnel route add <port>
```

## Dynamic configuration (all optional)

Environment variables / params (no code changes):

- `PHOENIX_SHARE_PROVIDER` = `auto|opentunnel|cloudflared`
- `PHOENIX_SHARE_PORT` / `PHOENIX_PORT` = local port (default from `config/endpoints.json`)
- `PHOENIX_SHARE_HOST` / `PHOENIX_HOST` = local host (default `127.0.0.1`)
- `PHOENIX_SHARE_LOCAL_URL` = full local URL override
- `OPENTUNNEL_BIN` = opentunnel executable path/command
- `OPENTUNNEL_ROUTE_NAME` = optional named route (opentunnel)
- `CLOUDFLARED_BIN` = cloudflared executable path/command
- `PHOENIX_SHARE_AUTO_INSTALL` = `1`/`0` (auto-install missing CLI when possible)
- `PHOENIX_SHARE_INSTALL_METHOD` = `auto|npm|cargo|npx|winget|download`

## Security (important)

- A public tunnel means **anyone with the URL can access the exposed Phoenix UI/API**.
- Share only with trusted people, stop the tunnel when done (`Ctrl+C` for cloudflared quick tunnel).
- Enable Phoenix auth / restrict capabilities before public sharing.
- Do not expose secrets; keep `.env` private.

## Quick start (this machine)

```powershell
# 1) Start Phoenix (normal)
./scripts/dev-web.ps1

# 2) In another terminal, expose it publicly (free, no signup/domain)
./scripts/share-tunnel.ps1 -Action start -Provider cloudflared
```

Send the printed `https://....trycloudflare.com` URL to your friends.
