# Container Pipeline: Full Correction & Optimization Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Phoenix's container path fully correct and optimized: the Linux production image builds end to end, the runtime image ships the authority files the binary actually reads, rebuilds are cached, the engine tooling is portable, and the deployment constraints (loopback bind, external SurrealDB, Windows/WSL2) are documented and tested.

**Architecture:** Four phases on one shared engine (Kiri 0.3.3 on this machine, Docker Desktop preserved as default): (A) correctness of the image and its contract tests, (B) BuildKit cache mounts, (C) engine tooling, (D) deployment wiring, CI and evidence. Every task ends with a command whose exit code is the gate.

**Tech Stack:** Docker Engine API (Kiri 0.3.3 / Docker Desktop), BuildKit + buildx, Rust 1.99.1, Bun 1.5.0, Node 24.21.0, SurrealDB 4.1.0 (external), PowerShell, GitHub Actions.

**Spec:** No separate spec file. This plan implements the 2026-12-19 container analysis of this repository plus `docs/development/KIRI.md`; runtime requirements come from the frontend locator, serve-path, and SurrealDB configuration investigations recorded in the Review Focus.

## Global Constraints

- External SurrealDB only. Never add `kv-mem`, `kv-surrealkv`, `embedded-db` or any embedded storage feature to a manifest, feature flag or test.
- Single pin authority: `config/versions.json` (Rust 1.99.1, Bun 1.5.0, Node 24.21.0, SurrealDB 4.1.0) and `config/endpoints.json`. Never duplicate a pin.
- No lint suppressions, unsafe shortcuts, skipped/weakened tests, or excluded production paths (AGENTS.md forbidden-constructs table).
- Preserve the existing uncommitted work (355 modified files at plan time). Each task touches only the files it names.
- No commit or push without explicit operator authorization. When authorized, one commit per task.
- Kiri stays opt-in; `desktop-linux` remains the default Docker context.
- `deploy/docker-compose.yml` is a native-Linux profile. Windows/WSL2 results are best-effort and must be labeled as such, never claimed certified.
- Gates: `node --test scripts/packaging/production-build.test.mjs scripts/packaging/package-production.test.mjs`; `docker --context kiri compose -f deploy/docker-compose.yml config --quiet`; `docker --context kiri build ...`; container run smoke tests.
- Every claim in the final report needs its exact command and exit code.

## Review Focus

The failure modes most likely to bite, each pinned by a test in the owning task:

1. A runtime config authority missing from the image → service starts and then loses model/provider/voice configuration.
2. A non-loopback SurrealDB endpoint rejected at boot (requires `wss://` + username) → `phoenix serve` aborts after retries.
3. A target cache mount hiding the built binary from the final `COPY --from=builder` → image build fails in the runtime stage.
4. Read-only rootfs without a writable state home → fatal sidecar marker write.
5. The frontend stage duplicated in two Dockerfiles drifting again.

---

## Phase A - Correctness

### Task 1: Vendor bubblewrap and unblock the Linux build

**Files:**
- Create: `crates/platform/security/vendor/bubblewrap/` (upstream src tree, `COPYING`, `VENDOR.md`)
- Modify: `deploy/Dockerfile.production` (builder apt line)
- Test: `scripts/packaging/production-build.test.mjs`

**Interfaces:**
- Consumes: the Kiri `kiri` context at 0.3.3; `phoenix-security/build.rs` resolving `../vendor/bubblewrap` or `CODEX_BWRAP_SOURCE_DIR`.
- Produces: a builder stage that can compile and link the `bwrap` helper (`cfg(bwrap_available)`), and a `phoenix:verification` image.

- [ ] Fetch the newest stable upstream bubblewrap tag (`git ls-remote --tags https://github.com/containers/bubblewrap`), vendor its full `src/` tree plus `COPYING`, and write `VENDOR.md` with upstream URL, tag, commit SHA and licence (LGPL-2.0-or-later). Do not guess a tag.
- [ ] Add `libcap-dev` to the builder `apt-get install` line (the build script probes `libcap` through pkg-config).
- [ ] Extend the entrypoint contract test: assert `bubblewrap.c`, `bind-mount.c`, `network.c`, `utils.c` exist under the vendor dir, and that the root `.dockerignore` keeps `crates/platform/security/vendor/bubblewrap/bubblewrap.c` in context.
- [ ] Run the packaging tests.
  Run: `node --test scripts/packaging/production-build.test.mjs scripts/packaging/package-production.test.mjs`
  Expected: all tests pass.
