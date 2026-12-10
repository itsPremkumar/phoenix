# Kiri as an optional container engine (Windows)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Docker Desktop stays installed and remains the default. Kiri is an **additional**
engine you can opt into for Phoenix; nothing here deletes or reconfigures Docker.

Kiri implements the Docker Engine API, so `Dockerfile.production`, Compose, buildx
and the `docker` CLI are unchanged. Only the CLI context switches.

## Current state on this machine (checked 2026-11-28)

| Item | State |
|---|---|
| WSL 2 | Installed; `docker-desktop`, `OpenClawGateway`, `kiri-exp` (all stopped) |
| Docker contexts | `desktop-linux` (active), `kiri`, `kiri-exp` |
| Kiri daemon | **Not running** (`npipe:////./pipe/kiri` is missing) |
| Kiri CLI on Windows | **Not on PATH** |
| Kiri inside WSL | `/usr/local/bin/kiri` exists in the `kiri-exp` Alpine 3.24 distro |
| Prior setup | Experimental, from 2026-11-19/20 (`%LOCALAPPDATA%\Kiri\kiri-win.log`) |

The experimental setup left the contexts behind but is incomplete. Finish it with
the official installer below, or just remove the two stale contexts if you decide
not to use Kiri.

## 1. Finish the Kiri install

Installer: **Kiri 0.2.2, x86-64** (the signed-tag release; Windows installers are
**not code-signed yet**, so Windows will show a confirmation prompt).

```powershell
$url  = 'https://github.com/libracoder/kiri/releases/download/v0.2.2/Kiri-0.2.2-x86_64.msi'
$out  = Join-Path $env:USERPROFILE 'Downloads\Kiri-0.2.2-x86_64.msi'
$sha  = '647128f8ca4831020da683f4301f16238d3417bc01519def687073e036271ca8'
Invoke-WebRequest -Uri $url -OutFile $out
if ((Get-FileHash $out -Algorithm SHA256).Hash.ToLower() -ne $sha) {
    throw 'SHA-256 mismatch; do not run the installer.'
}
Start-Process $out
```

If you are on ARM, use `Kiri-0.2.2-arm64.msi` instead (SHA-256:
`6f759006c63a8be1d370b234062bf496b2799560a8f23c10f60eeaff2320dcd7`).

The first launch sets up the `kiri` context, WSL distro and the CLI tools. Accept
the SmartScreen warning because the MSI is not signed. **Do not uninstall Docker
Desktop** — Kiri deliberately does not take over the `docker` CLI on PATH.

Optional: in the Kiri window, **Settings → Import** to copy images, volumes and
containers from Docker Desktop.

## 2. Use either engine

`powershell/runtime/container-engine.ps1` is the project wrapper:

```powershell
./powershell/runtime/container-engine.ps1 status                 # both engines + WSL state
./powershell/runtime/container-engine.ps1 use    -Engine kiri     # opt into Kiri
./powershell/runtime/container-engine.ps1 doctor -Engine kiri     # pull + run smoke test
./powershell/runtime/container-engine.ps1 build  -Engine kiri
./powershell/runtime/container-engine.ps1 up     -Engine kiri
./powershell/runtime/container-engine.ps1 down   -Engine kiri
./powershell/runtime/container-engine.ps1 use    -Engine docker   # back to Docker Desktop
```

Equivalent raw commands, if you prefer not to use the wrapper:

```powershell
docker context use kiri
docker --context kiri run --rm alpine echo hello
docker --context kiri build --pull -f deploy/Dockerfile.production -t phoenix:kiri .
$env:PHOENIX_API_KEY = '<your key>'
docker --context kiri compose -f deploy/docker-compose.yml up -d
docker context use desktop-linux
```

## 3. Accept or reject

Run Phoenix on Kiri for a week, then judge on these (not on benchmarks):

- [ ] `build` completes with the pinned Node/Rust/Debian images.
- [ ] `up` starts a healthy container; `http://localhost:8181` works from PowerShell
      (`network_mode: host` + WSL2 is the riskiest part).
- [ ] The config and workspace bind mounts read/write correctly.
- [ ] `logs`, `exec` and `restart` work as expected.
- [ ] A `wsl --shutdown` + restart recovers without reinstalling anything.

If any fail, switch back with `-Engine docker`. Nothing is lost.

## 4. Boundaries

- **Do not** use Kiri as a sandbox for the agent's `shell_exec`; it offers ordinary
  namespaces on a shared kernel, not a stronger boundary than Docker.
- **Do not** use Kiri for CI or production hosting yet: it is beta, ~3 weeks old,
  and an engine restart stops every container.
- **Do not** migrate `hermes-agent/` — it is a separate upstream project with its
  own published images and multi-arch release pipeline.
- Kiri needs WSL2 on Windows; switching engines does not remove that requirement.

## 5. Separate pre-existing issue

The Docker build files were moved to `deploy/` but several scripts still reference
repo-root paths, so the container verification job and packaging tests are already
broken on **both** engines:

- `.github/workflows/production-verification.yml` → `docker build -f Dockerfile.production .`
- `scripts/production-build.test.mjs` → reads root `Dockerfile*`, `.dockerignore`, `docker-compose.yml`
- `scripts/package-production.mjs` → fingerprints the same root paths and a
  nonexistent `docs/implementation/PRODUCTION_PACKAGING.md`

Fixing that is a separate change; it is not caused by adding Kiri.

## References

- Full research: [KIRI_RESEARCH_REPORT.md](KIRI_RESEARCH_REPORT.md)
- https://runkiri.com/windows/ · https://github.com/libracoder/kiri · https://docs.runkiri.com
