# Kiri — Deep Research Report (as an alternative to Docker)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Researched:** 2026-11-17
**Sources:** runkiri.com, docs.runkiri.com, github.com/libracoder/kiri,
computingforgeeks.com, betterstack.com, samcodeman.com, phamnam.me, ic.work,
lockergnome.com, mrplanb.com, Hacker News discussion summaries.

---

## 1. What Kiri is

**Kiri** is a small, fast container runtime written in **Rust**, positioned as a
replacement for Docker Desktop / OrbStack. It serves the **Docker Engine API**, so
the `docker` CLI, Docker Compose, and buildx work unchanged — your Dockerfiles,
`compose.yaml`, scripts, images, volumes and `docker login` all carry over.

| Fact | Detail |
|---|---|
| Name | From Igbo **ntakịrị**, "small" |
| License | **Apache-2.0** on GitHub (some marketing pages say "Apache-2.0 or MIT" — inconsistent; treat Apache-2.0 as authoritative) |
| Author | Credited as "the Kiri contributors"; GitHub account `libracoder`, author named as Precious Okwu in Kiri's own blog. Effectively anonymous/very new project. |
| Repository | `github.com/libracoder/kiri` — created **2026-11-02**, ~106 commits, very fast star growth (3,776 → 6,472 in a day) |
| Current version | **0.2.1** (beta) as of 2026-11-16; releases 0.2.0 and 0.2.1 landed 5 days apart |
| Host binary size | ~2.2 MB; guest agent ~900 KB; custom guest kernel ~10 MB |
| Maturity | **~14 days old**, ~103 open issues at time of research — **beta, not production** |

---

## 2. Architecture — the core idea

### 2.1 The traditional Docker Desktop stack (5 hops)
```
docker CLI → dockerd → containerd → containerd-shim (one per container) → runc → container
```
Each hop adds latency and memory. A shim process stays alive for every running
container: Kiri cites 143 containers consuming **1.13 GB** in shims on their test Mac.

### 2.2 Kiri's stack (1 hop)
```
docker CLI ─┐
compose ────┼─ Docker Engine API ─► kiri daemon ──vsock──► guest agent (PID 1) ──clone3──► container
buildx ─────┤
kiri UI ────┘
```

Two Rust programs:
- **`kiri daemon`** — serves the Engine API on `~/.kiri/run/docker.sock` (Mac),
  `/run/kiri/docker.sock` (Linux), or via `kiri-win.exe` named pipe `\\.\pipe\kiri`
  (Windows). Owns the VM, pulls/pushes images, keeps container records.
- **`kiri-init`** — a small static Rust binary that is **PID 1** inside the VM (or an
  ordinary root process on Linux). A single-threaded `poll()` loop serves the daemon,
  reaps children, forwards output, relays ports, answers DNS, does DHCP.

**No dockerd, no containerd, no shims, no runc.** Containers are created with **one
`clone3` call** straight into new namespaces and the container's cgroup
(`CLONE_INTO_CGROUP`). The child mounts overlayfs, calls `pivot_root`, drops
capabilities, installs a seccomp filter, then runs the command. Network is set up
with hand-written rtnetlink and nf_tables messages.

**Key consequence:** every container process is a direct child of the agent — no
per-container process remains on the Mac or in the VM.

### 2.3 The daemon↔agent channel
A small binary protocol over **vsock**: each frame is a length, a kind, and a payload.
Image layers travel as raw bytes after a short header. Median round trip **~31 µs**.