- [ ] Build the image.
  Run: `docker --context kiri build --build-arg BUN_VERSION=1.5.0 --build-arg RUST_VERSION=1.99.1 --build-arg PHOENIX_PORT=8181 -f deploy/Dockerfile.production -t phoenix:verification .`
  Expected: exit 0. If a new blocker appears, record it verbatim and fix it as its own numbered sub-task before continuing.
- [ ] Smoke the artifact.
  Run: `docker --context kiri run --rm --entrypoint phoenix phoenix:verification --version`
  Expected: exit 0, version printed.

### Task 2: Stage the runtime authority files beside the binary

**Files:**
- Modify: `deploy/Dockerfile.production` (runtime stage)
- Test: `scripts/packaging/production-build.test.mjs`

**Interfaces:**
- Consumes: the six files `scripts/packaging/package-production.mjs` stages: `config/models.toml`, `config/providers.toml`, `config/generated/model-catalog.json`, `config/generated/model-pricing.json`, `config/operator/models.example.toml`, `config/catalogs/voice_models.json`.
- Produces: `/usr/local/bin/config/...` in the runtime image, matching the reader contract (`phoenix-config` locator searches `config/` beside the exe; `phoenix-voice` reads `config/catalogs/voice_models.json`).

- [ ] Add six `COPY --from=builder` lines after the binary copy, preserving the layout (`config/`, `config/generated/`, `config/operator/`, `config/catalogs/`), each into `/usr/local/bin/`.
- [ ] Add a comment naming `scripts/packaging/package-production.mjs` as the authority for this list so the two cannot diverge silently.
- [ ] Extend the entrypoint test to assert all six destination paths appear in the Dockerfile.
- [ ] Run the packaging tests. Expected: pass.
- [ ] Rebuild the image and verify the files are readable by uid 10001.
  Run: `docker --context kiri run --rm --entrypoint sh phoenix:verification -c "ls -l /usr/local/bin/config/generated/model-catalog.json /usr/local/bin/config/catalogs/voice_models.json"`
  Expected: exit 0, both files listed.

### Task 3: Lock the two frontend stages together

**Files:**
- Test: `scripts/packaging/production-build.test.mjs`

**Interfaces:**
- Consumes: `deploy/Dockerfile.frontend` and the frontend stage of `deploy/Dockerfile.production`.
- Produces: a contract test that fails when either stage diverges.

- [ ] Add a test that reads both Dockerfiles and asserts both contain, in order: `WORKDIR /src/frontend`, `COPY frontend/package.json frontend/bun.lock ./`, `RUN bun install --frozen-lockfile`, `COPY frontend/ ./`, `COPY scripts/ /src/scripts/`, `COPY config/ /src/config/`, `RUN bun run build`.
- [ ] Run the packaging tests. Expected: pass.

### Task 4: Retarget the inert `.dockerignore` test and fix the stale comment

**Files:**
- Delete: `deploy/.dockerignore`
- Modify: `scripts/packaging/production-build.test.mjs`, `.dockerignore` (comment only)

**Interfaces:**
- Consumes: the fact that Docker reads only the context-root `.dockerignore` (already asserted by the root-context test).
- Produces: one authoritative ignore file with no dead duplicate.

- [ ] Delete `deploy/.dockerignore`.
- [ ] Rewrite the "container context excludes nested build output..." test to read the root `.dockerignore` instead of the deploy one, keeping every existing exclusion assertion, and add `assert.ok(!existsSync(join(ROOT, "deploy/.dockerignore")))`. State in the test comment that the old premise (deploy file was read) was stale.
- [ ] Fix the `.dockerignore` header comment: `scripts/production-build.test.mjs` → `scripts/packaging/production-build.test.mjs`.
- [ ] Run the packaging tests. Expected: pass.

## Phase B - Build performance

### Task 5: Cache the Cargo registry and git checkouts

**Files:**
- Modify: `deploy/Dockerfile.production` (builder `RUN cargo ...`)

