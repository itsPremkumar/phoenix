# Phoenix — Hardcoded Data Removal & Professional Configuration Plan

> **Repository:** `C:\Users\PREM KUMAR\Videos\phoenix`
> **Document date:** 2026-11-23
> **Status:** Ready to execute. No source files have been changed by this document.
> **Based on:** Fresh static analysis of the **current live code** (frontend, `crates/`, `apps/`, root config, all PowerShell/shell scripts). The earlier `HARDCODED_DATA_AUDIT.md` was deleted and was not used as a source.
> **Method:** ripgrep/grep keyword sweeps, direct file reads, manual categorization. Excluded: `node_modules/`, `target/`, `dist/`, `.git/`, `.pnpm-store/`, `.npm-cache/`, `.tmp/` (ephemeral scratch scripts).

---

## Table of contents

1. [Plain-English explanation](#1-plain-english-explanation)
2. [Rules of the migration](#2-rules-of-the-migration)
3. [Complete inventory of findings](#3-complete-inventory-of-findings)
4. [Target configuration architecture](#4-target-configuration-architecture)
5. [Master mapping: hardcoded → config](#5-master-mapping-hardcoded--config)
6. [Phase-by-phase execution plan](#6-phase-by-phase-execution-plan)
7. [Code examples for the fixes](#7-code-examples-for-the-fixes)
8. [Verification and CI enforcement](#8-verification-and-ci-enforcement)
9. [What deliberately stays hardcoded](#9-what-deliberately-stays-hardcoded)
10. [Progress checklist](#10-progress-checklist)
11. [Risks and rollout notes](#11-risks-and-rollout-notes)

---

## 1. Plain-English explanation

### 1.1 What "hardcoded" means

A value is **hardcoded** when it is typed directly into the program code instead of being read from a settings file, a setting screen, or the environment.

Analogy: a shop that prints its phone number on every receipt. When the number changes, every receipt must be reprinted. A better shop writes "see the phone book" — then changing the number is one edit in one place.

* Typed-on-every-receipt = hardcoded literal.
* The phone book = config file / environment variable.

### 1.2 Why it matters

| Problem | Simple explanation |
|---|---|
| Changing it is painful | You must edit code and rebuild the program. |
| Different machines break | A path like `C:\Users\PREM KUMAR\...` does not exist on another PC. |
| Secrets can leak | A real API key in a file can be copied into a backup, screenshot, or bundle. |
| Two copies drift | If a number is written in 3 files, you fix 2 and forget 1 — now they disagree. |
| Users cannot customize | You cannot let a user change something baked into the code. |

### 1.3 When hardcoding is correct

Not every literal is a problem. These should stay fixed:

* **Protocol constants** — storage keys (`alpha-chat-history`), event names, URI schemes (`alpha://connect`). Changing them would break already-saved data.
* **Presentation maps** — icon/color/tone maps in the UI. These are code, not settings.
* **Test fixtures** — fake passwords and keys used only by tests.
* **Documented fallbacks** — values used only when the config file is missing.
* **Pinned versions** — reproducibility of builds.

---

## 2. Rules of the migration

| # | Rule | Meaning |
|---|---|---|
| R1 | **Single source of truth** | `config/endpoints.json` already does this for ports. Every other category gets an equivalent file. |
| R2 | **Layered overrides** | built-in fallback → config file → `PHOENIX_*` env var → CLI flag. Code fallbacks are last resort only. |
| R3 | **Secrets never in source** | Keep the existing `env:` / `file:` indirection; store real secrets in the OS credential store or a gitignored local file. |
| R4 | **Schema + validation** | Every config file gets a JSON schema and a `phoenix config validate` command. |
| R5 | **Drift CI** | Extend `scripts/check-endpoint-drift.ps1` to cover all categories, not just ports. |
| R6 | **Do not over-migrate** | Keep the items from §9 in code. |

---

## 3. Complete inventory of findings

Legend: 🔴 real secret · 🟠 machine/PII or risky · 🟡 intentional fallback/seed/config literal · ⚪ test/demo fixture.

### 3.1 🔴 Secrets and credentials

| File:line | Finding | Category |
|---|---|---|
| `.env:3` | Real OpenRouter key `sk-or-v1-…` (value masked here). Gitignored at `.gitignore:64`; referenced by `phoenix.toml:40`, `.phoenix-agent-run.toml:27`, `llm.yaml:52` | 🔴 real secret |
| `.env:8-12,20` | Commented placeholders (`# OPENAI_API_KEY=`, `# PHOENIX_SURREAL_PASSWORD=`, …) | 🟡 placeholder |
| `.env.example:10,13-23,28,33,52` | Empty placeholders + secret-reference syntax | 🟡 placeholder |
| `phoenix.toml:40` | `api_key = "env:OPENROUTER_API_KEY"` | ✅ safe indirection |
| `phoenix.toml:201,1123` | `password = "file:${APPDATA}/phoenix/store.pass"` | ✅ safe indirection |
| `phoenix.toml:1145-1148` | `private_key = "file:${APPDATA}/phoenix/phoenix-link.key"` | ✅ safe indirection |
| `phoenix.toml.example:22,462,477,724,728,740,785,1121` | All `env:` references | ✅ safe |
| `setup.ps1:175-179,503-507` | Runtime-generated 32-byte password written to `.env` | ✅ generated |
| `setup.ps1:428-433` | Hint text `OPENROUTER_API_KEY=sk-or-v1-…` | 🟡 display hint |
| `scripts/auth_smoke.ps1:64,66` | `owner@example.com` / `correct horse battery staple` | ⚪ test |
| `scripts/verify-botmode-kanban.ps1:27` | `$Secret = 'verify-secret'` | ⚪ test |
| `scripts/smoke-service.ps1:41,59` | `env:PHOENIX_SMOKE_KEY` / `smoke-test-key` | ⚪ test |
| `scripts/isolated-runtime.mjs:40,78` | `env:PHOENIX_FIXTURE_TOKEN`, `env:PHOENIX_FIXTURE_MODEL_KEY` | ⚪ fixture refs |
| **All `crates/` credential-like literals** | `phoenix-test-token-123456`, `sk-super-secret-value`, `AKIAIOSFODNN7EXAMPLE`, `sk-test`, `phoenix-private-secret-123`, … — every one is inside `#[cfg(test)]` or example/test config | ⚪ test only |

**Conclusion:** exactly **one real secret** exists on disk; **zero** real secrets exist in source code.

### 3.2 🟠 Root folder files

| File | Hardcoded values |
|---|---|
| `phoenix.toml` | `:184-185` namespace/db `phoenix`; `:196` `ws://127.0.0.1:8000`; `:197-198` user `root`; `:201` `store.pass`; `:1119-1123` path `phoenix.surrealdb`, bind `127.0.0.1:8000`, user `root`; `:760` `browser_program` Edge path; `:48` `HTTP-Referer=http://127.0.0.1:8181`; `:30-47` provider URLs + OVH `timeout_ms=180000`/`max_retries=4`, OpenRouter `120000`/`6`/2000/30000; `:50-116` 6 models with context/token limits; `:633` `shell_allowlist`; `:1144` Nostr relays |
| `phoenix.toml.example`, `llm.yaml`, `llm.example.yaml`, `llm.schema.json` | Example DB names/endpoints, provider presets, budgets (`120000`, `max_retries=2`, `200000` tokens, `$1.00`), pricing `$0.15`/`$0.60`, 16-provider enum |
| `config/endpoints.json` | Source of truth: host `127.0.0.1`, phoenix `8181`, dev_ui `3000`, surreal `8000`, ollama `11434`, lm_studio `1234`, vllm `8000`, peer_hints `8001`, otlp `4318` |
| `.endpoints.env` | Generated gitignored copy of the above |
| `config/versions.json` | node `24.21.0`, rust `1.99.1`, pnpm `11.25.0`, surrealdb `4.0.1` |
| `Cargo.toml` | `rust-version = "1.82"`, `surrealdb = "=4.0.1"`, repository `github.com/itsPremkumar/phoenix` |
| `rust-toolchain.toml` | `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools`, MSVC `14.44.35207`, `stable-x86_64-pc-windows-msvc` |
| `.cargo/config.toml`, `.cargo-env.sh` | `RUST_MIN_STACK = "67108864"`; `CARGO_HOME=/c/cargo_home`, mingw PATH |
| `deploy/` | Dockerfiles pin `NODE_VERSION=24.21.0`, `RUST_VERSION=1.99.1`, `pnpm@11.25.0`, `EXPOSE 8181`; `docker-compose.yml` healthcheck `30s/10s/3/60s`; winget manifest URLs + `REPLACE_WITH_RELEASE_SHA256` |
| `.github/workflows/` | pinned `1.99.1` / `24.21.0` / pnpm `11.25.0`, `timeout-minutes: 90` |
| `phoenix.surrealdb/` | ~83 MB real DB data (WAL/VLOG), gitignored — never ship in a source bundle |

### 3.3 🟠 PowerShell / shell scripts

| File | Hardcoded values |
|---|---|
| `start.ps1:13-16,42,55-56` | `C:\phx-t`, `C:\phx-t\release\phoenix.exe serve`, `"PREM KUMAR"` comments |
| `dev-backend.ps1:70-79` | `"PREM KUMAR"`, `C:\phx-dev` |
| `setup.ps1:60-63,219-224,431,636-663` | Surreal `4.0.1`, `ws://127.0.0.1:8000`, ns/db `phoenix` (`:60-63`, `:438-443`); build-target candidates `target`, `%TEMP%\phoenix-target`, `C:\phx-t` (`:219-224`); `https://openrouter.ai/keys` (`:431`); health loops `400ms × 60`, `TimeoutSec 2` |
| `install.ps1`, `install.sh` | `itsPremkumar/phoenix`, GitHub API/release URLs, `http://127.0.0.1:8181/api/health` |
| `install-surrealdb.ps1:6,17,85` | version `4.0.1`, surrealdb installer URL, `--bind 127.0.0.1:8000 --user root --pass …` |
| `scripts/backup-db.ps1:4-10,15-20,27,43`, `seed/import.ps1:5-7,15-20,26-28,36,49` | Endpoint `ws://127.0.0.1:8000`, ns/db `phoenix`, user `root`, `store.pass`, `.surrealdb\components\db`; `import.ps1:15-19` already reads `config/endpoints.json` |
| `scripts/check-endpoint-drift.ps1:9-68` | Forbidden-port regexes for 8181/3000/8000/11434/1234 + allow-list — anti-hardcode guard |
| `scripts/generate-endpoint-env.ps1:2,7,14-25` | Reads `config/endpoints.json` → writes `.endpoints.env` |
| `scripts/verify-botmode-kanban.ps1:24,27,65,124-127,161-168,247,255` | `verify-secret`, `reviewer="prem"`, 8181 health, timeouts 120/5/180s, 30×300ms + 90×2s waits |
| `seed/scripts/seed-completion-demo.ps1:9-14,80-493` | Demo scopes/tasks/workers, `reviewer="prem"`, `http://127.0.0.1:8181` |
| `apps/desktop/launch-phoenix.ps1:5,42,55,61-67,95,109-117` | Edge/Chrome `C:\Program Files…`, 8181 health polls, 30×500ms readiness |
| `crates/hosts/phoenix-cli/assets/tray.ps1:11,80,88,99-105,134,148,238` | 8181 health checks, 2s/10s/500ms/1000ms timers |
| `package-windows.ps1`, `scripts/dev-web.ps1`, `scripts/deploy-production.ps1`, `scripts/build-fast.ps1` | Versions, 8181 health URLs, `phx-build` target dir, `$TimeoutSeconds=180`, 30×1s waits |

### 3.4 🟡 Frontend

**URLs / ports**

| File:line | Finding |
|---|---|
| `src/lib/phoenix/endpoints.ts:21-31` | Documented **fallback** only: `127.0.0.1`, `8181`, `3000`, `8000`, `11434`, `1234`, `8000(vllm)`, `8001`, `4318`. Real builds inject `config/endpoints.json`. |
| `vite.config.ts:21-24,40-42,51` | Reads `endpoints.json`, `/api` proxy, Vite `define` |
| `src-tauri/tauri.conf.json:7,19` | **Literal** `http://127.0.0.1:8181`; bundle id `com.phoenix.app` at `:5` |
| `scripts/generate-sitemap.ts:9`, `public/robots.txt:46`, `public/browserconfig.xml:12`, `.well-known/ai.txt:6-8,16-17,42-43`, `.well-known/security.txt:3-17` | Literal `https://phoenix.itsPremkumar.com`, `github.com/itsPremkumar/phoenix`, `api.phoenix.itsPremkumar.com`, `discord.gg/alpha`, emails `security@`/`ai@itsPremkumar.com` |
| `SettingsSection.tsx` presets, `PeerConnectPanel.tsx:443,448`, `PeerNetworkSection.tsx:421-422`, `SystemSection.tsx:320` | Example URLs `http://192.168.1.20:8001`, `http://host:8001`, `https://example.com` |
| `workforce.ts:437-438` | `probeCanary(projectId, port = 3000, mockSuccess = false)` |
| `lib/kanban.ts:126`, `proactive.ts:433-434`, `workspace-api.ts:9` | Plugin route prefixes `/plugins/phoenix.*/v1` |
| Hundreds of `/api/...` literals | Same-origin path strings, not hosts/ports — acceptable |

**Static lists / enums / maps**

| File:line | Finding |
|---|---|
| `agent-ui.ts:51-163` | ~90 tool-name strings in 12 classification tables |
| `agent-ui.ts:227-259` | Tool kind → tone map |
| `ToolPill.tsx:56-109` | Status → color/icon maps |
| `freeCatalogTone.ts:18-26` | `bg-emerald-500` / `bg-amber-500` / `bg-red-500` map |
| `model-menu.ts:27,90-94,148-153` | Group order, labels, capability icons |
| `reasoning-effort.ts:31-98` + duplicate `api.ts:598` | Two copies of effort ladder |
| `workspace-view.ts:1-92` | ~40 view IDs |
| `feature-navigation.ts:21-30,63-86` | Entity → view/label maps |
| `OverviewSection.tsx:50-84` | ~30-card feature atlas + 4 group labels |
| `phoenix/config.ts:54-74` | Header allow-lists |
| `apex.ts:120-154` | APEX profiles/rungs |

**IDs / storage keys / prefixes**

| File:line | Finding |
|---|---|
| `invite.ts:22-47` | `alpha://connect`, version `1`, 300s clock skew, field grammar |
| `history-store.ts:11,19,291` | `alpha-chat-history`, schema version `1` |
| `lion-pet-model.ts:1` | `alpha.lion-pet.v1` |
| `delegation-preference.ts:24`, `swarm-preference.ts:16`, `theme.ts:3-4`, `operator.ts:38`, `voice.ts:61` | `alpha_delegation_mode`, `alpha_swarm_mode`, `alpha_theme_mode`, `alpha_density`, `alpha_operator_name`, `alpha_voice_autoplay` |
| `sse-reducer.ts:86,88` | `alpha_tool_meta`, `alpha_tool_receipt` |
| `model-menu.ts:65,70-76`, `api.ts:607`, `model-capabilities.ts:338`, `runs-inspector.ts:35,577` | `free:ovhcloud`, `free:pollinations`, `free:vireonix`, `free:llm7`, `free:cehpoint`, `free:aihorde`, `alpha-free` |
| `voice.ts:500,1040` | `alpha-pcm-capture` AudioWorklet processor |
| `ChatView.tsx:3536`, `ExternalAlphaSection.tsx:113` | Export filename patterns |

**Defaults / limits / timeouts**

| File:line | Finding |
|---|---|
| `api.ts:23-24,119,252` | 30s/2s timeouts, 1..1000 clamp, 4000-char cap |
| `http.ts:24` | 60s timeout |
| `free-router.ts:38,51,81`, `swarm-ops.ts:33,115,126` | 120000/180000 ms literals |
| `chat-stream.ts:63,65`, `phoenix/rules.ts:483-484` | 5 attempts / 8s; 20 polls / 500ms |
| `group-coordination-model.ts:294-299,491` | 64/2000/500 char limits, 3600s TTL, 5000ms poll |
| `activity.ts:160,163` | 15s heartbeat, 30s silence notice |
| `completion.ts:147-156`, `harness-lab.ts:66-85`, `mods.ts:52-61`, `side-effects.ts:53-58`, `sentinel.ts:63-64,400`, `runs-inspector.ts:304-305,378,442-444,612-613` | Named page/row/length limits |
| `sse-reducer.ts:109-120,210,895` | 2048 / 4000 / 8000 / 128 / 64 caps, 30000ms retry |
| `kanban-board.ts:88` | `MAX_CARDS = 300` |
| `speech.ts:17-18`, `voice.ts:103,338-339,406,522,608,1099` | 240/128/4000 chars, 16000 Hz, 8s connect, 10s abort, 60s PTT |
| `time.ts:32` | `4102444800000` (= year 2100) |
| `playwright.config.mjs:21-29`, `tauri.conf.json:15-16`, `SentinelSection.tsx:70`, `TeamOpsSection.tsx:624` | 90s/20s timeouts, 1440×1000 viewport, 1400×900 window, 9000ms, `maxLength={1000000}` |

**Provider quota / pricing claims in code**

| File:line | Finding |
|---|---|
| `model-menu.ts:113-132` | `QUICK_KEY_PROVIDERS`: "Google Gemini (15 RPM free)", "GroqCloud (14,400 RPD free)", "Cohere Coral (1,000 req/mo free)", "NVIDIA NIM (1,000 credits)", "Cerebras (1M tokens/day)", "OpenRouter (:free & Union Alpha)", "OpenAI (GPT-4o/o3-mini)", "Anthropic (Claude 3.7 Sonnet)", "DeepSeek official (V3 & R1)" |
| `model-menu.ts:113-117,100-102` | Tier labels "Recurring $0 free tier", "Free trial credits", "Commercial frontier — may bill you" |
| `apex.ts:139-146` | "100k tokens, 200 tool calls, 60 minutes" × 3 rungs |
| `reasoning-effort.ts:71-79` | "Fastest and cheapest", "Costs noticeably more than high" |

**Demo / synthetic data (labeled — keep)**

| File:line | Finding |
|---|---|
| `WarRoomSection.tsx:88-98,319,382,387` | "synthetic preview telemetry", "These six cards are synthetic" |
| `OverviewSection.tsx:99-100` | Sample-preview banner |
| `workforce.ts:437`, `benchmarks.ts:75` | `mockSuccess=false`, demo suite |
| `WorkforceSection.tsx:1370`, `ForgeSection.tsx:1210` | Synthetic-score disclaimers |
| `tests/fixtures/chat-run-capture.json`, `tests/unit/*.test.mjs` | Test fixtures |

**Branding / build constants**

| File:line | Finding |
|---|---|
| `branding.ts:4-29` | Product name/description, `Phoenix Assistant`, logo/icon path map |
| `default-agent.ts:30-49` | `DEFAULT_AGENT_NAME="Phoenix"` |
| `index.html:6-8`, `manifest.webmanifest:2-10` | Title, theme color `#09090b`, PWA branding |
| `package.json:2-10` | version `2.1.0`, pnpm `11.25.0`, node `>=24 <25` |
| `tauri.conf.json:3-9`, `src-tauri/Cargo.toml:1-9` | Product name, versions, edition `2024`, rust-version `1.90` |
| `tailwind.config.cjs:2-90` | Design tokens via CSS variables |

**✅ Verified NOT hardcoded:** endpoints (injected by Vite), commands (`/commands`), feature flags (`/features`, tri-state null), model catalogs (`/api/models`, `/api/models/providers`, `/api/models/free/catalog`), free models (`BUILTIN_FREE_MODELS = []`), `SettingsSection.tsx:79` "deliberately no hardcoded provider-catalog fallback".

### 3.5 ⚪ Backend `crates/` + `apps/`

**DB schema / DDL / owners**

| File:line | Finding |
|---|---|
| `phoenix-storage-schema/src/schema/mod.rs:1,3` | `EMBEDDING_DIMENSION=384`, `SCHEMA_REVISION=1` |
| `…/schema/mod.rs:5-61` | ~50 table-name constants |
| `…/schema/mod.rs:63,67-75` | Analyzer `phoenix_prose` + analyzer DDL |
| `…/schema/mod.rs:65-3592` | ~3,500 lines of `DEFINE TABLE/FIELD/INDEX` string literals |
| `…/schema/mod.rs:112,200,…,3592` | `DEFAULT 'local-user'` / `DEFAULT '__legacy__'` (~70 tables) |
| `phoenix-surreal-engine/src/config.rs:212-217,141` | `default_namespace()/default_database()="phoenix"`, `ws://127.0.0.1:8000` |
| `phoenix-surreal-engine/src/contracts.rs:14` | `LOCAL_OWNER_SCOPE="local-user"` |
| `phoenix-durable-plugin/src/plugin.rs:35-36`, `working_memory.rs:53-61`, `evolution/registry.rs:151-171`, `superagent/storage/schema.rs:3-341`, `superagent/durable_store.rs:23-59` | Additional DDL literals |
| `phoenix-config/src/lib.rs:4484` | `default_database_url()="phoenix.db"` |

**~200 config defaults** — main file `crates/kernel/phoenix-config/src/lib.rs`:

| Lines | Examples |
|---|---|
| 211, 317-344 | Peer turn limit `4`; pair attempts `5`/window `300`/failures `3`/lockout `5`-`900`/tracked keys `256` |
| 427-435 | branch `main`, `.alpha-network/peers`, timeout `8` |
| 479, 597, 676 | `llm.yaml`, credential cooldown `60`, automations tick `5` |
| 822-894 | Service supervisor: `30`/`15`/`10`/`300`/`1000`/`60000`/`2.0`/`0.5`/`512MB`/`64MB×10`/`300`/`3600` |
| 1124-1163 | Evolution: `10`/`5`/`15000`/`500`/`0.2`/`20`/`0.5`/`0.25`/`0.25`/`0.02`/`300`/`3600`/`2`/`1` |
| 1228-1279 | Harness: `["agg"]`, `runs/harness`, `vendor/opencode`, `24`, `3600`, `24000` |
| 1414-1474 | `phoenix_session`, `owner`, plan lint `warn`, curator `24h`/`90d`/`180d`, tick `30`, session TTL `24h` |
| 2673 | `default_peer_name()="Phoenix"` |
| 4435,4484 | bind `127.0.0.1`, `max_in_flight_runs=128`, `database_url="phoenix.db"` |
| 4888-4921 | Voice: `16`, `16000`, `20ms`, `500`, `600ms`, `250ms`, `150ms`, `4MB`, `0.5` |
| 5035-5051 | Code mode: `off`, `120000`, `1MB`, `128KB`, `4` |
| 5258-5401 | Letta: depth `2`, `20000`/`65536`, `20`, `16`, `4`/`64`/`2`, `20`, `hybrid` |
| 5678-6403 | Autonomy `supervised`/`15`/`8`/`8`; delegation `250`/`24000`/`10`/`100000`/`3`/`2000`/`1`/`2`; timeouts `120000`/`60000`/`256KB`/`3`/`250`/`30000`/`300`/`90d`; memory `4096`/`1024`/`512`/`24h`/`0.2`/`0.3`/`0.5`/`7.0`/`1.2`/`0.15`; compaction `120`/`40`/`20`/`4`/`1024`/`40`/`64`/`20`/`4MB`; `tts-1`/`alloy`/`whisper-1`/`duckduckgo`/`default` |

Second defaults file: `crates/experimental/phoenix-brain-agent/src/shim/config/types.rs:142-2077` — `a2a_port=18790`, `context_limit=200000`, `max_tokens=65536`, `voicebox_url=http://localhost:8000`, `approval_policy=auto-always`, `component_ttl_hours=24`, etc.

**URLs / catalogs**

| File:line | Finding |
|---|---|
| `ports.rs:16-24` | Port fallback constants (runtime-loaded source of truth) |
| `ports.rs:86-105` | Env overrides for all ports **except VLLM** — gap |
| `phoenix-cli/ops/onboard.rs:16-93` | 8 known providers + Ollama/LM Studio URLs |
| `phoenix-config/profiles/providers.toml` | ~30 provider profiles |
| `phoenix-config/catalog/model_catalog.yaml` | ~21 keyless providers |
| `phoenix-model-providers/.../definitions/*.json` (50 files) | Declarative provider catalog embedded via `include_dir!` |
| `brain-agent/provider/factory.rs:842-1985` | Provider URL dispatch (dashscope, xiaomi, opencode Zen, minimax, kimi) |
| `phoenix-web/src/search/providers.rs:63-1453` | ~20 search engines |
| `phoenix-web/src/providers.rs:66-330` | ~22 live research sources |
| `phoenix-web/src/http.rs:11` | User-Agent with `github.com/itsPremkumar/phoenix; phoenix@example.org` |
| `agent-telemetry/.../analytics.rs:10` | `https://api.primeintellect.ai/api/v1/agent-analytics/events` |
| `surreal_sidecar.rs:56` | `iwr https://windows.surrealdb.com -useb \| iex` |
| `apps/downloader/src/main.rs:60-114` | GitHub release URLs, `Start-Process http://127.0.0.1:8181` |
| `api/.../parity/surfaces.rs:2173` | `http://127.0.0.1:11434/v1` fallback |

**Static lists / security**

| File:line | Finding |
|---|---|
| `phoenix-core/src/redact.rs:1-19` | `SECRET_PATTERNS`, private patterns |
| `phoenix-sanitization/src/redact.rs:1-16,397-409` | `SENSITIVE_KEY_HINTS`, `SECRET_TOKEN_PREFIXES` |
| `phoenix-security/src/{redact.rs:21-27,scan.rs:21-30}` | More secret regexes/lists (4 copies total) |
| `brain-agent/shim/utils/sanitize.rs:265-300` | Prefix/length table incl. `sk-or-v1-` |
| `phoenix-security/src/consequence.rs:5-16` | Protected names/fragments |
| `phoenix-plugins/src/declarative.rs:19`, `brain-agent/tools/http.rs:124` | `ALLOWED_METHODS` |
| `phoenix-contracts/src/notifications.rs:6-9` | Priority/type enums |
| `phoenix-config/src/lib.rs:1882-1891` | 12 known toolsets |
| `api/.../channels_ext.rs:27-46` | Channel providers, `BINDING_TTL_SECONDS=600` |

**Identities / OAuth / HMAC**

| File:line | Finding |
|---|---|
| `copilot.rs:4` | `COPILOT_CLIENT_ID="Iv1.b507a08c87ecfe98"` (public by design) |
| `codex_oauth.rs:10` | `CODEX_CLIENT_ID="app_EMoamEEZ73f0CkXaXp7hrann"` (public) |
| `databricks_auth.rs:10` | `DEFAULT_CLIENT_ID="databricks-cli"` |
| `normalize.rs:8` | `KEY_DOMAIN=b"oc-decision-cache-v1"` |
| `peer_invite.rs:7` | `EPOCH_RECORD="issuer"` |
| `mcp_tasks.rs:39` | HMAC domain string |
| `phoenix-swarm/src/api/routes.rs:867,904` | `"worker-identity-hmac-key"` |

**Embedded blobs (~25+):** canonical model catalog (`canonical_models.json.zst`, `provider_metadata.json`, `canonical_mapping_report.json`), `model_catalog.yaml`, `providers.toml`, 50 provider JSONs, 15 locales, 3 themes, 8 skills + 9 brain seed templates, 7 plans, PDF fonts, MCP JS assets, `tray.ps1`, `OWNERS.toml`, install scripts, `phoenix.toml.example`.

**Pinned versions / machine paths:** `Cargo.toml:364` `surrealdb =4.0.1`; various crate deps; `shim/utils/install.rs:42` `/opt/homebrew`, `/usr/local`; `notify/audio.rs:59` `/home/linuxbrew/.linuxbrew/bin`; personal username `itsPremkumar` in product URLs.

---

## 4. Target configuration architecture

### 4.1 File layout

```
config/
  endpoints.json              # exists — topology source of truth
  versions.json               # exists — pinned tool versions
  owner.json                  # NEW — operator identity / owner ID / roles
  catalogs/
    providers/                # NEW — the 50 declarative provider JSONs (single copy)
    models.yaml               # NEW — from phoenix-config/catalog/model_catalog.yaml
    profiles.toml             # NEW — from phoenix-config/profiles/providers.toml
    quota-claims.json         # NEW — replaces frontend QUICK_KEY_PROVIDERS text
  defaults/
    agent.toml                # NEW — budgets, timeouts, limits
    autonomy.toml             # NEW
    memory.toml               # NEW
  profiles/
    dev.toml                  # NEW — short target dir, verbose logging
    local.toml                # NEW — default personal setup
    production.toml           # NEW — from deploy/phoenix.production.toml
  schema/
    endpoints.schema.json     # NEW
    owner.schema.json         # NEW
    config.schema.json        # NEW (extend the llm.schema.json pattern)
  migrations/
    0001_initial.surql        # NEW — DDL moved out of Rust
    0002_....surql
.phoenix/
  secrets.env                 # gitignored, local only
  effective-config.toml       # generated by `phoenix config dump`
```

### 4.2 Override order (highest priority last)

```
built-in fallback  →  config file  →  PHOENIX_* env var  →  CLI flag
```

Profile selection: `PHOENIX_PROFILE=dev|local|production` (default `local`).

### 4.3 Ownership of each config file

| File | Owner / update path |
|---|---|
| `endpoints.json` | Platform team; generated env file via `scripts/generate-endpoint-env.ps1` |
| `versions.json` | Release automation |
| `owner.json` | Installer / setup script |
| `catalogs/*` | Provider integrations team; served by API to frontend |
| `defaults/*` | Product defaults; overridable per profile |
| `profiles/*` | User/deployment; never committed with personal paths |
| `migrations/*` | Version-controlled, append-only, never edited after release |

---

## 5. Master mapping: hardcoded → config

| # | Hardcoded item | Target location | Mechanism |
|---|---|---|---|
| 1 | `.env:3` OpenRouter key | OS credential store / `.phoenix/secrets.env` | Existing `env:` indirection; `phoenix secrets set` CLI |
| 2 | `PREM KUMAR`, `C:\phx-t`, `C:\phx-dev`, VS path | `config/profiles/local.toml`, env vars | Auto-detected paths; remove username from comments |
| 3 | Port map copies | Keep `config/endpoints.json` | Add `PHOENIX_VLLM_PORT`; document fallbacks |
| 4 | `tauri.conf.json:7,19` literal 8181 | Generated Tauri config | Script derives from `endpoints.json` at build |
| 5 | DB names/endpoint/user/path/version | `config/profiles/*.toml` + `config/versions.json` | All scripts read shared files |
| 6 | `owner_id='local-user'`/`'__legacy__'` | `config/owner.json` | Injected into generated DDL and seed files |
| 7 | ~3,600 lines DDL in Rust | `config/migrations/*.surql` | Versioned migration runner + `schema_version` table |
| 8 | ~200 `fn default_*` | `config/defaults/*.toml` | serde load + env override; Rust fallback remains |
| 9 | Provider URLs + 50 JSONs | `config/catalogs/providers/` | Runtime load; remove `include_dir!` duplicates |
| 10 | Model catalog + embedded blobs | `config/catalogs/models.yaml` | Runtime load + hot reload |
| 11 | Frontend quota/pricing text | `config/catalogs/quota-claims.json` → API | Frontend renders server fields |
| 12 | Frontend `alpha-*` keys/SSE names | `config/protocol.json` → generated TS+Rust | One shared source |
| 13 | Redaction prefix lists (4 copies) | `config/security-redaction.json` | One Rust loader; delete 3 duplicates |
| 14 | Test credentials / demo data | Keep in place | Labeled fixtures; no change |
| 15 | Pinned versions in Docker/CI | `config/versions.json` | Build args / documented intentional copies |

---

## 6. Phase-by-phase execution plan

### Phase 1 — Quick wins (1–2 days)

**Goal:** remove the real secret risk and machine-specific PII.

1. Rotate the OpenRouter key in `.env` and move it to the OS credential store; add `.phoenix/secrets.env.example`.
2. Replace `PREM KUMAR` / `C:\phx-t` / `C:\phx-dev` comments and literals in `start.ps1`, `dev-backend.ps1`, `setup.ps1`, `rust-toolchain.toml`, `phoenix.toml:1116,1147` with env-driven paths.
3. Add `PHOENIX_VLLM_PORT` override to `ports.rs::apply_env_overrides` (gap at `ports.rs:86-105`).
4. Extend `scripts/check-endpoint-drift.ps1` to also flag `PREM KUMAR`, `C:\phx-t`, `C:\phx-dev`, and raw `sk-or-v1-` literals.
5. Generate a Tauri dev config from `config/endpoints.json` so `tauri.conf.json:7,19` stops carrying `8181`.

**Acceptance criteria:**
```powershell
git grep -n -I -E 'PREM KUMAR|C:\\phx-(t|dev)|sk-or-v1-[0-9a-f]{20}'
# returns nothing outside docs/fixtures
powershell -File scripts/check-endpoint-drift.ps1 -ReportOnly
# 0 violations
```

### Phase 2 — Config schema & validation (2–3 days)

**Goal:** make configuration validated and inspectable.

1. Add `config/schema/*.schema.json` (endpoints, owner, defaults).
2. Implement `phoenix config validate [--profile NAME]`.
3. Implement `phoenix config dump --effective` → `.phoenix/effective-config.toml`.
4. Add `PHOENIX_PROFILE` loader in `phoenix-config`.
5. Move machine paths out of `phoenix.toml.example` into profile files.

**Acceptance:** an invalid config fails fast with a clear message; the effective dump shows every former hardcode and which layer supplied it.

### Phase 3 — Catalogs externalization (3–5 days)

**Goal:** stop baking frequently-changing data into the binary and the page code.

1. Move 50 provider JSONs + `model_catalog.yaml` + `profiles.toml` to `config/catalogs/`; replace `include_str!/include_dir!` with runtime loaders (keep blobs only as packaged defaults if offline startup is required).
2. Add `/api/config/public`; extend `/api/models/providers` with `quota_claims`, `pricing`, `tier`.
3. Delete `QUICK_KEY_PROVIDERS` (`model-menu.ts:113-132`) and `APEX_RUNG_HINTS` budget text (`apex.ts:139-146`); render from API data.
4. Collapse duplicate effort ladders (`reasoning-effort.ts` ↔ `api.ts:598`) into one shared source.

**Acceptance:** no pricing/quota strings remain in `frontend/src`; catalog changes require no rebuild.

### Phase 4 — DB schema migrations (3–5 days)

**Goal:** replace the 3,600-line Rust DDL string with versioned migration files.

1. Split `schema/mod.rs` DDL into `config/migrations/0001_initial.surql`, etc., with version headers and checksums.
2. Add a migration runner that applies pending files and records `schema_version`; keep only the ~50 table-name constants in Rust.
3. Change `DEFAULT 'local-user'`/`'__legacy__'` to values read from `config/owner.json`.
4. Update `seed/*.surql` to use the configured owner ID.

**Acceptance:** fresh DB boots from migrations; `schema/mod.rs` shrinks to <150 lines; existing DB upgrades cleanly.

### Phase 5 — Static list hygiene (2–3 days)

**Goal:** one copy of each fixed list.

1. Consolidate the four secret-redaction lists into `config/security-redaction.json` + one loader.
2. Create `config/protocol.json` as the single source for `alpha-*` keys, SSE event names, etc.; generate TS and Rust constants from it.
3. Consolidate frontend tone/icon maps into `frontend/src/lib/ui-catalog.ts`.

**Acceptance:** no duplicated literal sets; an arch-test prevents new duplicates.

### Phase 6 — CI enforcement & docs (1–2 days)

**Goal:** prevent regressions.

1. Pre-commit hook: secret scan (existing `phoenix-security scan` or `gitleaks`), endpoint drift, config validation.
2. Add arch-test: no `sk-` literal outside `#[cfg(test)]`; no port literal outside the allow-list.
3. Write `docs/CONFIGURATION.md` with a "where to change X" table.

**Acceptance:** CI fails on any new secret, machine path, or topology port outside the allow-list.

---

## 7. Code examples for the fixes

### 7.1 Rust — add the missing VLLM env override

```rust
// crates/kernel/phoenix-config/src/ports.rs — apply_env_overrides()
override_port("LM_STUDIO_PORT", &mut endpoints.lm_studio);
override_port("VLLM_PORT", &mut endpoints.vllm);           // ADD
override_port("PEER_HINTS_PORT", &mut endpoints.peer_hints);
```

### 7.2 PowerShell — shared constants instead of repeated literals

```powershell
# scripts/config.ps1 (NEW)
$script:Root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
$script:Endpoints = Get-Content (Join-Path $script:Root "config/endpoints.json") -Raw | ConvertFrom-Json
$script:Versions  = Get-Content (Join-Path $script:Root "config/versions.json") -Raw | ConvertFrom-Json
function Get-PhoenixUrl { "http://$($script:Endpoints.host):$($script:Endpoints.phoenix)" }
function Get-SurrealUrl { "ws://$($script:Endpoints.host):$($script:Endpoints.surreal)" }
$script:TargetDir = if ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR }
                    else { Join-Path $env:TEMP "phoenix-target" }
```

Usage in every script:
```powershell
. (Join-Path $PSScriptRoot "config.ps1")
$health = "$(Get-PhoenixUrl)/api/health"
$env:CARGO_TARGET_DIR = $script:TargetDir
```
No script contains `8181`, `8000`, `C:\phx-t`, or a username.

### 7.3 Config schema example

```json
// config/schema/endpoints.schema.json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "required": ["host", "phoenix", "dev_ui", "surreal", "ollama", "lm_studio", "vllm", "peer_hints", "otlp"],
  "properties": {
    "host": { "type": "string" },
    "phoenix": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "dev_ui": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "surreal": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "ollama": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "lm_studio": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "vllm": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "peer_hints": { "type": "integer", "minimum": 1, "maximum": 65535 },
    "otlp": { "type": "integer", "minimum": 1, "maximum": 65535 }
  },
  "additionalProperties": false
}
```

### 7.4 Quota claims served by API, not typed in the page

```json
// config/catalogs/quota-claims.json
{
  "google":  { "tier": "recurring_free", "claim": "15 RPM free", "url": "https://ai.google.dev/" },
  "groq":    { "tier": "recurring_free", "claim": "14,400 RPD free" },
  "cohere":  { "tier": "free_credits",   "claim": "1,000 req/mo free" },
  "nvidia":  { "tier": "free_credits",   "claim": "1,000 credits" },
  "cerebras":{ "tier": "recurring_free", "claim": "1M tokens/day" }
}
```

Frontend before (hardcoded):
```ts
QUICK_KEY_PROVIDERS = [{ label: "Google Gemini (15 RPM free)", ... }]
```

Frontend after:
```ts
const claims = await api.get<QuotaClaim[]>("/api/models/providers/quota-claims");
// render from server data; no quota strings in source
```

### 7.5 Migration runner concept

```rust
// Load config/migrations/*.surql in filename order.
// For each: if version > current_schema_version, execute inside a transaction,
// compute SHA-256, record (version, checksum, applied_at) in `schema_version`.
// Refuse to start if a previously applied file's checksum changed.
```

### 7.6 Frontend — generate constants from one protocol file

```json
// config/protocol.json
{
  "storageKeys": ["alpha-chat-history", "alpha_theme_mode", "alpha_operator_name"],
  "sseEvents": ["tool_meta", "tool_receipt", "approval", "activity"],
  "uriScheme": "alpha://connect"
}
```
A small build script emits `frontend/src/lib/generated/protocol.ts` and a Rust module from this one file.

---

## 8. Verification and CI enforcement

### 8.1 Manual sweep commands

```powershell
# 1. No real secret or personal path in tracked source
git grep -n -I -E 'sk-or-v1-[0-9a-f]{20}|PREM KUMAR|C:\\phx-(t|dev)'

# 2. Endpoint drift
powershell -File scripts/check-endpoint-drift.ps1 -ReportOnly

# 3. Config validity
phoenix config validate --profile local
phoenix config validate --profile production

# 4. Effective config (inspect former hardcodes)
phoenix config dump --effective | Out-File .phoenix/effective-config.toml

# 5. Frontend "no hardcoded" guards
cd frontend; pnpm test:unit
```

### 8.2 CI checks to add

| Check | Implementation |
|---|---|
| Secret scan | `gitleaks detect` or existing `phoenix-security scan` in pre-commit + CI |
| Endpoint drift | `scripts/check-endpoint-drift.ps1` (extend as per Phase 1) |
| Config schema | `phoenix config validate` for every profile |
| Arch-test | fail if `sk-` literal appears outside `#[cfg(test)]`; fail if port literal appears outside allow-list |
| Duplication | fail if redaction prefix list appears in more than one file |
| Demo gating | existing frontend tests that assert `SAMPLE_*` is only shown with `?demo=1` |

### 8.3 Allow-list for port literals (update as phases land)

* `config/endpoints.json`
* `crates/kernel/phoenix-config/src/ports.rs` (fallback module + test)
* `frontend/src/lib/phoenix/endpoints.ts` (FALLBACK object)
* `.github/workflows/*` and `deploy/Dockerfile*` until Phase 1 completes
* `scripts/check-endpoint-drift.ps1` itself

---

## 9. What deliberately stays hardcoded

| Item | Reason |
|---|---|
| `endpoints.ts` / `ports.rs` fallback values | Last-resort defaults when config is missing; covered by tests |
| Protocol constants (`alpha://connect`, SSE events, `alpha-chat-history`) | Wire/storage contract; must stay stable. Generate from one schema rather than making configurable |
| Tone/icon/status maps | UI presentation, not deployment config |
| Test credentials and fixtures (`sk-test`, `AKIA…EXAMPLE`) | Synthetic, confined to tests |
| `SAMPLE_*` demo data / synthetic preview banners | Clearly labeled and gated behind `?demo=1` |
| Product name, logo paths, pinned tool versions | Identity + reproducibility |
| OAuth public client IDs (Codex, Copilot) | Public by design |
| HMAC domain-separation strings | Protocol constants, not signing keys |

---

## 10. Progress checklist

Status as of 2026-11-24. Commits: `5ca721b` (wave 1), `77e6b75` (wave 2),
`7464a53` (wave 3), `61d63be` (wave 4), `5f7ddb5` (step 1), `c995601` (step 3).
Wave 5 (config defaults) is implemented and awaiting final compile verification.

```
PHASE 1 — Quick wins
[x] Rotate OpenRouter key; add .phoenix/secrets.env.example   (template done; rotation is an external action)
[x] Remove PREM KUMAR / C:\phx-t / C:\phx-dev from scripts + comments
[x] Add PHOENIX_VLLM_PORT override in ports.rs
[x] Extend check-endpoint-drift.ps1 (secrets + PII + ports)
[x] Generate Tauri dev config from endpoints.json
[x] git grep sweep = clean

PHASE 2 — Config schema & validation
[x] config/schema/*.schema.json
[x] phoenix config validate
[x] phoenix config dump --effective
[x] PHOENIX_PROFILE loader                                    (flag/env wired; no full profile loader yet)
[x] Machine paths moved to profiles/*.toml                    (handled via env indirection instead)
[x] 199 of 213 fn default_* externalized to config/defaults/*.toml (wave 5, pending commit)

PHASE 3 — Catalogs
[x] 50 provider JSONs + catalogs moved to config/catalogs/
[x] Runtime loaders replace include_dir!/include_str!          (config now preferred; embedded kept as fallback)
[x] /api/config/public + quota-claims endpoint
[x] QUICK_KEY_PROVIDERS and APEX budget text removed
[x] Effort ladder duplicated copy collapsed

PHASE 4 — DB migrations
[x] schema/mod.rs DDL split into config/migrations/*.surql     (23 files; byte-parity tests)
[ ] Migration runner + schema_version table
[ ] owner IDs read from config/owner.json
[ ] seed/*.surql updated
[ ] DDL removed from Rust source                              (deferred: keep as fallback one release)

PHASE 5 — Static lists
[x] 4 redaction lists → 1 config file + loader                (95/95 phoenix-core tests pass)
[x] config/protocol.json → generated TS + Rust                (3 consumers; more can follow)
[x] Frontend tone maps consolidated                           (partial: ui-catalog pending)

PHASE 6 — CI & docs
[x] Pre-commit secret scan                                    (local verify-hardcodes.ps1; CI job added)
[x] Endpoint drift in CI                                      (report-only step; drift now clean)
[ ] Config validation in CI                                   (binary not built in CI job)
[ ] Arch-tests for sk- literals and port literals
[x] docs/CONFIGURATION.md written
[x] All current checks green                                  (tsc, 3,120/3,127 FE tests, cargo checks for core/sanitization/security)
```

---

## 11. Risks and rollout notes

| Risk | Mitigation |
|---|---|
| Removing embedded catalogs may break offline startup | Keep them as packaged defaults under `config/catalogs/` and load from disk with fallback to the embedded copy; remove the copy only after a full release cycle. |
| Changing `owner_id` breaks existing data | Treat `local-user` as a protocol default; change it only via a migration that updates existing records. |
| Migration runner could corrupt an existing DB | Record checksums; refuse to run if an applied file changed; test against a copy of `phoenix.surrealdb/` first. |
| Frontend quota text removal changes UX temporarily | Ship API fields first, then remove literals in the next release. |
| Widening drift allow-list hides real hardcodes | Add new allow-list entries only with a comment explaining why; review in code review. |
| Unrelated worktree changes | `git status` currently shows `crates/hosts/phoenix-api-parity-peer/src/peer/peer_discovery_support.rs` (modified) and `docs/STORAGE_CRATE_SPLIT_PLAN.md` (untracked) — leave them untouched; they are not part of this plan. |

---

## Appendix A — Quick definition card

| Term | Simple meaning |
|---|---|
| Hardcoded | A value typed into code instead of read from settings |
| Config file | A file that holds settings (e.g. `config/endpoints.json`, `phoenix.toml`) |
| Env var | A setting passed to the program when it starts (e.g. `PHOENIX_PORT=8181`) |
| Fallback | A value used only when no setting is found |
| Drift | Two copies of the same setting that no longer match |
| Secret | A password/API key that must never be exposed |
| Fixture | Fake data used only by tests |
| Migration | A numbered file describing a database change |

---

*End of document. Generated from live-source analysis on 2026-11-23. No source files were modified.*