### 2.4 Platform shells
| Platform | How a Linux kernel is provided |
|---|---|
| **macOS 14+** (Apple silicon *and* Intel — see note) | One small VM via Apple's Virtualization.framework. Custom ~10 MB kernel from `allnoconfig` with two patches (virtio-pci reset, large TCP packets). Boots in **112 ms**. One vsock device, virtio network on Apple NAT, 64 GiB sparse ext4 data disk, two virtiofs shares (Mac files + Rosetta). amd64 images via Rosetta. |
| **Linux** | **No VM.** Same daemon + agent run on the host kernel as systemd service `kiri.service`; vsock ports become Unix sockets. `.deb`/`.rpm` for x86-64 and ARM, static binaries. |
| **Windows 10/11 (beta)** | Linux build runs in a WSL2 distro (Kiri Linux ~15 MB, or Ubuntu 26.04). `kiri-win.exe` serves `npipe:////./pipe/kiri` and bridges to WSL via one long-lived `wsl.exe -u root -- kiri bridge`. No admin rights, per-user install to `%LOCALAPPDATA%\Kiri`. No change to WSL/Windows network settings. |

> Note: early comparison tables said "Apple silicon only" but the current official FAQ
> and docs state **Intel Macs are supported** too (macOS 14+). Treat the FAQ as current.

---

## 3. Performance (vendor-reported, mostly unverified)

### 3.1 Mac, Apple silicon, 2 CPUs / 8 GB, warm images, medians (2026-11-02, v0.1.13)
| Measurement | Kiri | Docker Desktop | OrbStack | Colima |
|---|---|---|---|---|
| `docker run --rm alpine true` | **22 ms** | 178 ms | 279 ms | 152 ms |
| `docker exec … true` | **15.7 ms** | 47.7 ms | 32.5 ms | 36.8 ms |
| Container lifecycle via API | **3.1 ms** | 163 ms | 238 ms | 88 ms |
| Containers started / sec | **88.9** | 11.4 | 8.2 | 12.9 |
| 200 MB out of container | **223 MB/s** | 45 MB/s | 87 MB/s | 63 MB/s |
| 1 GB bind-mount read | 1,724 MB/s | 1,354 MB/s | **3,240 MB/s** | **5,235 MB/s** |

### 3.2 Linux, Ubuntu 26.04, 2 vCPU (v0.2.1, independent test by ComputingForGeeks)
| Measurement | Kiri | Docker CE 29.9.3 | Podman 5.7.0 | containerd 2.2.2 |
|---|---|---|---|---|
| warm `run --rm alpine true`, mean 20 | **69.5 ms** | 349.2 ms | 169.0 ms | 155.4 ms |
| cold start, median 5 | **341 ms** | 767 ms | 513 ms | 551 ms |
| `compose up -d` nginx+redis | **175 ms** | 708 ms | 938 ms | n/a |
| image build `--no-cache` | 2,035 ms | 1,953 ms | **1,674 ms** | n/a |
| Engine memory idle | **3.6 MB** | 137.3 MB | no daemon | 44.2 MB |
| Engine memory, 1 nginx container | **5.4 MB** | 151.1 MB | 2.5 MB conmon + 17 MB pasta | 57.0 MB |
| After 3 builds | 82.0 MB (72.4 is buildkitd) | 160.4 MB | no daemon | n/a |

### 3.3 Windows (beta, v0.0.1, 2025-10-25)
`docker run --rm alpine true`: **78 ms** Kiri vs **491 ms** Docker Desktop.
200 MB out of container: **255 MB/s** vs 40 MB/s.

### 3.4 Honest caveats about the numbers
- Almost all headline figures are **vendor self-reported on one Mac**, without independent verification.
- The "8×" is `docker run` start latency for a trivial `alpine true` — it measures
  setup/teardown, **not workload speed**.
- The 1 GB bind-mount read shows Kiri is **3× slower than Colima** and roughly 2× slower than OrbStack. Kiri wins short-lived operations, loses heavy file I/O.
- One analysis notes the API-path `3.1 ms` number used `--network none`, skipping network namespace/bridge setup, while the `22 ms` CLI number used the default bridge — not like-for-like.
- Marketing pages contained **placeholder sample charts** and inconsistent numbers (22 ms on homepage, 14.15 ms on Mac page, 18 ms in an HN title).
- Independent Linux tests **confirm** the large start-time and memory advantages.