**Interfaces:**
- Consumes: BuildKit (already used through Kiri's docker-container driver).
- Produces: registry/git cache mounts reused across builds.

- [ ] Confirm the Rust image's `CARGO_HOME`: `docker --context kiri run --rm rust:1.99.1-bookworm sh -c 'echo $CARGO_HOME'`. Use the printed path for the mounts (expected `/usr/local/cargo`).
- [ ] Add `--mount=type=cache,target=<CARGO_HOME>/registry,sharing=locked` and `--mount=type=cache,target=<CARGO_HOME>/git,sharing=locked` to the cargo `RUN`.
- [ ] Build twice. Expected: the second build shows no `Downloaded` lines and the cargo step reuses the registry.

### Task 6: Cache the Cargo target directory without losing the binary

**Files:**
- Modify: `deploy/Dockerfile.production` (builder cargo `RUN`, runtime binary `COPY`)
- Test: `scripts/packaging/production-build.test.mjs`

**Interfaces:**
- Consumes: Task 5's RUN.
- Produces: incremental compilation across builds while the final binary still lands in an image layer at `/src/phoenix`.

- [ ] Change the RUN to use `CARGO_TARGET_DIR=/cache/target` with `--mount=type=cache,target=/cache/target,sharing=locked`, and end it with `&& cp /cache/target/release/phoenix /src/phoenix`.
- [ ] Change the runtime stage to `COPY --from=builder /src/phoenix /usr/local/bin/phoenix`.
- [ ] Update the packaging test assertions that referenced `target/release/phoenix` (state the premise change in the test comment): assert the cache target dir, the `cp`, and the new `COPY`.
- [ ] Run the packaging tests. Expected: pass.
- [ ] Build twice and measure: second no-op build's cargo step must finish fast (record both wall times in the evidence table).
- [ ] Smoke: `docker --context kiri run --rm --entrypoint phoenix phoenix:verification --version` → exit 0.

### Task 7: Cache Bun's package store

**Files:**
- Modify: `deploy/Dockerfile.frontend`, `deploy/Dockerfile.production`

**Interfaces:**
- Consumes: the oven/bun 1.5.0 image.
- Produces: a reused Bun install cache in both frontend stages.

- [ ] Confirm the cache path: `docker --context kiri run --rm oven/bun:1.5.0-alpine sh -c 'echo $HOME; bun pm cache'`.
- [ ] Add `--mount=type=cache,target=<confirmed path>,sharing=locked` to both `bun install --frozen-lockfile` RUNs.
- [ ] Build the frontend image twice. Expected: second build reports cache reuse for the install step.

## Phase C - Engine tooling

### Task 8: Harden `container-engine.ps1`

**Files:**
- Modify: `powershell/runtime/container-engine.ps1`

**Interfaces:**
- Consumes: Docker contexts `desktop-linux`, `kiri`; `kiri build-with` state.
- Produces: the same actions (`status|use|doctor|build|up|down`) with portable behavior and a build-routing guard.

- [ ] Replace the context hashtable literals with named constants (`$script:DockerContext = 'desktop-linux'`, `$script:KiriContext = 'kiri'`).
- [ ] Guard the WSL probe: if `wsl` is not available, print `WSL not available on this OS` instead of failing.
- [ ] In `build`, when `-Engine kiri`, run `kiri build-with`; if the output does not say builds run on Kiri, `Write-Warning` the exact fix (`kiri build-with kiri`) instead of changing global state.
- [ ] In `status`, print the `kiri build-with` state and each context's server version.
- [ ] Verify: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/runtime/container-engine.ps1 status` → exit 0, both contexts listed.

### Task 9: Guard the Node major version in the frontend stage

**Files:**
- Modify: `deploy/Dockerfile.frontend`, `deploy/Dockerfile.production`

**Interfaces:**
- Consumes: `frontend/package.json` `engines.node` (`>=24 <25`).
- Produces: a build that fails loudly if the image's Node is not 24.

- [ ] Check the image's Node: `docker --context kiri run --rm oven/bun:1.5.0-alpine node --version`.
- [ ] If the major is not 24, stop and report (decision needed: pin Node or relax `engines`). Do not silently weaken either pin.
- [ ] Otherwise add, before `bun install`: `RUN node -e "if (process.versions.node.split('.')[0] !== '24') throw new Error('Node 24 required, got ' + process.versions.node)"` in both stages.
- [ ] Build the frontend image. Expected: exit 0.

## Phase D - Deployment, CI and evidence

### Task 10: `deploy/.env.example` and database reachability documentation

**Files:**
- Create: `deploy/.env.example`
- Modify: `docs/implementation/PRODUCTION_PACKAGING.md` (Containers), `docs/development/KIRI.md`

**Interfaces:**
- Consumes: `deploy/docker-compose.yml` variables and the SurrealDB config rules.
- Produces: a documented, non-secret template and the connectivity rules operators need.

- [ ] Create `deploy/.env.example` with placeholder values for `PHOENIX_API_KEY`, `PHOENIX_SURREAL_ENDPOINT`, `PHOENIX_SURREAL_USERNAME`, `PHOENIX_SURREAL_PASSWORD`, optional `PHOENIX_SURREAL_NAMESPACE`/`PHOENIX_SURREAL_DATABASE`, `PHOENIX_CONTAINER_CONFIG`, `PHOENIX_WORKSPACE`, `RUST_LOG`, `BUN_VERSION`, `RUST_VERSION`, `PHOENIX_PORT` (noted as auto-set by `container-engine.ps1 up`).
- [ ] Document in both docs: the service binds loopback only and rejects non-loopback binds, so host networking (or a proxy) is mandatory; `ws://` is accepted only for loopback endpoints; a non-loopback SurrealDB host requires `wss://` plus a username; on Windows the practical path is running SurrealDB inside the same WSL/Kiri network namespace; the workspace bind mount must be writable by uid 10001 on Linux.
- [ ] Validate the template.
  Run: `docker --context kiri compose -f deploy/docker-compose.yml --env-file deploy/.env.example config --quiet`
  Expected: exit 0.

### Task 11: CI container job - cache, smoke test, compose validation

**Files:**
- Modify: `.github/workflows/production-verification.yml`

**Interfaces:**
- Consumes: `deploy/Dockerfile.production`, build args from `config/versions.json`/`config/endpoints.json`.
- Produces: a cached, attested-by-exit-code CI build that fails on any image regression.

- [ ] Add `docker/setup-buildx-action@v3`.
- [ ] Replace the plain `docker build` with `docker buildx build --cache-from type=gha --cache-to type=gha,mode=max --load --build-arg ... -f deploy/Dockerfile.production -t phoenix:verification .`
- [ ] Add a compose validation step with the required env (`PHOENIX_API_KEY` etc. placeholders) running `docker compose -f deploy/docker-compose.yml config --quiet`.
- [ ] Add a smoke step: `docker run --rm --entrypoint phoenix phoenix:verification --version`.
- [ ] Static-check the workflow YAML locally (e.g. parse it with `python -c "import yaml,sys; yaml.safe_load(open(sys.argv[1]))" .github/workflows/production-verification.yml`). Expected: exit 0. State that the job itself only runs on GitHub.

### Task 12: Update docs and record the evidence matrix

**Files:**
- Modify: `docs/development/KIRI.md`, `docs/implementation/PRODUCTION_PACKAGING.md`

**Interfaces:**
- Consumes: every gate run in Tasks 1-11.
- Produces: the final evidence table.

- [ ] Add to `docs/development/KIRI.md`: the 0.3.3 update procedure (MSI feed, `kiri engine restart`, version check), the `kiri build-with` switch, and the Windows caveats.
- [ ] Add to `docs/implementation/PRODUCTION_PACKAGING.md`: the runtime `config/` staging and the DB endpoint rules.
- [ ] Append an evidence table: each command, exit code, and result from Tasks 1-11. Mark every unrun case `blocked` with the reason; never count it as passed.
- [ ] Re-read the table against the tasks; fix any mismatch.

---

## Deferred Decisions (recorded, not implemented)

| Item | Why deferred |
|---|---|
| Base-image digest pinning | Needs a config-authority decision (`config/versions.json` schema + consumers); an empty digest build-arg breaks plain `docker build`. Revisit when reproducibility becomes a release requirement. |
| Multi-arch (`linux/arm64`) image | No arm64 deployment target identified; doubles CI time. |
| SBOM / provenance attestations | Discarded without a registry push target (`--load` drops attestations). Needs a push decision first. |
| WSL memory tuning | Observed headroom during the build was 1.4 GiB free with swap untouched; no change justified. |
| `CODEX_BWRAP_SOURCE_DIR` at build time / `CODEX_SKIP_BWRAP_BUILD` | Rejected as the default: one needs network at build time, the other silently drops the sandbox helper. The vendor directory keeps the image self-contained. |
| Changing the image entrypoint or compose profile | Out of scope: the loopback-only policy is a product decision already encoded in `deploy/docker-compose.yml`. |
