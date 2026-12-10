# Hardcoding audit — Phoenix (read-only)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-05. Scope: Rust `crates/` + `frontend/src-tauri`, TypeScript
`frontend/src`, root + `scripts/` + `powershell/` PowerShell, shell scripts
(`install.sh`, `setup.sh`, `scripts/*.sh`), `apps/` (desktop C#, downloader),
`deploy/`, Dockerfiles, `.github/workflows`, config templates (`config/`,
`phoenix.toml.example`, `deploy/phoenix.production.toml`).
Excluded: `target/`, `node_modules/`, `.git/`, historical
`docs/consolidation/audits/*`, lockfiles, and `config/generated/*`
(`catalog-manifest.json`, `model-catalog.json`, `model-pricing.json` — noted
here only as generated; not audited line-by-line).
Method: `rg` line-hit counts per directory (below), sampled context reads, and
the existing blocking gate `powershell/qa/gates/check-endpoint-drift.ps1`
(run read-only; see §6). No code was edited; no `cargo` was run.
**No secret values are reproduced anywhere in this report — credential-shaped
literals are reported as `file:line [REDACTED]`.**

Verdict key: **A** = legitimate constant (protocol default, test fixture, or
documented fallback already drift-tested) · **B** = duplicate of a canonical
source, drift risk · **C** = should be config / env / CLI parameter.
Search classes 1–6 as briefed (ports/hosts, versions, machine paths,
model/provider, magic numbers, secrets-adjacent).

## 1. Canonical sources (what everything should defer to)

| Fact | Canonical source | Runtime readers (correct pattern) |
|---|---|---|
| Host + ports (8181/3000/8000/11434/1234/8001/4318) | `config/endpoints.json:3-11` | `crates/kernel/phoenix-config/src/ports.rs:132-204`, `frontend/vite.config.ts:21-24,47-48`, `powershell/shared/Phoenix.Config.ps1:37-51` (shim: `scripts/config.ps1`), `scripts/phoenix-endpoints.sh`, `scripts/phoenix-dev-url.mjs` |
| Tool versions (node 24.21.0 · bun 1.4.4 · rust 1.99.1 · surrealdb 4.0.1) | `config/versions.json:2-5` | `crates/kernel/phoenix-config/src/versions.rs:102-137`, workflows reading `versions.json` at job start, `powershell/shared/Phoenix.Config.ps1:66-69` |
| Service defaults (startup grace 120s, log 67108864 B / 10 files, health 15s/5s/×3) | `config/defaults/service.toml:51-73` via `crates/kernel/phoenix-config/src/defaults.rs:160-167` | `crates/kernel/phoenix-config/src/lib.rs:898-940` (`configured(...)` + literal last-resort fallback) |
| Providers (one `base_url` + `api_key_env` name each) | `config/providers.toml` (e.g. openrouter `:2479-2484`) | model-config locator/loader; `crates/hosts/phoenix-cli/src/ops/onboard.rs:99-129` |
| Models / aliases (`chat` → `openai/gpt-4o-mini`) | `config/models.toml`, `config/operator/models.example.toml:65-81` (template for `<phoenix-home>/operator.toml`) | `phoenix-config` model authority |
| Repo slug / owner scope | `config/repo.json:2-4`, `config/owner.json:2-5` | release workflow, `phoenix-config/src/owner.rs` |

## 2. Raw `rg` line-hit counts (including fixtures — mostly class A)

Counts are matching **lines** per directory (pattern → lines). They are the
denominator; §3 is the classified production subset. Lockfiles and
`config/generated/*` excluded from every count.

| Directory | 8181 | 127.0.0.1\|localhost | 5173·3001 | versions¹ | abs-path² | default-chat | 30s/30000³ | secret-shaped⁴ |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| crates | 17 | 313 | 3 | 6 | 10 | 24 | 150 | 39 |
| frontend/src | 1 | 2 | 0 | 0 | 0 | 0 | 12 | 0 |
| frontend/src-tauri/src | 2 | 1 | 0 | 0 | 0 | 0 | 0 | 0 |
| scripts | 2 | 18 | 0 | 1 | 0 | 12 | 1 | 0 |
| powershell | 3 | 10 | 1 | 0 | 0 | 0 | 0 | 0 |
| deploy | 2 | 1 | 0 | 2 | 0 | 2 | 0 | 0 |
| apps | 3 | 5 | 0 | 0 | 3 | 0 | 0 | 0 |
| .github | 0 | 0 | 0 | 1 | 0 | 0 | 0 | 0 |
| config (tracked) | 1 | 15 | 0 | 4 | 0 | 1 | 105 | 0 |
| tests | 6 | 86 | 0 | 1 | 0 | 1 | 44 | 34 |

¹ `1.99.1|4.0.1|24.21.0|1.4.4` (root `rust-toolchain.toml:20`, `Cargo.toml:402`,
`frontend/package.json:6,9` counted in §3). ² `C:\Users|C:\phx|/c/cargo|C:\Program Files|C:\ProgramData`.
³ Config's 105 are almost entirely `max_output_tokens = 30000` fields in
`config/models.toml`, **not** timeouts — excluded from §3-T rows.
⁴ `sk-(or-v1-|proj-|ant-)?…|ghp_…|AKIA…` shapes; values never printed (§3-S1).

Headline negatives: **5173 occurs 0 times** in scope (dev UI is canonically
3000, `config/endpoints.json:5`). The vast majority of `127.0.0.1/localhost`
hits in `crates/`+`tests/` are loopback-policy checks, `TcpListener::bind("127.0.0.1:0")`
test listeners, SSRF/url-policy fixtures, and migrations — class A, not listed
row-by-row. Root `start.ps1`/`install.ps1` have no host/port literals;
`setup.ps1:147` only *compares* against loopback names.

## 3. Classified findings (45 production findings: A 14 · B 19 · C 12)

One row = one finding (a row may span the listed lines of one file/mechanism).
Counts by directory: apps B3/C3 · frontend B3/A3/C3 · crates B5/A7/C1 ·
deploy B3/A1/C1 · scripts A1/C3 · powershell B1/A1 · tests B1 · .github B1 ·
repo-root B2/C1/A1.

| # | Verdict | File:line | Literal | Canonical source | Risk |
|---|---|---|---|---|---|
| 1 | B | `apps/desktop/src/PhoenixApp.cs:19,20,174,229,231,290` | `DefaultPort = 8181`, `DevPort = 3000`, `"127.0.0.1"`, URLs `http://127.0.0.1:3000` / `:8181` | `config/endpoints.json` (+ `PHOENIX_HOST/PORT`) | **High** — shipped desktop shell probes/launches the wrong port if endpoints change; `:290` even bypasses its own constants |
| 2 | B | `frontend/src-tauri/src/lib.rs:30,60-65` | `RUNTIME_HOST_FALLBACK = "127.0.0.1"`; `runtime_host()` = env-or-fallback, **never reads `endpoints.json` host** (port path at `:67-87` does) | `config/endpoints.json:host` | **High** — Tauri backend probe hits wrong host on any non-default host config |
| 3 | A | `frontend/src-tauri/src/lib.rs:31,86` | `RUNTIME_PORT_FALLBACK = 8181` last-resort only, after env + `endpoints.json` | `config/endpoints.json:phoenix` | Low — documented fallback; add drift test vs `ports.rs` fallback |
| 4 | B | `install.sh:25-26` | `PHOENIX_HOST="${PHOENIX_HOST:-127.0.0.1}"`, `PHOENIX_PORT="${PHOENIX_PORT:-8181}"` | `config/endpoints.json` | Med — curl-piped installs cannot read the file; documented bootstrap, but **no drift test** pins it to endpoints.json |
| 5 | B | `apps/downloader/src/main.rs:47-85` | layered resolver ending `$port = 8181` (`:83`), `'127.0.0.1'` (`:51`) | env → generated `.endpoints.env` → `config/endpoints.json` | Low-med — best-layered fallback of the group, still untested against endpoints.json |
| 6 | B | `crates/plugins/models/phoenix-model-providers/src/providers/ollama.rs:32,34` | `OLLAMA_HOST = "localhost"`, `OLLAMA_DEFAULT_PORT = 11434` (applied `:359-363`) | `config/endpoints.json:ollama` via `ports::ollama_base_url()` | Med — ignores `OLLAMA_PORT`/endpoints when base_url omits the port |
| 7 | B | `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:1635` | error hint `endpoint = "ws://127.0.0.1:8000"` | `config/endpoints.json:surreal`, `phoenix.toml [database.surreal]` | Low — gate-allowlisted exact literal; remediation text misleads if port changes |
| 8 | B | `deploy/Dockerfile.production:41` | `EXPOSE 8181` | `config/endpoints.json:phoenix` | Med — metadata only, but the drift gate **cannot see it** (see §6 blind spot) |
| 9 | A | `deploy/phoenix.production.toml:15-16` | `bind = "127.0.0.1"`, `port = 8181` | this file *is* the production profile template | Low — intentional pin for the copied profile; deprecation banner `:5-11` already warns |
| 10 | C | `frontend/src/components/sections/PeerConnectPanel.tsx:443,448`; `PeerNetworkSection.tsx:421` | placeholder/hint `http://192.168.1.20:8001` | `endpoints.peer_hints` (8001) / generic `http://host:8001` | Low — hard-coded LAN address of someones network presented as the example |
| 11 | A | `frontend/src/lib/phoenix/client.ts:88` | `http://phoenix-relay.local/api` synthetic base | n/a — URL-parse sentinel, never fetched (`phoenixFetch` relays) | None — legitimate sentinel |
| 12 | C | `frontend/vite.config.ts:49` | `strictPort: false` with `port: endpoints.dev_ui` (`:48`) | `config/endpoints.json:dev_ui` | Med — Vite silently drifts to 3001+ while desktop/dev probes assume 3000 |
| 13 | B | `tests/agent-evals/harness/live-observe.mjs:64` | `process.env.PHOENIX_PROBE_BASE \|\| "http://127.0.0.1:8181"` | `config/endpoints.json` / `scripts/phoenix-dev-url.mjs` pattern | Med — **gate is red on this line today** (§6) |
| 14 | B | `powershell/tests/Phoenix.Process.Tests.ps1:35`; `powershell/tests/Phoenix.Toml.Tests.ps1:18,27` | `http://127.0.0.1:8181/api/health`; `ws://127.0.0.1:8000` fixtures | `Phoenix.Config.ps1` (`Get-PhoenixHealthUrl`, `Get-SurrealUrl`) | Med — fixtures, but **gate-red**; tests should consume the shared config they test |
| 15 | B | `.github/workflows/production-verification.yml:176` | `RUSTUP_TOOLCHAIN: '1.99.1-x86_64-pc-windows-msvc'` | `config/versions.json:rust` (other jobs in the same file read it: `:33-61`) | **High** — **gate-red**; this one job silently keeps the old toolchain on the next bump |
| 16 | B | `frontend/Dockerfile:4` | `FROM oven/bun:1.4.4-alpine` (hard pin, no ARG) | `config/versions.json:bun` | Med — diverges from `deploy/Dockerfile.production:3` ARG pattern; no gate coverage (no extension) |
| 17 | B | `deploy/Dockerfile.production:3-4` | `ARG BUN_VERSION=1.4.4`, `ARG RUST_VERSION=1.99.1` defaults | `config/versions.json` | Med — overridable, but nothing passes the versions.json values in; defaults drift silently |
| 18 | B | `Cargo.toml:402` | `surrealdb = { version = "=4.0.1", … }` | `config/versions.json:surrealdb` | Med — gate-allowlisted; `versions.rs:209-278` drift test asserts bun/rust + MSRV floor but **never the surrealdb pin** |
| 19 | A | `crates/kernel/phoenix-config/src/versions.rs:15-18` | fallback `24.21.0 / 1.99.1 / 1.4.4 / 4.0.1` | `config/versions.json` | Low — bun/rust fallbacks drift-tested (`:235-245`); node/surrealdb fallbacks untested |
| 20 | A | `rust-toolchain.toml:20`; `frontend/package.json:6,9` | `1.99.1-x86_64-pc-windows-msvc`; `bun@1.4.4`, `engines.bun` | `config/versions.json` | Low — required pins in their native files; covered by `versions.rs` test + `hardcode-check.yml:40-49` |
| 21 | A | `scripts/production-build.test.mjs:28` | asserts `packageManager == "bun@1.4.4"` | `config/versions.json` (via package.json) | None — this *is* a drift test (gate-allowlisted fixture) |
| 22 | C | `apps/desktop/src/PhoenixApp.cs:240,241,292` | `C:\Program Files (x86)\Microsoft\Edge\…\msedge.exe`, `C:\Program Files\Google\Chrome\…` | `%ProgramFiles%`/`%ProgramFiles(x86)%` env, `PHOENIX_BROWSER` (pattern already used by `apps/desktop/launch-phoenix.ps1:184`) | Med — breaks on non-default install dirs / arm64; inconsistent with launch-phoenix.ps1 in the same folder |
| 23 | C | `apps/downloader/src/main.rs:66,166-168` | `Join-Path $env:USERPROFILE 'Videos\phoenix\…'`, `'source\repos\phoenix\setup.ps1'` | env/CLI-discovered checkout (`PHOENIX_WORKSPACE` pattern, `PhoenixApp.cs:137`) | Low — this machine's folder layout baked into a shipped bootstrapper |
| 24 | A | `crates/contracts/phoenix-agent-types-platform/src/platform/dirs.rs:262,277,289` (+ `transport.rs:403`, `agents_view_forest/tests.rs:1139-1142`) | `C:\Users\tester\…`, `C:\Users\kevin\…`, `C:\Users\runner\…` | n/a — synthetic fixtures with env-controlled homes | None — fixtures; note `C:\Users\kevin` is a real-sounding username in a test string |
| 25 | A | e.g. `crates/kernel/phoenix-config/src/ports.rs:94-98`; `powershell/shared/Phoenix.Config.ps1:105-110` | `$APPDATA/phoenix`, `Join-Path $env:APPDATA …`, `PHOENIX_TARGET_DIR` | OS env resolution (the correct pattern) | None — env-resolved, explicitly **not** baked paths; ~all `APPDATA/LOCALAPPDATA` hits are this class |
| 26 | C | `scripts/isolated-runtime.mjs:113` | fallback `"C:/Program Files"` when `ProgramFiles` env unset | `process.env.ProgramFiles` (already primary) | Low — harmless last fallback, still a baked absolute path |
| 27 | B | `crates/kernel/phoenix-config/src/lib.rs:3351,3356,3361,3366,3381,3386,3391,3396,3401,3406,3411,3416` | `legacy_provider_preset` — 12 hard-coded `base_url`s (`https://openrouter.ai/api`, `https://api.openai.com`, …) | `config/providers.toml` — **openrouter diverges: preset `/api` vs authority `/api/v1` (`providers.toml:2483`)** | **High** — documented shim (`:3343-3346`, authority-first via `:3340`) with at least one concrete URL divergence already |
| 28 | B | `crates/hosts/phoenix-cli/src/ops/onboard.rs:20-77` | `KNOWN_PROVIDERS` — 8× (`base_url` + `default_model`: `gpt-4o-mini`, `openai/gpt-4o-mini`, `gemini-2.0-flash`, `deepseek-chat`, `grok-4`, …) | `config/providers.toml` + `config/models.toml` | Med — third copy of provider facts; mitigated by runtime authority read (`:99-129`), stale defaults remain for unknown ids |
| 29 | A | `crates/plugins/models/phoenix-model-providers/src/providers/google.rs:30`, `openai.rs:64`, `anthropic.rs:34`, `openrouter.rs:32-33`, `snowflake.rs:22,29`, `databricks.rs:78` (+`v2:83`), `azure_foundry.rs:27`, `typesafe.rs:9` | `*_DEFAULT_MODEL` upstream defaults (`gemini-2.5-pro`, `gpt-6.1-sol`, `claude-sonnet-4-5`, `anthropic/claude-sonnet-5.5`, `claude-3-5-sonnet`, …) | `config/models.toml`; gate-allowlisted as upstream defaults (`check-endpoint-drift.ps1:88-91`) | Low-med — legitimate library defaults, but they age; no test ties them to the catalog |
| 30 | B | `ollama.rs:35` `qwen3`; `crates/kernel/phoenix-config/src/lib.rs:4663` `gpt-oss:20b`; `:4668` `openai/gpt-oss-20b` | three different local-default models | `config/operator/models.example.toml:88` (`qwen/qwen3.8-27b`), `config/models.toml` | Med — same feature ("keyless local default"), three answers depending on entry point |
| 31 | A | `crates/hosts/phoenix-cli/src/server/serve.rs:54-57`; `crates/kernel/phoenix-config/src/model_authority.rs:103-106`; `crates/plugins/learning/phoenix-evolution/src/config.rs:182,242` | `default-chat` repair/validation tokens | model-authority repair logic (excluded class per brief) | None — intentional legacy-token handling, not model selection |
| 32 | C | `deploy/phoenix.production.toml:12,58-60`; (untracked live copy `phoenix.toml:1,922-924,1030`) | `default_model = "default-chat"`, model `gpt-4.1-mini` in legacy `[[models]]` | operator authority: alias `chat` (`config/operator/models.example.toml:36-37,69` — "`default-chat` is NOT an alias and never resolves") | Med — template teaches a dangling-under-authority id; resolves only via the deprecated inline table the same file deprecates (`:5-11`) |
| 33 | B | `apps/downloader/src/main.rs:103` | `$repo = 'itsPremkumar/phoenix'` | `config/repo.json:2` (gate-allowlisted exact literal) | Low — standalone bootstrapper cannot read the repo file; fork-hostile |
| 34 | C | `crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs:10,173` | `STARTUP_TIMEOUT = 30s` | `service.startup_grace_seconds` — canonical default **120s** (`config/defaults/service.toml:61`), live `phoenix.toml:1001` = 30s | Med — matches the live file by coincidence; silently 30s for everyone on defaults/example (`phoenix.toml.example:1007` = 120) |
| 35 | C | `frontend/src-tauri/src/lib.rs:34,348` | `BACKEND_STARTUP_TIMEOUT = 300s` | `service.startup_grace_seconds` | Low — generous, but a fourth independent startup budget |
| 36 | C | `apps/desktop/src/PhoenixApp.cs:211-215` | wait loop `30 × Thread.Sleep(500)` ≈ 15s | `service.startup_grace_seconds` | Low — fifth startup budget, the shortest |
| 37 | C | `scripts/dev-web.ps1:106-118` | `60 × 500ms` loop, "did not answer … in 30 seconds" | `powershell/shared/Phoenix.Process.ps1:24-35` shared helper (60 attempts × 1s) | Low — same 30s total, different shape from the shared helper it bypasses |
| 38 | C | `setup.sh:88-104`; `install.sh:72-83` | `seq 1 30` + `sleep 1` health waits (duplicated verbatim) | `scripts/phoenix-endpoints.sh` shared sourcing (setup.sh already sources it, `:9`) | Low — two copies of the same wait; neither reads a timeout config |
| 39 | B | `deploy/Dockerfile.production:42` vs `deploy/docker-compose.yml:36-39` | healthcheck `30s/10s/3/60s` written twice | each other (compose should be the only place, or generate) | Low — identical today; classic two-copy drift |
| 40 | B | `frontend/src/lib/api-client.ts:278` (comments `:262-284`) | opt-in factory default `30_000` "mirrors `api.ts`'s 30s" | `frontend/src/lib/api.ts:24-25` (`PAGE_REQUEST_TIMEOUT_MS = 30_000`, retry `2_000`) | Low — documented mirror with no shared constant to drift against |
| 41 | A | `powershell/shared/Phoenix.Process.ps1:24-35` | `Wait-PhoenixHealth` defaults `$Attempts = 60`, `$TimeoutSec = 2`, `Start-Sleep -Seconds 1` | itself — the canonical PS helper | None — legitimate shared default; callers override (finding 14 shows a test overriding with literals) |
| 42 | C | `scripts/deploy-production.ps1:97,99,112` | `Start-Sleep -Seconds 3`, `-TimeoutSec 5`, `-TimeoutSec 20` inline | its own `$TimeoutSeconds = 180` parameter (`:31`, correctly parameterized) | Low — poll interval/per-request timeout not derived from the existing parameter |
| 43 | A | `config/defaults/service.toml:61,70,73`; `crates/kernel/phoenix-config/src/lib.rs:906-907,935-940` | startup grace 120 / log 67108864 B / 10 files — TOML value + identical literal fallback | `config/defaults/service.toml` | None — the model pattern: file-backed default with literal last-resort (finding 34 is the consumer that ignores it) |
| 44 | A | secret-shaped literals, 39 lines in `crates/` + 34 in `tests/` — locations only, **values redacted**: `crates/kernel/phoenix-core/src/redact.rs:636-637`, `crates/contracts/phoenix-model-config/src/validate.rs:1111-1130,1492`, `crates/platform/security/phoenix-security/src/{redact.rs:139,187; capture.rs:130-163; scan.rs:126,152}`, `crates/plugins/models/phoenix-models/src/capture.rs:426-444`, `crates/plugins/agents/phoenix-agent/src/lib.rs:13453,13482,13838,13895`, `crates/hosts/phoenix-api-integrations/src/command_handlers.rs:2280,2284`, `tests/qa-gates/model-config.test.mjs:155,159`, `tests/cfg/crates/phoenix-security/src/capture_tests.rs:25-58` [all REDACTED] | credential-shaped strings (`sk-…`-family shapes) | OS credential store / `.env` (`config/secrets.example.env`, `api_key_env` names in `providers.toml`) | Low — every sampled hit is a redaction/capture **test vector** (fake alphabet strings), none is a production default; the `sk-or-v1-…` gate rule (`check-endpoint-drift.ps1:140`) is clean outside the checkers themselves |
| 45 | A | `phoenix.toml:78-79` (untracked live operator file) | `username = "root"`, `password = "env:PHOENIX_SURREAL_PASSWORD"` | env-reference pattern | None — correct pattern (name/cref, never a value). Note `phoenix.toml:77` simultaneously pins `ws://127.0.0.1:8000` in the live file, which outranks `endpoints.json:surreal` for this install — operator config doing its job, but stale-pin risk (finding 32's file) |

## 4. Top 15 fixes ranked by production risk

1. **Fix the red gate at the workflow pin** — `production-verification.yml:176`:
   read `RUSTUP_TOOLCHAIN` from `config/versions.json` exactly as that file's
   other jobs do. Until then the drift gate fails and the rust-format job
   runs a silently-hard-coded toolchain.
2. **Desktop/tray host+ports** — `apps/desktop/src/PhoenixApp.cs:19-20,290`:
   consume the generated `.endpoints.env` / env like the downloader
   (`apps/downloader/src/main.rs:47-85`) instead of compiled-in 8181/3000.
3. **Tauri host resolution bug** — `frontend/src-tauri/src/lib.rs:60-65`:
   `runtime_host()` must read `endpoints.json:host` (the port path already
   does); the fallback constant should become last-resort only.
4. **Un-red the gate's test literals** — `live-observe.mjs:64`,
   `Phoenix.Process.Tests.ps1:35`, `Phoenix.Toml.Tests.ps1:18,27`: derive
   from `Phoenix.Config.ps1` / `phoenix-dev-url.mjs` instead of literals.
5. **Close the gate's Dockerfile blind spot** — `check-endpoint-drift.ps1:189`
   extension list has no `Dockerfile*`: `EXPOSE 8181`
   (`deploy/Dockerfile.production:41`) and `oven/bun:1.4.4-alpine`
   (`frontend/Dockerfile:4`) are invisible to CI today.
6. **Provider preset divergence** — `lib.rs:3351` `https://openrouter.ai/api`
   vs `config/providers.toml:2483` `…/api/v1`: make `legacy_provider_preset`
   delegate to the authority (or delete it) and add a preset-vs-authority
   equality test over all 12 arms.
7. **Version pins in Docker** — `frontend/Dockerfile:4` → ARG (mirror
   `Dockerfile.production:3`); pass both Dockerfiles' ARGs from
   `config/versions.json` in CI instead of relying on defaults (`:3-4`).
8. **`install.sh:25-26`** — ship the endpoints with the installer (generated
   `.endpoints.env`, as the downloader already accepts) or add a CI test
   asserting the defaults equal `config/endpoints.json`.
9. **Onboard third copy** — `onboard.rs:20-77`: derive `KNOWN_PROVIDERS`
   from the runtime authority (`:99-129` already reads it); keep only the
   id/env/wizard metadata locally.
10. **Ollama defaults** — `ollama.rs:32,34,35`: use
    `ports::ollama_base_url()` for host/port and one catalogued default
    model (reconcile with `lib.rs:4663` and the operator template `:88`).
11. **Pin the SurrealDB crate version in the drift test** — `Cargo.toml:402`
    vs `versions.json`: extend `versions.rs:209-278` (today: bun/rust/MSRV)
    with surrealdb + node fallback equality, mirroring `:235-245`.
12. **One startup budget** — wire `surreal_sidecar.rs:10` (30s), Tauri
    `:34` (300s), `PhoenixApp.cs:211` (15s), `dev-web.ps1:106` (30s) to
    `service.startup_grace_seconds` (defaults `service.toml:61` = 120s);
    delete the four private constants.
13. **Browser path discovery** — `PhoenixApp.cs:240-241,292`: resolve via
    `ProgramFiles` env / `PHOENIX_BROWSER`, as `launch-phoenix.ps1:184`
    already does in the same directory.
14. **Dev-UI port drift** — `frontend/vite.config.ts:49`: `strictPort: true`
    (or read back the bound port) so probes against `endpoints.dev_ui`
    cannot silently talk to the wrong server.
15. **Template hygiene** — `deploy/phoenix.production.toml:12,58` and the
    live `phoenix.toml:1,77,922`: move the production template onto the
    authority (`chat` alias, no inline `[[models]]`), and drop the pinned
    surreal endpoint from the live file so `endpoints.json` governs.

## 5. Safe-fix order (one source at a time, drift test per step)

1. **Gate first, values unchanged.** Fix findings 13–15 (workflow + 3 test
   literals) to *read* the canonical files. Gate:
   `powershell/qa/gates/check-endpoint-drift.ps1` must exit 0; commit no
   value changes in this step.
2. **Gate coverage.** Extend `check-endpoint-drift.ps1:189` to scan
   `Dockerfile*`/`*.production.toml` bare `port =` assignments; prove it by
   planting `EXPOSE 8181` in a scratch copy (must fail), then fix findings
   8/16/17 (ARG-ify `frontend/Dockerfile`, CI-passed build-args). Test:
   gate red→green on the planted literal only.
3. **Endpoints consumers, one binary at a time.** Tauri host (finding 2) →
   desktop C# (1) → `install.sh` (8): each diff only replaces its literal
   with env → generated `.endpoints.env` → `endpoints.json` → fallback, in
   that order. Test: flip `config/endpoints.json` ports in a fixture dir,
   assert each consumer follows (extend `versions.rs`-style pattern;
   `ports.rs:212-218` test is the template — also widen it to all 9 ports).
4. **Versions consumers.** `Cargo.toml:402` equality test (finding 11);
   assert node/surreal fallbacks (`versions.rs:15,18`) the way bun/rust
   already are (`:235-245`). Test: bump a scratch `versions.json`, tests fail.
5. **Provider/model authority last.** Findings 27–30, 32: delete/demote
   `legacy_provider_preset` and `KNOWN_PROVIDERS` to authority lookups.
   Test: iterate `config/providers.toml`, assert preset == authority for
   every id (this test fails today on openrouter — that is the point).
6. **Timeouts/paths cleanup.** Finding 12's single startup budget via
   `config/defaults/service.toml` (pattern: finding 43); finding 13's env
   browser resolution. Test: existing `Phoenix.Process.Tests.ps1` +
   `store.rs` config-following tests (`store.rs:306-315` is the pattern).

## 6. Gate status and blind spots (evidence)

- `powershell/qa/gates/check-endpoint-drift.ps1` run read-only on
  2026-12-05: **exit 1, 5 unapproved literals** — findings 13, 14 (×3), 15
  above. Everything else classified B above is either allowlisted exact
  literals (desktop probe URL, surreal error hint, provider defaults,
  repo slug, `Cargo.toml` pin) or falls in the blind spots below.
- Blind spots found: (a) no `Dockerfile*` in the scanned extensions
  (`:189`) — findings 8, 16 invisible; (b) bare assignments
  (`port = 8181`, `const X = 8181`) only match via host:port/`EXPOSE`
  forms — findings 1, 9, 45 partially invisible; (c) inline `#[cfg(test)]`
  stripping (`:211-231`) is correct but means production files' test
  literals (finding 44) depend on human review, not the gate.
- `verify-hardcodes.ps1` secret sweep pattern (`sk-or-v1-[0-9a-f]{20}|…`,
  `powershell/qa/gates/verify-hardcodes.ps1:24`) found **no** production
  hits outside the checkers; the wider shape scan (finding 44) hits only
  redaction/test fixtures.

## 7. Scope notes

- Root `phoenix.toml` and `.env` are **untracked** (`git ls-files` shows
  only `phoenix.toml.example`): findings citing `phoenix.toml:` describe
  the live operator file on this machine, not tracked source. Tracked
  templates (`phoenix.toml.example`, `deploy/phoenix.production.toml`,
  `config/operator/models.example.toml`) were audited as config.
- `config/generated/*` (3 files) excluded per brief — generated from
  `config/models.toml`/`providers.toml` and byte-checked in CI
  (`production-verification.yml:44-52`); any literals there are findings
  against the TOML authority, not the generated copies.
- Docs (`docs/**`, `README.md`, `CONTRIBUTING.md`) were out of scope and
  not counted; version numbers quoted there (e.g. `CONTRIBUTING.md:12`)
  will drift independently and are not production risk.
- Model-id literals in `#[cfg(test)]` modules and `tests/**` fixtures
  (`gpt-4o`, `openai/gpt-4o-mini`, `nemotron`, … — hundreds of lines) are
  class A by construction and are covered in aggregate by §2 counts and
  the gate's fixture allowlists (`check-endpoint-drift.ps1:84-100`).