---

## 4. Features beyond "run containers"

| Area | What Kiri provides |
|---|---|
| Containers | run (`--rm`, `-d`, `-it`, `-e`, `-u`, `-w`, `--name`, `--restart`, `--entrypoint`), exec, logs, attach, stop, kill, restart, rm, wait, rename, pause/unpause, update, stats, top, diff, export, commit, cp (both ways), prune. State survives daemon restart. |
| Compose | up, down, ps, logs, exec, multiple networks, events. Compose projects grouped in the window. |
| Builds | `docker build` via BuildKit running in a Kiri container; Builds view; per-image vulnerability scan. amd64 build steps on Apple silicon via Rosetta. |
| Resource limits | `--memory`, `--cpus`, `--cpu-shares`, `--pids-limit`, `--shm-size` |
| Security flags | Docker default capabilities, default seccomp filter, `--cap-add/--cap-drop`, `--privileged`, `--read-only`, `--security-opt seccomp=unconfined` / `no-new-privileges` |
| Networks | default bridge (`kiri0`, 172.17.0.0/16), user bridge networks with embedded DNS by name/alias, `--network host`, `none`, `container:<name>`, `-p` TCP+UDP, `host.docker.internal` |
| **Domain names** | every container answers at `<name>.kiri.localhost` (zero setup) or `<name>.kiri.local` (one-time admin password). Compose: `<service>.<project>.kiri.local`. `dev.kiri.domain` label for custom names. No `-p` needed — router reads Host header and relays by container name. |
| **HTTPS** | Kiri runs its own narrow certificate authority in `~/.kiri/tls`; per-name certs signed on demand (SNI), 390-day validity. Trust added to macOS login keychain for websites only. Container still sees plain HTTP. |
| **Kiri Share** | public HTTPS address on `runkiri.cloud` for any container, port, or K8s service. Outbound encrypted tunnel to `edge.runkiri.com:443`; nothing listens locally; no router config. GitHub sign-in, reserve names (`myapp.runkiri.cloud`), live request log, auto-reconnect, first-visit warning page. ~4.8 GB/month allowance shown in examples. **This is the "free ngrok alternative" in the GitHub description.** |
| Kubernetes | `kiri k8s start` → single-node k3s in ~20 s as the `kiri` kubectl context; kind also works. LoadBalancer services on localhost. |
| Linux machines | `kiri machine create dev --distro ubuntu` — long-running VM with your user, sudo, and Mac folders at the same paths. Distros: Ubuntu, Debian, Alpine, Fedora, Arch, Rocky, openSUSE; `--systemd` option. |
| Memory/sleep | VM sleeps after 60 s idle, wakes in ~0.15 s; memory balloon returns unused RAM while running. Daemon ~9–15 MB. No idle sleep on Linux (no VM). |
| UI | Native window (Win32/WebView2 on Windows, native on Mac), not Electron. 38 languages. Per-container logs, shell, files. Built-in terminal with tabs/splits (v0.1.18). Container files in Finder at `~/Kiri`. |
| Migration | `kiri import desktop-linux` copies images, volumes, containers from Docker Desktop or OrbStack. `docker context use kiri` / `desktop-linux` to switch. `kiri import --list` to preview. |
| Security hygiene | v0.1.17 strips credentials, tokens, PEM keys, URL passwords from diagnostic logs before crash reports. v0.1.14: no downloads until first use. Updates verify SHA-256 and signature. |

---

## 5. Installation and switching

```bash
# Mac / Linux
curl -fsSL runkiri.com/install.sh | bash

# Linux packages: .deb / .rpm from runkiri.com/releases
# Windows: Kiri-<version>-x86_64.msi or -arm64.msi (per-user, no admin)

# After first launch, a "kiri" docker context is created:
docker context use kiri          # switch to Kiri
docker --context kiri run --rm alpine echo hello
docker context use desktop-linux # switch back

# Commands can also be typed as kiri commands (always target Kiri):
kiri run, kiri ps, kiri compose up

# Bring your stuff over:
kiri import desktop-linux --list
kiri import desktop-linux

# Tools that only look at /var/run/docker.sock:
export DOCKER_HOST=unix://$HOME/.kiri/run/docker.sock
```

