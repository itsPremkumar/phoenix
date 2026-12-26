# Phoenix Local Names

Optional friendly local domain names for Phoenix endpoints, so a container is
reached as `http://phoenix.kiri.localhost` instead of
`http://127.0.0.1:<phoenix port>` (see [`config/endpoints.json`](../../config/endpoints.json) for the default).

Nothing here is a default. When the feature is not used, `phoenix.toml`,
`config/endpoints.json`, `deploy/docker-compose.yml` and the application code
behave exactly as before.

## The URLs Phoenix uses

Endpoint values come from [`config/endpoints.json`](../../config/endpoints.json) (authoritative; read by `crates/kernel/phoenix-config/src/ports.rs`). The table below shows the **current defaults from that file** for convenience; do not treat the literals here as an independent source of truth.

| URL | Default (from `config/endpoints.json`) | Required? |
|---|---|---|
| Phoenix gateway / API / web UI | `http://<host>:<phoenix>` | **Yes.** It also serves the production frontend and the WebSocket routes. |
| SurrealDB | `ws://<host>:<surreal>` | **Yes, for the backend.** The only durable store. |
| Dev UI (Vite) | `http://<host>:<dev_ui>` | No. Development only; it proxies `/api` to the gateway. |
| Isolated test SurrealDB | `<host>:<test_surreal>` | No. DB-backed tests only. |
| OTLP collector | `http://<host>:<otlp>` | No. Trace export when configured. |
| Ollama | `http://<host>:<ollama>` | No. Local models only. |
| LM Studio | `http://<host>:<lm_studio>/v1` | No. Local models only. |
| vLLM | `http://<host>:<vllm>/v1` | No. Local models only. Shares the default SurrealDB port in the stock config, so both cannot run on the same port at the same time. |
| Peer gateway (example) | `http://host:<peer_hints>` | No. Entered when pairing peers. |
| `server.public_url` | unset | No. Needed for voice WebSockets, peer agent cards and origin checks. |
| OAuth callbacks | `http://localhost:1455/auth/callback` (Codex), `http://localhost:53692/callback` (Anthropic) | Transient, during sign-in only. |

One name is enough for the product: the gateway serves the API, the WebSockets
and the production frontend from the same origin.

**SurrealDB keeps its loopback endpoint.** `SurrealConfig` treats only
`localhost` or a literal loopback IP as loopback; a custom domain name would be
treated as non-loopback and require `wss://` plus credentials, and the managed
store sidecar only supervises loopback endpoints.

## Names Kiri gives a container

| Name | Example | Setup |
|---|---|---|
| `<container>.kiri.localhost` | `web.kiri.localhost` | None |
| `<container>.kiri.local` | `web.kiri.local` | Once: Settings → Domains → Local names (admin prompt) |
| `<service>.<project>.kiri.*` | `api.shop.kiri.localhost` | None, for Compose |
| `dev.kiri.domain` label | `api.myapp.kiri.localhost` | Add the label |

`dev.kiri.http.port` overrides which container port a name forwards to.
`kiri domains` shows or changes the router ports (default HTTP 80, HTTPS 443).

## Using it with Phoenix

Quick test without Compose:

```powershell
docker --context kiri run -d --name web nginx
# open http://web.kiri.localhost
```

With the optional Compose override (`deploy/docker-compose.local-names.yml`):

```powershell
$env:PHOENIX_LOCAL_NAME = 'phoenix'   # optional, comma-separate several names
$env:PHOENIX_PORT = (Get-Content config/endpoints.json -Raw | ConvertFrom-Json).phoenix
docker --context kiri compose -f deploy/docker-compose.yml `
  -f deploy/docker-compose.local-names.yml up -d
# open http://phoenix.kiri.localhost
```

The override hardcodes nothing:

| Variable | Default | Meaning |
|---|---|---|
| `PHOENIX_LOCAL_NAME` | `phoenix` | One name, or several comma-separated (`phoenix,api`). |
| `PHOENIX_PORT` | required | Container port the name forwards to; the same value the base file builds with, from `config/endpoints.json`. |

Without the second `-f`, the deployment is unchanged. The override only adds
labels read by Kiri's domain router; other engines ignore them.

Shorter names: enable `.kiri.local` once, then use
`http://phoenix.kiri.local`.

## Limits on Windows

- Container names are plain HTTP only; HTTPS for container names is macOS-only.
- Names work on this computer only. The router rejects other machines.
- Kiri on Windows is beta, and `deploy/docker-compose.yml` uses host networking,
  which is best-effort on Windows/WSL2 (see `docs/development/KIRI.md`).
  Verify on the machine instead of assuming.

## Not using Kiri

Plain Docker or no container keeps working with the numbered URLs. For a nicer
name, add one line to the hosts file (elevated):

```
# C:\Windows\System32\drivers\etc\hosts
127.0.0.1 phoenix.local
```

Then open `http://phoenix.local:<phoenix port>` (default from `config/endpoints.json`) - the port remains. Port-less names on
non-Kiri engines need a reverse proxy, which this feature does not install.

## Verify

```powershell
curl.exe -I http://web.kiri.localhost
kiri doctor
docker --context kiri compose -f deploy/docker-compose.yml `
  -f deploy/docker-compose.local-names.yml config --quiet
```

## Removing it

Stop passing the override file. If `.kiri.local` was enabled,
`kiri setup --uninstall` removes the DNS rule (Kiri asks for approval).