Kiri does **not** replace `/usr/local/bin/docker` while Docker Desktop is installed.
On Linux, `kiri.service` links `/var/run/docker.sock` to `/run/kiri/docker.sock` only
when nothing else owns that path; Docker's engine reclaims it when running.

---

## 6. Limitations and known issues (as of 0.2.1)

### Explicitly unsupported / refused with "Kiri does not support … yet"
- Network drivers other than `bridge`, `host`, `none`, `container:<name>` and custom bridges
- IPv6 networks
- GPUs (`--gpus`)
- Mount types other than bind, volume, tmpfs
- Not a **CRI runtime** — a kubelet cannot use it as a Kubernetes node runtime; `kiri k8s` is a k3s cluster running *inside* a container, using containerd internally
- `docker build --add-host name:host-gateway` with BuildKit fails (buildx refuses `host-gateway` for non-built-in builders). Workarounds: use gateway IP directly (172.18.0.1 Windows/Linux, 198.19.248.254 Mac) or `DOCKER_BUILDKIT=0`.
- USB device attached to a container on Mac is detached when the Mac sleeps (reattached on wake; use `caffeinate -s` for long jobs)

### Independent Linux findings (ComputingForGeeks, 0.2.1)
- Service does **not start** after install (disabled until `kiri host-access` is run)
- Full RPM needs EPEL on Rocky Linux
- Containers run **unconfined under SELinux**; `:Z` ignored; `docker info` shows only `cgroupns` under Security Options
- A host also running Docker CE **silently drops Kiri container traffic** until two iptables rules are added (issue #261, no maintainer reply)
- Image builds lose to Podman (external BuildKit container)
- Upgrade requires engine restart, which stops every container
- Package repository mentioned in release notes but missing from setup docs
- `com.docker.network.bridge.enable_icc=false` is accepted but **not enforced** (issue #213)
- `userns-remap` / user namespace remap **not available** — root in container is root on host kernel
- `--cgroup-parent` not honoured; bridge name option ignored (issue #213)
- Masquerade follows the default route read once at engine start

### Project-level maturity signals
- ~14 days old, ~103 open issues, anonymous author, incomplete docs
- Inconsistent license claims (Apache-2.0 vs "Apache-2.0 or MIT")
- Windows installers **not code-signed** yet (Windows asks for confirmation)
- Benchmark numbers inconsistent across pages; sample placeholder charts
- Hacker News post flagged for suspected leftover AI-generation instructions
- No published threat model, security model, or hardening doc

---

## 7. Security analysis — important for AI agents

Kiri's own docs and independent reviewers agree: **Kiri is not a sandbox for untrusted code.**

Boundaries that exist:
- Standard Linux namespaces + cgroups + capabilities + seccomp filter (Docker defaults)
- On Mac: one VM separates all containers from macOS
- `--privileged` and `seccomp=unconfined` still cannot open `AF_VSOCK` sockets or
  `io_uring_setup/enter/register` — these are refused outright because vsock is not
  namespaced and io_uring could bypass the syscall filter. Containers therefore cannot
  dial the Mac side directly (host.docker.internal relay, SSH agent, control channel).
- Daemon runs as the user, not root; socket mode 0600; CA key 0600 in a 0700 folder.

What **does not** exist:
- No per-container VM, no gVisor-style user-space kernel
- On Linux, all containers share the **host's own kernel** (direct `clone3`)
- On Mac, all containers share **one VM** — separated from each other only by namespaces/cgroups
- No user namespaces / userns-remap, no published seccomp/AppArmor profile reporting
- No SELinux confinement on Linux
- Features that widen attack surface if handed to an autonomous agent: Kiri Share
  (public HTTPS tunnel, started from window or `kiri share web`), local CA,
  `kiri machine create` giving user account + sudo + Mac folders at same paths,
  SSH agent forwarding to containers that mount the socket.

**Verdict:** fine for developer laptops and CI runners running trusted workloads;
**not** for sandboxing hostile AI-generated code. For that, use a microVM
(Firecracker/Kata), gVisor, or a properly confined container runtime.

---

## 8. Critical reception summary

Positive:
- Genuinely impressive engineering: a 2.2 MB Rust daemon replacing a 5-process chain,
  verified large memory savings (3.6 MB vs 137 MB idle) and fast starts on Linux too.
- Free at any company size, Apache-2.0, cross-platform, familiar CLI.
- Fast feature cadence (0.2.0 → 0.2.1 in 5 days; terminal, sub-1024 ports, nftables
  support added in 0.1.18).

Negative:
- "Speed" is a narrow microbenchmark win; heavy bind-mount I/O is 3× slower than Colima.
- Rewriting the Engine API from scratch risks a long tail of compatibility gaps;
  OrbStack/Colima run the real Docker engine and inherit 10 years of edge cases.
- Not production-ready; not for teams/CI-as-infrastructure yet; not a CRI runtime.
- Marketing inconsistencies and an anonymous author reduce trust.

Recommended use today: developer workstation, personal laptop, try alongside Docker
Desktop with `docker context use kiri`. Wait for maturity before team/production use.

---

## 9. Relevance to the Phoenix project

- Kiri is a **Docker Desktop replacement**, not a Rust build tool. It does **not**
  solve Phoenix's compile/link problem — that is LLVM + 5.9 GB RAM + `-j 1`.
- It could matter if Phoenix were packaged into a container for development or CI:
  Kiri could run that container with less overhead than Docker Desktop, and Kiri Share
  could expose the Phoenix Web UI on :8181 publicly via `kiri share 8181` (a free
  ngrok-style alternative). But Phoenix currently has no Dockerfile in the repo root,
  and the agent needs SurrealDB 4.0.1 at :8000 — both would have to be containerized.
- **Do not use Kiri as a sandbox for the Phoenix agent's `shell_exec` tool** — the
  agent executes model-generated commands, and Kiri's boundary is ordinary namespaces
  on a shared kernel. The project's own `process_sandbox = "trusted_local"` setting
  is the honest description of that trust model; Kiri would not upgrade it.

---

## 10. Sources (key URLs)

- https://runkiri.com/ — homepage, benchmarks, share, windows, docker-for-mac
- https://docs.runkiri.com/ — docs: how-it-works, security, features, linux, windows, share, domains, https, cli, faq, quick-start, compare/docker-desktop
- https://github.com/libracoder/kiri — source, README, features.md, releases, issues #213/#261
- https://computingforgeeks.com/install-kiri-container-engine-linux/ — independent Linux install + benchmarks + problems
- https://betterstack.com/community/guides/scaling-docker/kiri-container-runtime/ — architecture overview
- https://www.samcodeman.com/writing/kiri-container-runtime-22-ms-isolation-like-runc — isolation critique, "not a sandbox for AI agents"
- https://phamnam.me/en/posts/kiri-runtime-container-rust-thay-docker-desktop — maturity/limits review
- https://www.ic.work/article/kiri-0-2-0-docker-desktop-alternative-22ms-benchmark-reality — benchmark criticism, bind-mount I/O, marketing inconsistencies
- https://lockergnome.com/kiri-docker-compatible-vm-sleeps-sixty-seconds — sleep behavior, anonymous author
- https://www.mrplanb.com/blog/kiri-container-runtime-docker-desktop-alternative — homelab perspective, release history
- https://github.com/libracoder/kiri-bench — benchmark suite and methodology notes
